//! Ghostship's own data, the folder or volume that holds this machine's key
//! and what it allows, is given to nothing: no stack, container or volume,
//! also with `stack_powers` (2026-12-27). Only what Bottleship asks for is
//! refused: nothing that runs is stopped, and Stop and Remove don't ask.
//!
//! With `stack_powers` a folder above the data folder (`/`, the folder of
//! the engine's volumes) is given, for backup and monitoring stacks.
//!
//! What can't be told: a symbolic link in a folder Ghostship doesn't see at
//! the machine's own path.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use bollard::Docker;
use bollard::models::{ContainerInspectResponse, MountPoint};
use ghostship_proto::stacks::powers::{device_elsewhere, normalise};
use ghostship_proto::stacks::reach::{Reach, reaches};
use ghostship_proto::stacks::{StackFile, StackKind};

/// The most links followed on one path.
const MAX_LINKS: usize = 40;

/// What is Ghostship's own, as asked once for a request.
#[derive(Debug, Clone, Default)]
pub struct OwnData {
    /// The volumes mounted in Ghostship's own container.
    pub volumes: BTreeSet<String>,
    /// The machine's folders behind the mount that holds the data folder.
    pub folders: Vec<String>,
    /// Ghostship's own container: its id and its name.
    pub containers: Vec<String>,
    /// Ghostship runs in a container and couldn't find or read it.
    pub unknown: bool,
    /// Unknown because the engine gave no answer.
    pub unanswered: bool,
    /// The data folder as Ghostship sees it: device and inode.
    identity: Option<(u64, u64)>,
    /// Ghostship's own mounts, each with whether it is a folder of the
    /// machine at the same path.
    mounts: Vec<(PathBuf, bool)>,
}

/// Whether Ghostship itself runs in a container.
fn in_container() -> bool {
    ["/run/.containerenv", "/.dockerenv"]
        .iter()
        .any(|mark| Path::new(mark).exists())
}

/// Asks the engine about Ghostship's own container. Outside a container the
/// engine has none, and the data folder's path is the machine's own.
pub async fn read(docker: Option<&Docker>, own_id: &str, data: &Path) -> OwnData {
    let mut unanswered = false;
    let found = match docker {
        // As elsewhere: a host name can look like enough of an id, so only a
        // container whose id starts with it counts.
        Some(docker) if own_id.len() >= 12 => {
            match docker
                .inspect_container(
                    own_id,
                    None::<bollard::query_parameters::InspectContainerOptions>,
                )
                .await
            {
                Ok(found) => Some(found)
                    .filter(|found| found.id.as_ref().is_some_and(|id| id.starts_with(own_id))),
                Err(bollard::errors::Error::DockerResponseServerError {
                    status_code: 404, ..
                }) => None,
                Err(_) => {
                    unanswered = true;
                    None
                }
            }
        }
        _ => None,
    };
    match found {
        Some(found) => {
            let mut own = OwnData::inside(&found, data);
            // A volume made with a `device` keeps its data in that folder.
            let volume = holding(&found, data)
                .filter(|mount| mount.typ.as_deref() == Some("volume"))
                .and_then(|mount| mount.name.as_deref());
            if let Some((docker, volume)) = docker.zip(volume) {
                match docker.inspect_volume(volume).await {
                    Ok(volume) => own.made_with(&volume.options),
                    // 403: a socket proxy that doesn't let volumes be
                    // asked about. What worked without the question goes on.
                    Err(bollard::errors::Error::DockerResponseServerError {
                        status_code: 403 | 404,
                        ..
                    }) => {}
                    Err(_) => {
                        own.unknown = true;
                        own.unanswered = true;
                    }
                }
            }
            own
        }
        None if !in_container() => OwnData::outside(data),
        None => OwnData {
            unknown: true,
            unanswered,
            identity: identity(data),
            ..OwnData::default()
        },
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(path)
        .ok()
        .map(|found| (found.dev(), found.ino()))
}

/// The mount the data folder is in: the deepest one above it.
fn holding<'a>(found: &'a ContainerInspectResponse, data: &Path) -> Option<&'a MountPoint> {
    found
        .mounts
        .iter()
        .flatten()
        .filter_map(|mount| Some((normalise(mount.destination.as_deref()?)?, mount)))
        .filter(|(at, _)| data.starts_with(at))
        .max_by_key(|(at, _)| at.len())
        .map(|(_, mount)| mount)
}

/// Whether `path` is `folder` or inside it.
fn within(path: &str, folder: &str) -> bool {
    folder == "/"
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A path made plain as the engine reads it, from the top: `..` above `/`
/// stays at `/`. `None` for one systemd or Compose still fill in.
fn from_top(path: &str) -> Option<String> {
    if path.contains(['%', '$']) {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// Unraid shows the same files as `/mnt/user/…`, `/mnt/cache/…` and
/// `/mnt/disk1/…`: compared as one.
fn one_disk(path: &str) -> String {
    let Some(rest) = path.strip_prefix("/mnt/") else {
        return path.to_string();
    };
    let (first, after) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let disk = first
        .strip_prefix("disk")
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
    if disk || matches!(first, "user" | "user0" | "cache") {
        format!("/mnt/*{after}")
    } else {
        path.to_string()
    }
}

impl OwnData {
    /// Ghostship outside a container.
    fn outside(data: &Path) -> Self {
        let real = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
        Self {
            folders: normalise(&real.to_string_lossy()).into_iter().collect(),
            identity: identity(data),
            mounts: vec![(PathBuf::from("/"), true)],
            ..Self::default()
        }
    }

    /// From Ghostship's own container as the engine shows it.
    fn inside(found: &ContainerInspectResponse, data: &Path) -> Self {
        let mounts = found.mounts.as_deref().unwrap_or_default();
        let volumes = mounts
            .iter()
            .filter_map(|mount| mount.name.clone())
            .filter(|name| !name.is_empty())
            .collect();
        let mut folders = Vec::new();
        if let Some(mount) = holding(found, data)
            && let Some(source) = mount.source.as_deref().and_then(normalise)
        {
            // A volume's own folder is the volume too.
            if mount.typ.as_deref() == Some("volume")
                && let Some(volume) = source.strip_suffix("/_data")
            {
                folders.push(volume.to_string());
            }
            folders.push(source);
        }
        // Only such a mount shows a path as the machine has it: a bind root
        // named like a folder of Ghostship's own (`/data`) is not that.
        let seen = mounts
            .iter()
            .filter_map(|mount| {
                let at = normalise(mount.destination.as_deref()?)?;
                let same = mount.typ.as_deref() == Some("bind")
                    && mount.source.as_deref().and_then(normalise).as_ref() == Some(&at);
                Some((PathBuf::from(at), same))
            })
            .collect();
        let containers = [
            found.id.clone(),
            found
                .name
                .as_ref()
                .map(|name| name.trim_start_matches('/').to_string()),
        ]
        .into_iter()
        .flatten()
        .filter(|name| !name.is_empty())
        .collect();
        Self {
            volumes,
            folders,
            containers,
            unknown: false,
            unanswered: false,
            identity: identity(data),
            mounts: seen,
        }
    }

    /// The folder behind the data volume, from the options it was made with.
    fn made_with(&mut self, options: &HashMap<String, String>) {
        let option = |key: &str| options.get(key).map_or("", String::as_str);
        let device = option("device");
        if device.starts_with('/') && !device_elsewhere(device, option("type"), option("o")) {
            self.folders.extend(normalise(device));
        }
    }

    /// Why a new volume can't be made of these `device`s, or `None`. One
    /// that doesn't start `/` (`:/export`) is on another machine.
    pub fn device_refusal<'a>(
        &self,
        devices: impl Iterator<Item = &'a str>,
        powers: bool,
    ) -> Option<String> {
        devices
            .filter(|device| device.starts_with('/'))
            .find_map(|device| self.refusal(&Reach::Path(device.to_string()), powers))
    }

    /// Whether Ghostship sees this path as the machine does: the deepest of
    /// its own mounts above it shows the same path.
    fn sees(&self, path: &Path) -> bool {
        self.mounts
            .iter()
            .filter(|(at, _)| path.starts_with(at))
            .max_by_key(|(at, _)| at.as_os_str().len())
            .is_some_and(|(_, same)| *same)
    }

    /// Why what is Ghostship's own isn't known.
    pub(crate) fn why_unknown(&self) -> &'static str {
        if self.unanswered {
            "the engine didn't answer: try again"
        } else {
            "it didn't find its own container"
        }
    }

    /// `path` with the links followed that Ghostship can see. A link's
    /// target is taken as written, so one that leads out of what Ghostship
    /// sees is still compared.
    fn followed(&self, path: &str) -> PathBuf {
        let mut parts: VecDeque<String> = path.split('/').map(str::to_string).collect();
        let mut at = PathBuf::from("/");
        let mut links = 0;
        while let Some(part) = parts.pop_front() {
            match part.as_str() {
                "" | "." => {}
                ".." => {
                    at.pop();
                }
                _ => {
                    let next = at.join(&part);
                    match std::fs::read_link(&next) {
                        Ok(target) if links < MAX_LINKS && self.sees(&next) => {
                            links += 1;
                            if target.is_absolute() {
                                at = PathBuf::from("/");
                            }
                            for part in target.to_string_lossy().rsplit('/') {
                                parts.push_front(part.to_string());
                            }
                        }
                        _ => at = next,
                    }
                }
            }
        }
        at
    }

    /// Whether the path, or a folder above it, is the data folder itself
    /// under another path.
    fn is_data(&self, path: &Path) -> bool {
        self.identity.is_some()
            && path
                .ancestors()
                .any(|above| self.sees(above) && identity(above) == self.identity)
    }

    /// Why this can't be given to a container, or `None`. `powers`:
    /// `stack_powers`.
    pub fn refusal(&self, reach: &Reach, powers: bool) -> Option<String> {
        const HOLDS: &str = "this machine's key and what it allows";
        let unknown = |what: &str| {
            self.unknown.then(|| {
                format!(
                    "Ghostship can't tell which folders and volumes are its own ({}), so it gives none away: {what}",
                    self.why_unknown()
                )
            })
        };
        match reach {
            Reach::Volume(name) if self.volumes.contains(name) => Some(format!(
                "the volume {name} is Ghostship's own, which holds {HOLDS}"
            )),
            Reach::Volume(name) => unknown(&format!("the volume {name}")),
            Reach::Container(name)
                if self.containers.iter().any(|own| {
                    own == name || (name.len() >= 12 && own.starts_with(name.as_str()))
                }) =>
            {
                Some(format!(
                    "{name} is Ghostship itself, whose volumes and folders hold {HOLDS}"
                ))
            }
            Reach::Container(name) => unknown(&format!("what {name} mounts")),
            Reach::Path(path) => {
                if let Some(why) = unknown(&format!("the folder {path}")) {
                    return Some(why);
                }
                let plain = from_top(path).filter(|_| path.starts_with('/'))?;
                let followed = self.followed(&plain);
                let asked = one_disk(&followed.to_string_lossy());
                let own: Vec<String> = self.folders.iter().map(|own| one_disk(own)).collect();
                if own.iter().any(|own| within(&asked, own)) || self.is_data(&followed) {
                    Some(format!(
                        "{path} is in Ghostship's own data folder, which holds {HOLDS}"
                    ))
                } else if !powers && own.iter().any(|own| within(own, &asked)) {
                    Some(format!(
                        "{path} holds Ghostship's own data folder, with {HOLDS}: without \"stack_powers\" on the machine, pick a folder that doesn't"
                    ))
                } else {
                    None
                }
            }
        }
    }

    /// The first thing a stack's files hand over that they mustn't, with the
    /// file that says so. `folder`: the stack's own folder on the machine,
    /// where Ghostship knows it.
    pub fn stack_refusal(
        &self,
        kind: StackKind,
        stack: &str,
        files: &[StackFile],
        folder: Option<&Path>,
        powers: bool,
    ) -> Option<String> {
        for (file, reach) in reaches(kind, stack, files) {
            let reach = match reach {
                Reach::Path(path) if !path.starts_with('/') => match folder {
                    Some(folder) => Reach::Path(folder.join(path).to_string_lossy().into_owned()),
                    // Where it starts isn't known. One that climbs out of
                    // the stack's folder is judged as if it climbed to the
                    // top, where enough `..` leads.
                    None if normalise(&path).is_none() => match from_top(&path) {
                        Some(top) => Reach::Path(top),
                        None => continue,
                    },
                    None => continue,
                },
                other => other,
            };
            if let Some(why) = self.refusal(&reach, powers) {
                return Some(format!("{file}: {why}"));
            }
        }
        None
    }

    /// The bind roots that hold Ghostship's data or are in it: said when it
    /// starts, never refused there.
    pub fn roots_over_data<'a>(&self, roots: &'a [String]) -> Vec<&'a String> {
        roots
            .iter()
            .filter(|root| {
                !self.unknown && self.refusal(&Reach::Path((*root).clone()), false).is_some()
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "own_data_tests.rs"]
mod tests;
