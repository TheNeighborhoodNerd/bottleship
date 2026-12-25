//! Stacks on this machine (C3): the quadlet and compose files in the folders
//! the host names, found without following links, grouped into stacks, with
//! the units they make and the warnings they earn. File text stays on the
//! machine unless `stack_read` is allowed (the caller checks).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use ghostship_proto::stacks::files::{
    file_kind, images, marked_protected, pod_of, selinux_warnings, stem, unit_names,
};
use ghostship_proto::stacks::{
    FolderRole, LOOSE_FILES, MAX_FILE_BYTES, MAX_STACK_FILES, MAX_STACKS, MAX_UNITS_PER_STACK,
    MAX_WARNINGS, StackFile, StackFileInfo, StackKind, StackPlace, StackSummary, StackUnit,
    StackWarning, WarningKind,
};
use rustix::fs::{Mode, OFlags};
use zbus::Connection;

use crate::files::{names_in, open_in, read_at_most};

/// One folder the host named, and what it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFolder {
    pub role: FolderRole,
    /// Which of that setting's folders, from 0.
    pub index: u8,
    pub path: PathBuf,
}

/// A file found: where, its name, and its text (kept in memory only, for
/// the keys and warnings, unless `stack_read` sends it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    pub role: FolderRole,
    pub folder: u8,
    /// Its subfolder; `None` at the top of a quadlet folder.
    pub dir: Option<String>,
    pub name: String,
    pub text: String,
    pub hmac: String,
}

/// Files read in all, so a huge folder can't hold Ghostship up.
const MAX_FILES: usize = MAX_STACKS * 4;

fn kind_of_role(role: FolderRole) -> StackKind {
    match role {
        FolderRole::Quadlets | FolderRole::Stacks => StackKind::Quadlet,
        FolderRole::Compose | FolderRole::ComposeStacks => StackKind::Compose,
    }
}

/// Every stack file in `folders`: in each subfolder (one level down; drop-in
/// `.d` folders skipped), and at the top of a `GHOSTSHIP_QUADLETS` folder.
/// Links, devices and files over [`MAX_FILE_BYTES`] are never read; at most
/// [`MAX_STACK_FILES`] a stack. `hash` gives each file's keyed hash. The
/// second value says something was left out.
pub fn find_files(
    folders: &[StackFolder],
    hash: &dyn Fn(&[u8]) -> String,
) -> (Vec<FoundFile>, bool) {
    let mut out: Vec<FoundFile> = Vec::new();
    let mut cut = false;
    let top = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let most = u64::try_from(MAX_FILE_BYTES).unwrap_or(u64::MAX);
    for folder in folders {
        let Ok(dir) = rustix::fs::open(&folder.path, top, Mode::empty()) else {
            continue;
        };
        let kind = kind_of_role(folder.role);
        let read = |dir: &std::os::fd::OwnedFd,
                    name: &std::ffi::CStr,
                    sub: Option<&str>,
                    out: &mut Vec<FoundFile>,
                    cut: &mut bool| {
            let shown = name.to_string_lossy().to_string();
            let Some(found_kind) = file_kind(&shown) else {
                return;
            };
            // A compose project is its compose file and what sits beside it;
            // a quadlet folder's files are quadlets, env and YAML.
            if kind == StackKind::Quadlet && found_kind == "compose" {
                return;
            }
            if out.len() >= MAX_FILES {
                *cut = true;
                return;
            }
            let Some(bytes) = open_in(dir, name, false).and_then(|fd| read_at_most(fd, most))
            else {
                *cut = true;
                return;
            };
            out.push(FoundFile {
                role: folder.role,
                folder: folder.index,
                dir: sub.map(str::to_string),
                name: shown,
                hmac: hash(&bytes),
                text: String::from_utf8_lossy(&bytes).into_owned(),
            });
        };
        for name in names_in(&dir) {
            let shown = name.to_string_lossy().to_string();
            if let Some(sub) = open_in(&dir, &name, true) {
                if shown.ends_with(".d") || shown.starts_with('.') {
                    continue;
                }
                let before = out.len();
                for inner in names_in(&sub) {
                    if out.len() - before >= MAX_STACK_FILES {
                        cut = true;
                        break;
                    }
                    read(&sub, &inner, Some(&shown), &mut out, &mut cut);
                }
            } else if folder.role == FolderRole::Quadlets {
                read(&dir, &name, None, &mut out, &mut cut);
            }
        }
    }
    (out, cut)
}

/// The stacks the files make (spec section 4): one per subfolder; at the
/// top of a quadlet folder, a `.pod` and the `.container` files that join
/// it, then the rest as [`LOOSE_FILES`]. A compose subfolder without a
/// compose file is no stack. `stack_write` and `selinux` decide what is
/// writable and whether mounts are checked. Unit states, containers and
/// `previous` are filled in later.
pub fn group(files: Vec<FoundFile>, stack_write: bool, selinux: bool) -> Vec<StackSummary> {
    // (role, folder, name) to its files, in a steady order.
    let mut stacks: BTreeMap<(u8, u8, String), (FolderRole, Vec<FoundFile>)> = BTreeMap::new();
    let role_order = |role: FolderRole| match role {
        FolderRole::Stacks => 0u8,
        FolderRole::Quadlets => 1,
        FolderRole::ComposeStacks => 2,
        FolderRole::Compose => 3,
    };
    // Top-level pods of each quadlet folder.
    let pods: Vec<(u8, String)> = files
        .iter()
        .filter(|file| file.dir.is_none() && file_kind(&file.name) == Some("pod"))
        .map(|file| (file.folder, stem(&file.name).to_string()))
        .collect();
    for file in files {
        let name = match &file.dir {
            Some(dir) => dir.clone(),
            None => {
                let joins = match file_kind(&file.name) {
                    Some("pod") => Some(stem(&file.name).to_string()),
                    Some("container") => pod_of(&file.text),
                    _ => None,
                };
                match joins {
                    Some(pod) if pods.contains(&(file.folder, pod.clone())) => pod,
                    _ => LOOSE_FILES.to_string(),
                }
            }
        };
        stacks
            .entry((role_order(file.role), file.folder, name))
            .or_insert_with(|| (file.role, Vec::new()))
            .1
            .push(file);
    }
    let mut out: Vec<StackSummary> = Vec::new();
    for ((_, folder, name), (role, files)) in stacks {
        let kind = kind_of_role(role);
        if kind == StackKind::Compose
            && !files
                .iter()
                .any(|file| file_kind(&file.name) == Some("compose"))
        {
            continue;
        }
        out.push(summary(
            StackPlace {
                kind,
                role,
                folder,
                name,
            },
            &files,
            stack_write,
            selinux,
        ));
        if out.len() >= MAX_STACKS {
            break;
        }
    }
    mark_clashes(&mut out);
    out
}

fn summary(
    place: StackPlace,
    files: &[FoundFile],
    stack_write: bool,
    selinux: bool,
) -> StackSummary {
    let mut protected = false;
    let mut units: Vec<StackUnit> = Vec::new();
    let mut warnings: Vec<StackWarning> = Vec::new();
    let mut infos: Vec<StackFileInfo> = Vec::new();
    for file in files.iter().take(MAX_STACK_FILES) {
        let kind = file_kind(&file.name).unwrap_or("");
        protected |= marked_protected(kind, &file.text)
            || images(kind, &file.text)
                .iter()
                .any(|image| crate::containers::is_protected_image(image));
        for unit in unit_names(kind, stem(&file.name), &file.text) {
            if units.len() < MAX_UNITS_PER_STACK {
                units.push(StackUnit {
                    name: unit,
                    file: file.name.clone(),
                    active: String::new(),
                    sub: String::new(),
                });
            }
        }
        if kind == "build" {
            warnings.push(StackWarning {
                kind: WarningKind::Unsupported,
                file: file.name.clone(),
                detail: "build".to_string(),
            });
        }
        if selinux && matches!(kind, "container" | "pod" | "kube" | "compose") {
            warnings.extend(selinux_warnings(&file.name, place.kind, &file.text));
        }
        infos.push(StackFileInfo {
            name: file.name.clone(),
            kind: kind.to_string(),
            hmac: file.hmac.clone(),
            bytes: u32::try_from(file.text.len()).unwrap_or(u32::MAX),
        });
    }
    warnings.truncate(MAX_WARNINGS);
    StackSummary {
        writable: place.role.writable() && stack_write && !protected,
        place,
        protected,
        previous: false,
        files: infos,
        units,
        containers: Vec::new(),
        warnings,
    }
}

/// Two stacks making a unit of the same name would fight over it: each gets
/// a warning naming the unit.
fn mark_clashes(stacks: &mut [StackSummary]) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for stack in stacks.iter() {
        for unit in &stack.units {
            *seen.entry(unit.name.clone()).or_default() += 1;
        }
    }
    for stack in stacks.iter_mut() {
        let clashing: Vec<(String, String)> = stack
            .units
            .iter()
            .filter(|unit| seen.get(&unit.name).copied().unwrap_or(0) > 1)
            .map(|unit| (unit.file.clone(), unit.name.clone()))
            .collect();
        for (file, unit) in clashing {
            if stack.warnings.len() < MAX_WARNINGS {
                stack.warnings.push(StackWarning {
                    kind: WarningKind::NameClash,
                    file,
                    detail: unit,
                });
            }
        }
    }
}

/// Fills in each unit's state from systemd (`ActiveState`, `SubState`); a
/// unit systemd can't load is left empty.
pub async fn unit_states(bus: &Connection, stacks: &mut [StackSummary]) {
    for stack in stacks.iter_mut() {
        for unit in &mut stack.units {
            let Ok(path) = crate::systemd::unit_path(bus, &unit.name).await else {
                continue;
            };
            let Ok(proxy) = crate::systemd::proxy(bus, &path, crate::systemd::UNIT).await else {
                continue;
            };
            unit.active = proxy
                .get_property::<String>("ActiveState")
                .await
                .unwrap_or_default();
            unit.sub = proxy
                .get_property::<String>("SubState")
                .await
                .unwrap_or_default();
        }
    }
}

/// The full text of one stack's files, read again now. Only a place in the
/// folders given; the caller checks `stack_read` first.
pub fn read_files(folders: &[StackFolder], place: &StackPlace) -> Result<Vec<StackFile>, String> {
    let Some(folder) = folders
        .iter()
        .find(|folder| folder.role == place.role && folder.index == place.folder)
    else {
        return Err("that folder isn't one this machine names".to_string());
    };
    let (files, _) = find_files(std::slice::from_ref(folder), &|_: &[u8]| String::new());
    let stacks = group(files.clone(), false, false);
    let Some(found) = stacks.iter().find(|stack| stack.place == *place) else {
        return Err("that stack isn't on this machine any more".to_string());
    };
    let names: Vec<&str> = found.files.iter().map(|file| file.name.as_str()).collect();
    let in_stack = |file: &FoundFile| {
        let dir_matches = match &file.dir {
            Some(dir) => *dir == place.name,
            None => place.name == LOOSE_FILES || place.role == FolderRole::Quadlets,
        };
        dir_matches && names.contains(&file.name.as_str())
    };
    Ok(files
        .into_iter()
        .filter(in_stack)
        .map(|file| StackFile {
            name: file.name,
            text: file.text,
        })
        .collect())
}

#[cfg(test)]
#[path = "stacks_tests.rs"]
mod tests;
