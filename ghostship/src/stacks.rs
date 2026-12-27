//! Stacks (C3): what Ghostship tells Bottleship about the quadlet and
//! compose stacks in the folders its host names, and a stack's files when
//! `stack_read` allows it. The finding and grouping is the engine's
//! (`ghostship_engine::stacks`); this adds the settings, the engine's own
//! report (SELinux, rootless) and the containers each stack runs.

use std::collections::HashMap;
use std::time::Duration;

use bollard::Docker;
use bollard::query_parameters::ListContainersOptionsBuilder;
use ghostship_engine::stacks::{StackFolder, find_files, group, unit_states};
use ghostship_proto::stacks::{
    Engine, FolderRole, StackFile, StackKind, StackPlace, StackSummary, StackWarning, WarningKind,
};

use crate::config::Settings;

/// How long systemd gets to say how each stack's units are.
const UNITS_SECONDS: u64 = 10;
/// The folder index of a compose project found only by its running
/// containers (no file in any named folder).
pub const NO_FOLDER: u8 = u8::MAX;

/// Every folder the host names for stacks, with its role.
pub fn folders(settings: &Settings) -> Vec<StackFolder> {
    let mut out = Vec::new();
    let mut add = |role: FolderRole, list: &[std::path::PathBuf]| {
        for (index, path) in list.iter().enumerate() {
            out.push(StackFolder {
                role,
                index: u8::try_from(index).unwrap_or(NO_FOLDER - 1),
                path: path.clone(),
            });
        }
    };
    add(FolderRole::Stacks, &settings.stacks);
    add(FolderRole::Quadlets, &settings.quadlets);
    add(
        FolderRole::ComposeStacks,
        settings.compose_stacks.as_slice(),
    );
    add(FolderRole::Compose, &settings.compose);
    out
}

/// The image names the stack files here use, which stay on their images
/// (`ghostship_engine::images`). Only the files Ghostship reads: at most
/// 800, none over 32 KB.
pub fn image_names(settings: &Settings) -> Vec<ghostship_engine::images::Named> {
    let (files, _) = find_files(&folders(settings), &|_| String::new());
    ghostship_engine::images::names_in_files(&files)
}

/// What the engine says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineSays {
    pub engine: Engine,
    /// `None` when it didn't say.
    pub selinux: Option<bool>,
    pub rootless: bool,
}

/// Reads the engine's security options (`name=selinux`, `name=rootless`).
pub fn from_security_options(options: Option<&[String]>) -> (Option<bool>, bool) {
    let Some(options) = options else {
        return (None, false);
    };
    let has = |wanted: &str| {
        options
            .iter()
            .any(|option| option.split(',').any(|part| part.trim() == wanted))
    };
    (Some(has("name=selinux")), has("name=rootless"))
}

pub async fn engine_says(docker: &Docker) -> EngineSays {
    let engine = if ghostship_engine::update::is_podman(docker).await {
        Engine::Podman
    } else if docker.version().await.is_ok() {
        Engine::Docker
    } else {
        Engine::Unknown
    };
    let (selinux, rootless) = match docker.info().await {
        Ok(info) => from_security_options(info.security_options.as_deref()),
        Err(_) => (None, false),
    };
    EngineSays {
        engine,
        selinux,
        rootless,
    }
}

/// A running or stopped container's name and the two labels that place it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub name: String,
    /// `PODMAN_SYSTEMD_UNIT`: the quadlet unit that runs it.
    pub unit: Option<String>,
    /// `com.docker.compose.project`.
    pub project: Option<String>,
    /// `com.docker.compose.project.working_dir`: the folder compose ran in.
    pub working_dir: Option<String>,
}

/// A compose project on the machine, other than the stack's own (run in
/// `dir`), whose name overlaps `name`: `Some(its name)`.
pub fn project_clash(containers: &[Placed], name: &str, dir: &str) -> Option<String> {
    containers
        .iter()
        .filter(|container| container.working_dir.as_deref() != Some(dir))
        .filter_map(|container| container.project.clone())
        .find(|project| ghostship_proto::stacks::check::names_overlap(project, name))
}

pub async fn placed(docker: &Docker) -> Vec<Placed> {
    let options = ListContainersOptionsBuilder::default().all(true).build();
    let Ok(list) = docker.list_containers(Some(options)).await else {
        return Vec::new();
    };
    list.into_iter()
        .filter_map(|summary| {
            let name = summary
                .names
                .as_ref()?
                .first()?
                .trim_start_matches('/')
                .to_string();
            let labels = summary.labels.unwrap_or_default();
            Some(Placed {
                name,
                unit: labels.get("PODMAN_SYSTEMD_UNIT").cloned(),
                project: labels.get("com.docker.compose.project").cloned(),
                working_dir: labels
                    .get("com.docker.compose.project.working_dir")
                    .cloned(),
            })
        })
        .collect()
}

/// Nothing of the compose project `name` is left, running or stopped.
/// `Err(words)` when something is, or the engine couldn't be asked.
pub async fn project_gone(docker: &Docker, name: &str) -> Result<(), String> {
    let filters = HashMap::from([(
        "label".to_string(),
        vec![format!("com.docker.compose.project={name}")],
    )]);
    let options = ListContainersOptionsBuilder::default()
        .all(true)
        .filters(&filters)
        .build();
    let left = docker.list_containers(Some(options)).await.map_err(|_| {
        "Compose removed what it could, but the engine couldn't be asked whether containers of this stack are left, so its files were kept."
            .to_string()
    })?;
    if left.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = left
        .iter()
        .filter_map(|container| container.names.iter().flatten().next())
        .map(|name| name.trim_start_matches('/'))
        .collect();
    Err(format!(
        "The other containers were already removed; these are still there, so the files were kept. Remove them, then try again: {}",
        names.join(", ")
    ))
}

/// Puts each container with its stack: a quadlet's by its unit, a compose
/// project's by its name. A project with containers but no file becomes a
/// stack of its own (containers only, never writable).
pub fn add_containers(stacks: &mut Vec<StackSummary>, containers: &[Placed]) {
    let mut by_unit: HashMap<&str, usize> = HashMap::new();
    let mut by_project: HashMap<&str, usize> = HashMap::new();
    for (index, stack) in stacks.iter().enumerate() {
        match stack.place.kind {
            StackKind::Quadlet => {
                for unit in &stack.units {
                    by_unit.entry(unit.name.as_str()).or_insert(index);
                }
            }
            StackKind::Compose => {
                by_project.entry(stack.place.name.as_str()).or_insert(index);
            }
        }
    }
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut orphans: Vec<(String, String)> = Vec::new();
    for container in containers {
        if let Some(index) = container.unit.as_deref().and_then(|unit| by_unit.get(unit)) {
            found.push((*index, container.name.clone()));
        } else if let Some(project) = container.project.as_deref() {
            match by_project.get(project) {
                Some(index) => found.push((*index, container.name.clone())),
                None => orphans.push((project.to_string(), container.name.clone())),
            }
        }
    }
    for (index, name) in found {
        if let Some(stack) = stacks.get_mut(index) {
            stack.containers.push(name);
        }
    }
    orphans.sort();
    for (project, name) in orphans {
        if let Some(stack) = stacks
            .iter_mut()
            .find(|stack| stack.place.folder == NO_FOLDER && stack.place.name == project)
        {
            stack.containers.push(name);
            continue;
        }
        if stacks.len() >= ghostship_proto::stacks::MAX_STACKS {
            break;
        }
        stacks.push(StackSummary {
            place: StackPlace {
                kind: StackKind::Compose,
                role: FolderRole::Compose,
                folder: NO_FOLDER,
                name: project,
            },
            writable: false,
            protected: false,
            previous: false,
            files: Vec::new(),
            units: Vec::new(),
            containers: vec![name],
            warnings: Vec::new(),
        });
    }
}

/// The stacks list, as sent: the engine, whether SELinux is on, the stacks
/// and whether something was left out. Never any file's text.
pub async fn summaries(
    settings: &Settings,
    allowed: &[String],
    docker: Option<&Docker>,
) -> (Engine, Option<bool>, Vec<StackSummary>, bool) {
    let says = match docker {
        Some(docker) => engine_says(docker).await,
        None => EngineSays {
            engine: Engine::Unknown,
            selinux: None,
            rootless: false,
        },
    };
    let key = crate::inventory::hash_key(&settings.data).unwrap_or_default();
    let hash = |bytes: &[u8]| crate::inventory::keyed_hash(&key, bytes);
    let (files, cut) = find_files(&folders(settings), &hash);
    // Writable only where writing is allowed at all (stack_write needs
    // stack_powers for now).
    let stack_write = ghostship_proto::stacks::powers::writes_stacks(allowed);
    let mut stacks = group(files, stack_write, says.selinux == Some(true));
    mark_previous(&settings.data, &mut stacks);
    mark_unread_dot_env(&folders(settings), &mut stacks);
    if let Some(address) = settings.systemd.as_deref()
        && let Ok(bus) = crate::systemd::connect(address).await
    {
        let _ = tokio::time::timeout(
            Duration::from_secs(UNITS_SECONDS),
            unit_states(&bus, &mut stacks),
        )
        .await;
    }
    if let Some(docker) = docker {
        add_containers(&mut stacks, &placed(docker).await);
    }
    (says.engine, says.selinux, stacks, cut)
}

/// Each at most 200 characters: Bottleship cuts a longer one.
const LINKED_DOT_ENV: &str = "is a link, so it can't be shown or changed here, and isn't written over. Compose follows it only inside the stack's folder: a link leading outside finds nothing, so its variables are empty.";
const UNREAD_DOT_ENV: &str = "can't be read (or is over 32 KiB), so it can't be shown or changed here. It isn't written over.";

/// Warns on a compose stack whose `.env` is there but wasn't read (a link,
/// too big): it can't be shown or changed. The compose helper is given the
/// stack's folder only, so a link leading outside it finds nothing there.
pub fn mark_unread_dot_env(folders: &[StackFolder], stacks: &mut [StackSummary]) {
    for stack in stacks {
        let place = &stack.place;
        if place.kind != StackKind::Compose || stack.files.iter().any(|file| file.name == ".env") {
            continue;
        }
        let Some(folder) = folders
            .iter()
            .find(|folder| folder.role == place.role && folder.index == place.folder)
        else {
            continue;
        };
        let path = folder.path.join(&place.name).join(".env");
        let Ok(found) = std::fs::symlink_metadata(path) else {
            continue;
        };
        // Compose passes over a folder of that name.
        if !found.is_dir() {
            let detail = if found.is_symlink() {
                LINKED_DOT_ENV
            } else {
                UNREAD_DOT_ENV
            };
            // First, so that a long list of warnings never cuts it off.
            stack.warnings.insert(
                0,
                StackWarning {
                    kind: WarningKind::Unsupported,
                    file: ".env".to_string(),
                    detail: detail.to_string(),
                },
            );
        }
    }
}

/// Whether each stack has a kept earlier version (for **Undo last
/// change**): only a stack Bottleship may write.
fn mark_previous(data: &std::path::Path, stacks: &mut [StackSummary]) {
    for stack in stacks.iter_mut().filter(|stack| stack.writable) {
        stack.previous = ghostship_engine::stacks_write::previous_dir(data, &stack.place).is_dir();
    }
}

/// One stack's files in full: only with `stack_read`, only a place in the
/// folders the host names.
pub fn read(
    settings: &Settings,
    allowed: &[String],
    place: &StackPlace,
) -> Result<Vec<StackFile>, String> {
    if !allowed.iter().any(|word| word == "stack_read") {
        return Err("this machine doesn't allow \"stack_read\"".to_string());
    }
    ghostship_engine::stacks::read_files(&folders(settings), place)
}

#[cfg(test)]
#[path = "stacks_tests.rs"]
mod tests;
