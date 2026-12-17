//! One update report per machine (containers C2, spec 4.1): which
//! containers have a newer image, from Podman's own check where there is one
//! and Ghostship's registry digest check (`crate::registry`) for the rest.
//!
//! Podman's check, in order: the libpod call
//! `POST /libpod/autoupdate?dryRun=true` on Ghostship's own socket (newer
//! Podman; no host timer needed), and only when that call isn't there (a 404,
//! Podman 5.4), the file the host's timer writes with
//! `podman auto-update --dry-run --format json` (`GHOSTSHIP_AUTOUPDATE_FILE`).
//! A dry run never changes anything. When Podman's check fails as a whole
//! (one hand-run container with the auto-update label is enough), the
//! registry's answers stand and the report carries Podman's words.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use bollard::Docker;
use ghostship_proto::updates::{
    MAX_EXPLAINED, MAX_ITEMS, MAX_PODMAN_ERROR, MAX_VOLUME_NAME, MAX_VOLUMES, UpdateItem,
    UpdateReport, UpdateSource, UpdateState, cut, fit, too_soon,
};
use ghostship_proto::{Container, ContainerAction};
use serde_json::Value;

use crate::config::Settings;

/// The biggest auto-update file read, and how long it is believed.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;
pub const FRESH_SECONDS: i64 = 3 * 24 * 60 * 60;
/// A dry run asks every registry: give it time.
const SOCKET_LIMIT: Duration = Duration::from_secs(5 * 60);

/// What Podman's own check says, by container name.
pub type PodmanStates = HashMap<String, UpdateState>;

/// `"0123456789ab (web)"` → `web`.
fn name_in_parentheses(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once(" (")?;
    rest.strip_suffix(')').filter(|name| !name.is_empty())
}

/// Reads Podman's dry-run answer: a JSON list of objects with `Unit`,
/// `Container` (`"<12 hex> (<name>)"`), `ContainerName`, `ContainerID`,
/// `Image`, `Policy` and `Updated`; other keys ignored. `Updated`: `pending`
/// is newer, `false` is current; `true`, `failed` and `rolled back` come
/// from a real run and are not known.
pub fn podman_json(contents: &[u8]) -> Result<PodmanStates, String> {
    let value: Value = serde_json::from_slice(contents)
        .map_err(|error| format!("Podman's auto-update answer could not be read: {error}"))?;
    let rows = value
        .as_array()
        .ok_or_else(|| "Podman's auto-update answer was not a list".to_string())?;
    let mut states = HashMap::new();
    for row in rows.iter().take(MAX_ITEMS * 2) {
        let name = row
            .get("ContainerName")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .or_else(|| {
                row.get("Container")
                    .and_then(Value::as_str)
                    .and_then(name_in_parentheses)
            });
        let Some(name) = name else { continue };
        let state = match row.get("Updated") {
            Some(Value::String(word)) if word == "pending" => UpdateState::Newer,
            Some(Value::String(word)) if word == "false" => UpdateState::Current,
            Some(Value::Bool(false)) => UpdateState::Current,
            _ => UpdateState::Unknown,
        };
        states.insert(cut(name, ghostship_proto::updates::MAX_NAME), state);
    }
    Ok(states)
}

/// The host's file: at most [`MAX_FILE_BYTES`], written in the last three
/// days, then [`podman_json`]. Anything else is not believed.
pub fn podman_file(contents: &[u8], now: i64, file_at: i64) -> Option<PodmanStates> {
    if contents.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    if !(now.saturating_sub(FRESH_SECONDS)..=now.saturating_add(300)).contains(&file_at) {
        return None;
    }
    podman_json(contents).ok()
}

/// Reads `path` the safe way (a regular file, never followed through a
/// link), with its change time.
fn read_podman_file(path: &Path, now: i64) -> Option<PodmanStates> {
    use rustix::fs::{Mode, OFlags};
    let parent = path.parent()?;
    let name = std::ffi::CString::new(path.file_name()?.as_encoded_bytes()).ok()?;
    let dir = rustix::fs::open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let fd = crate::inventory::open_in(&dir, &name, false)?;
    let file_at = rustix::fs::fstat(&fd).ok()?.st_mtime;
    let contents = crate::inventory::read_at_most(fd, MAX_FILE_BYTES + 1)?;
    podman_file(&contents, now, file_at)
}

/// What the libpod call said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketCheck {
    /// No such call (Podman before 6, or Docker): use the file.
    NotThere,
    Report(PodmanStates),
    Failed(String),
}

/// Reads the libpod call's answer: `{"Reports": [...], "Errors": [...]}`.
pub fn socket_answer(status: u16, body: &[u8]) -> SocketCheck {
    if status == 404 {
        return SocketCheck::NotThere;
    }
    let value: Option<Value> = serde_json::from_slice(body).ok();
    if !(200..300).contains(&status) {
        let words = value
            .as_ref()
            .and_then(|value| value.get("message"))
            .and_then(Value::as_str)
            .map_or_else(|| format!("Podman said {status}"), str::to_string);
        return SocketCheck::Failed(cut(&words, MAX_PODMAN_ERROR));
    }
    let Some(value) = value else {
        return SocketCheck::Failed("Podman's auto-update answer could not be read".to_string());
    };
    let errors: Vec<&str> = value
        .get("Errors")
        .and_then(Value::as_array)
        .map(|errors| errors.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !errors.is_empty() {
        return SocketCheck::Failed(cut(&errors.join("; "), MAX_PODMAN_ERROR));
    }
    let reports = value
        .get("Reports")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let reports = if reports.is_null() {
        Value::Array(Vec::new())
    } else {
        reports
    };
    match serde_json::to_vec(&reports)
        .map_err(|error| error.to_string())
        .and_then(|bytes| podman_json(&bytes))
    {
        Ok(states) => SocketCheck::Report(states),
        Err(words) => SocketCheck::Failed(cut(&words, MAX_PODMAN_ERROR)),
    }
}

/// Asks Podman's own check over Ghostship's socket (a dry run).
pub async fn podman_socket(socket: &Path) -> SocketCheck {
    match ghostship_engine::libpod::post_with_status(
        socket,
        "/autoupdate?dryRun=true",
        SOCKET_LIMIT,
    )
    .await
    {
        Ok((status, body)) => socket_answer(status, &body),
        Err(words) => SocketCheck::Failed(cut(&words, MAX_PODMAN_ERROR)),
    }
}

/// Podman's states (`None` when its check failed or isn't there) and its
/// error words: the socket first, the file only when the call isn't there.
pub fn podman_states(
    socket: SocketCheck,
    file: impl FnOnce() -> Option<PodmanStates>,
) -> (Option<PodmanStates>, Option<String>) {
    match socket {
        SocketCheck::Report(states) => (Some(states), None),
        SocketCheck::Failed(words) => (None, Some(words)),
        SocketCheck::NotThere => (file(), None),
    }
}

/// One item per container: Podman's answer wins; an image named by digest
/// or id is pinned; otherwise the registry's answer, or not known.
pub fn merge(
    containers: &[Container],
    registry: &dyn Fn(&str) -> Option<bool>,
    podman: Option<&PodmanStates>,
) -> Vec<UpdateItem> {
    containers
        .iter()
        .take(MAX_ITEMS)
        .map(|container| {
            let reference = ghostship_engine::update::reference(&container.image);
            let (state, source) = match (
                &reference,
                podman.and_then(|states| states.get(&container.name)),
            ) {
                (None, _) => (UpdateState::Pinned, UpdateSource::Registry),
                (Some(_), Some(state)) => (*state, UpdateSource::Podman),
                (Some(reference), None) => {
                    let answer = registry(&container.image).or_else(|| registry(reference));
                    let state = match answer {
                        Some(true) => UpdateState::Newer,
                        Some(false) => UpdateState::Current,
                        None => UpdateState::Unknown,
                    };
                    (state, UpdateSource::Registry)
                }
            };
            UpdateItem {
                container: container.name.clone(),
                image: container.image.clone(),
                state,
                source,
                can_update: false,
                why_not: None,
                quadlet: false,
                volumes: Vec::new(),
            }
        })
        .collect()
}

/// Fills `can_update`, `why_not`, `quadlet` and the named volumes for the
/// first [`MAX_EXPLAINED`] items with a newer image: the same checks an
/// update makes before changing anything.
async fn explain(
    docker: &Docker,
    settings: &Settings,
    items: &mut [UpdateItem],
    allowed: &[String],
    own_id: &str,
) {
    for item in items
        .iter_mut()
        .filter(|item| item.state == UpdateState::Newer)
        .take(MAX_EXPLAINED)
    {
        let target = match crate::containers::find(docker, &item.container).await {
            Ok(target) => target,
            Err(words) => {
                item.why_not = Some(words);
                continue;
            }
        };
        item.quadlet = crate::containers::is_quadlet(&target);
        if let Ok(details) = docker.inspect_container(&target.id, None).await {
            item.volumes = details
                .mounts
                .unwrap_or_default()
                .into_iter()
                .filter(|mount| mount.typ.as_ref().is_some_and(|kind| kind == "volume"))
                .filter_map(|mount| mount.name)
                .take(MAX_VOLUMES)
                .map(|name| cut(&name, MAX_VOLUME_NAME))
                .collect();
        }
        if let Some(why) =
            crate::containers::refusal(&target, ContainerAction::Update, allowed, own_id)
        {
            item.why_not = Some(why);
            continue;
        }
        let login = crate::registries::docker_login(settings, &target);
        match crate::update::refusal(docker, &target, login.as_ref()).await {
            Ok(None) => item.can_update = true,
            Ok(Some(why)) | Err(why) => item.why_not = Some(why),
        }
    }
}

/// The whole report, checked now (the registry's answers as kept by
/// `crate::registry`).
pub async fn report(
    docker: &Docker,
    settings: &Settings,
    allowed: &[String],
    now: i64,
) -> UpdateReport {
    let containers = crate::containers::list(docker).await.unwrap_or_default();
    let (podman, podman_error) = if crate::update::is_podman(docker).await {
        let socket = podman_socket(Path::new(&settings.socket)).await;
        let file = settings.autoupdate_file.clone();
        podman_states(socket, move || {
            file.and_then(|path| read_podman_file(&path, now))
        })
    } else {
        (None, None)
    };
    let mut items = merge(&containers, &crate::registry::newer, podman.as_ref());
    let own_id = crate::containers::own_id();
    explain(docker, settings, &mut items, allowed, &own_id).await;
    fit(UpdateReport {
        at: now,
        checked_at: now,
        items,
        podman_error,
    })
}

/// The newest report, numbered so each session sends a new one once.
static LATEST: Mutex<Option<(u64, UpdateReport)>> = Mutex::new(None);
/// When the last check started.
static LAST_CHECK: Mutex<Option<i64>> = Mutex::new(None);

/// The newest report and its number.
pub fn latest() -> Option<(u64, UpdateReport)> {
    LATEST.lock().ok()?.clone()
}

fn keep(report: UpdateReport) {
    if let Ok(mut latest) = LATEST.lock() {
        let number = latest.as_ref().map_or(1, |(number, _)| number + 1);
        *latest = Some((number, report));
    }
}

/// Takes the "Check now" turn, or says why not (checked under 10 minutes
/// ago).
pub fn take_turn(now: i64) -> Result<(), String> {
    let mut last = LAST_CHECK
        .lock()
        .map_err(|_| "the update check is unavailable".to_string())?;
    if too_soon(*last, now) {
        return Err("updates were checked less than 10 minutes ago: try again shortly".to_string());
    }
    *last = Some(now);
    Ok(())
}

/// Asks the registries what is due, then Podman, and keeps the report.
pub async fn check_and_keep(docker: &Docker, settings: &Settings) {
    let now = crate::link::now();
    if let Ok(mut last) = LAST_CHECK.lock() {
        *last = Some(now);
    }
    let allowed = crate::config::Paired::load(&settings.state_file())
        .map(|paired| paired.allowed(settings))
        .unwrap_or_default();
    crate::registry::check_due(docker, settings, now).await;
    keep(report(docker, settings, &allowed, now).await);
}

#[cfg(test)]
#[path = "update_check_tests.rs"]
mod tests;
