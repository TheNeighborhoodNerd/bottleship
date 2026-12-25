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
    Change, MAX_EXPLAINED, MAX_ITEMS, MAX_PODMAN_ERROR, MAX_VOLUME_NAME, MAX_VOLUMES, UpdateItem,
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
fn read_podman_file(
    path: &Path,
    now: i64,
    ran: &HashMap<String, Ran>,
    data: &Path,
) -> Option<PodmanStates> {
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
    let mut states = podman_file(&contents, now, file_at)?;
    drop_updated_kept(&mut states, file_at, ran, data);
    forget_remade(&mut states, file_at, ran);
    if let Ok(done) = UPDATED.lock() {
        updated_after(&mut states, file_at, done.as_ref());
    }
    Some(states)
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
                version: None,
                change: None,
            }
        })
        .collect()
}

/// What the engine says of a container beyond the list.
#[derive(Default)]
struct Ran {
    /// Its tag now names another image than the one it runs.
    behind: bool,
    /// When the container was made.
    made: i64,
    /// The registry's answer for its tag is known.
    answered: bool,
    /// The id of the image it runs.
    runs: String,
}

fn bare(id: &str) -> &str {
    id.strip_prefix("sha256:").unwrap_or(id)
}

/// Whether a list's `image` is only the running image's id, as Docker says
/// it once the tag has moved.
fn only_an_id(image: &str, id: &str) -> bool {
    bare(image).len() >= 12 && bare(id).starts_with(bare(image))
}

/// Whether a tag holding `held` leaves a container running `runs` behind.
/// Not when they are for different processors: the tag holds one of them.
fn left_behind(runs: (&str, Option<&str>), held: (&str, Option<&str>)) -> bool {
    bare(runs.0) != bare(held.0)
        && !matches!((runs.1, held.1), (Some(here), Some(there)) if here != there)
}

/// Asks what each container runs, and puts its image's name back where the
/// list gave only an id.
async fn as_run(docker: &Docker, containers: &mut [Container]) -> HashMap<String, Ran> {
    let options = bollard::query_parameters::ListContainersOptionsBuilder::default()
        .all(true)
        .build();
    let mut ran = HashMap::new();
    // What each tag holds, asked once: the image's id and processor.
    let mut tags: HashMap<String, Option<(String, Option<String>)>> = HashMap::new();
    for summary in docker
        .list_containers(Some(options))
        .await
        .unwrap_or_default()
    {
        let first = summary.names.as_ref().and_then(|names| names.first());
        let Some(container) = first.and_then(|first| {
            let name = first.trim_start_matches('/');
            containers.iter_mut().find(|one| one.name == name)
        }) else {
            continue;
        };
        let id = summary.image_id.unwrap_or_default();
        if only_an_id(&container.image, &id)
            && let Ok(details) = docker.inspect_container(&container.name, None).await
            && let Some(named) = details.config.and_then(|config| config.image)
        {
            container.image = named;
        }
        let mut behind = false;
        if let Some(reference) = ghostship_engine::update::reference(&container.image) {
            if !tags.contains_key(&reference) {
                let held = docker.inspect_image(&reference).await.ok();
                let held = held.and_then(|image| Some((image.id?, image.architecture)));
                tags.insert(reference.clone(), held);
            }
            if let Some(Some((held, processor))) = tags.get(&reference)
                && !id.is_empty()
                && bare(held) != bare(&id)
            {
                let here = docker.inspect_image(&id).await.ok();
                let here = here.and_then(|image| image.architecture);
                behind = left_behind((&id, here.as_deref()), (held, processor.as_deref()));
            }
        }
        let made = summary.created.unwrap_or_default();
        let answered = crate::registry::answer(&container.image).is_some();
        let seen = Ran {
            behind,
            made,
            answered,
            runs: bare(&id).to_string(),
        };
        ran.insert(container.name.clone(), seen);
    }
    ran
}

/// An up to date tag says nothing of a container still running the image it
/// had before. Podman's own answer is about the container, and stays.
fn mark_behind(items: &mut [UpdateItem], ran: &HashMap<String, Ran>) {
    for item in items.iter_mut().filter(|item| {
        item.source == UpdateSource::Registry
            && item.state == UpdateState::Current
            && ran.get(&item.container).is_some_and(|ran| ran.behind)
    }) {
        item.state = UpdateState::Newer;
    }
}

/// Drops what Podman's timer file says of a container made since it was
/// written, where that no longer fits: a "newer" it may have taken, or a
/// container now behind its tag. Where the registry can't be asked, the
/// file's "newer" is all there is, and stays.
fn forget_remade(states: &mut PodmanStates, written: i64, ran: &HashMap<String, Ran>) {
    states.retain(|name, state| {
        !ran.get(name).is_some_and(|ran| {
            let taken = *state == UpdateState::Newer && ran.answered;
            ran.made > written && (taken || ran.behind)
        })
    });
}

/// What is noted of a container from one check to the next.
#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Note {
    /// The image it ran at the last check.
    ran: String,
    /// The time of the timer file that `about` belongs to.
    file: i64,
    /// The image that file's answer is about.
    about: String,
}

type Notes = HashMap<String, Note>;

/// Where [`Notes`] are kept, so they outlive a restart.
const NOTES: &str = "update-newer.json";

/// Notes what every container runs, and drops a "newer" of this file whose
/// container runs another image than the one it is about: it was updated,
/// however that was done.
fn drop_updated(
    states: &mut PodmanStates,
    written: i64,
    ran: &HashMap<String, Ran>,
    notes: &mut Notes,
) {
    // Nothing listed at all is the engine not answering, not containers gone.
    if !ran.is_empty() {
        notes.retain(|name, _| ran.contains_key(name));
    }
    for (name, seen) in ran.iter().filter(|(_, seen)| !seen.runs.is_empty()) {
        let note = notes.entry(name.clone()).or_default();
        // Made before the file: what it runs is what the file is about. Made
        // since: what it ran at the last check, if there was one.
        let before = seen.made <= written;
        if before || note.file != written {
            note.about = if before || note.ran.is_empty() {
                seen.runs.clone()
            } else {
                note.ran.clone()
            };
            note.file = written;
        }
        note.ran = seen.runs.clone();
    }
    states.retain(|name, state| {
        let (Some(seen), Some(note)) = (ran.get(name), notes.get(name)) else {
            return true;
        };
        *state != UpdateState::Newer || seen.made <= written || note.about == seen.runs
    });
}

/// [`drop_updated`], with what is noted read from and kept in `data`.
fn drop_updated_kept(
    states: &mut PodmanStates,
    written: i64,
    ran: &HashMap<String, Ran>,
    data: &Path,
) {
    use std::io::Read;
    let path = data.join(NOTES);
    let mut bytes = Vec::new();
    if let Ok(file) = std::fs::File::open(&path) {
        // A file that can't be read is as good as none.
        let _ = file.take(MAX_FILE_BYTES).read_to_end(&mut bytes);
    }
    let before: Notes = serde_json::from_slice(&bytes).unwrap_or_default();
    let mut notes = before.clone();
    drop_updated(states, written, ran, &mut notes);
    if notes != before
        && let Ok(bytes) = serde_json::to_vec(&notes)
        && let Err(error) = crate::config::write_private(&path, &bytes)
    {
        eprintln!("Which images are waiting couldn't be kept: {error}");
    }
}

/// The file's "newer" is from before an update that didn't make the
/// container again ("already up to date").
fn updated_after(states: &mut PodmanStates, written: i64, updated: Option<&HashMap<String, i64>>) {
    for (name, state) in states {
        if *state == UpdateState::Newer && updated_since(updated, name, written) {
            *state = UpdateState::Current;
        }
    }
}

/// Says which image is newer, where the registry said (also when Podman's
/// own check is the one believed: it doesn't name it).
fn name_versions(items: &mut [UpdateItem], newest: &dyn Fn(&str) -> Option<String>) {
    for item in items
        .iter_mut()
        .filter(|item| item.state == UpdateState::Newer)
    {
        item.version = newest(&item.image).or_else(|| {
            ghostship_engine::update::reference(&item.image)
                .and_then(|reference| newest(&reference))
        });
    }
}

/// The most newer images whose labels one report reads from a registry.
const MAX_LABEL_READS: usize = 20;

/// What the image the container runs and the newer one say about
/// themselves. `running` is the running image's id.
async fn describe(
    docker: &Docker,
    settings: &Settings,
    item: &UpdateItem,
    running: &str,
    now: i64,
    reads: &mut usize,
) -> Option<Change> {
    let here = docker.inspect_image(running).await.ok()?;
    let labels = here.config.and_then(|config| config.labels);
    let (have, project) = crate::registry::from_labels(&|key| labels.as_ref()?.get(key).cloned());
    let newer = match (
        ghostship_engine::update::reference(&item.image),
        &item.version,
        here.architecture,
    ) {
        (Some(reference), Some(newest), Some(architecture)) => {
            crate::registry::labels_kept(settings, &reference, newest, &architecture, now, reads)
                .await
        }
        _ => None,
    };
    let mut change = newer.unwrap_or_default();
    change.have = have;
    change.project = change.project.or(project);
    (change != Change::default()).then_some(change)
}

/// Fills `can_update`, `why_not`, `quadlet`, the named volumes and the
/// images' labels for the first [`MAX_EXPLAINED`] items with a newer image:
/// the same checks an update makes before changing anything.
async fn explain(
    docker: &Docker,
    settings: &Settings,
    items: &mut [UpdateItem],
    allowed: &[String],
    own_id: &str,
    now: i64,
) {
    let mut reads = MAX_LABEL_READS;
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
            if let Some(running) = &details.image {
                item.change = describe(docker, settings, item, running, now, &mut reads).await;
            }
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
    let mut containers = crate::containers::list(docker).await.unwrap_or_default();
    let ran = as_run(docker, &mut containers).await;
    let (podman, podman_error) = if crate::update::is_podman(docker).await {
        let socket = podman_socket(Path::new(&settings.socket)).await;
        let file = settings.autoupdate_file.clone();
        let seen = &ran;
        let data = &settings.data;
        podman_states(socket, move || {
            file.and_then(|path| read_podman_file(&path, now, seen, data))
        })
    } else {
        (None, None)
    };
    let mut items = merge(&containers, &crate::registry::newer, podman.as_ref());
    mark_behind(&mut items, &ran);
    name_versions(&mut items, &crate::registry::newest);
    let own_id = crate::containers::own_id();
    explain(docker, settings, &mut items, allowed, &own_id, now).await;
    fit(UpdateReport {
        at: now,
        checked_at: now,
        items,
        podman_error,
    })
}

/// Containers updated since Ghostship started, and when: what an older check
/// said of them is no longer so.
static UPDATED: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

/// Says the items `done` names are current. True if that changed any.
fn settle(items: &mut [UpdateItem], done: &dyn Fn(&str) -> bool) -> bool {
    let mut changed = false;
    for item in items
        .iter_mut()
        .filter(|item| item.state == UpdateState::Newer && done(&item.container))
    {
        item.state = UpdateState::Current;
        item.can_update = false;
        item.why_not = None;
        item.volumes.clear();
        item.version = None;
        item.change = None;
        changed = true;
    }
    changed
}

/// Whether a container was updated at or after `since`.
fn updated_since(updated: Option<&HashMap<String, i64>>, name: &str, since: i64) -> bool {
    updated
        .and_then(|updated| updated.get(name))
        .is_some_and(|at| *at >= since)
}

/// A container was just updated: the kept report and the registry's answer
/// for its image's tag are put right, so neither brings the old news back.
pub fn updated(container: &str, image: Option<&str>, now: i64) {
    if let Some(image) = image {
        crate::registry::forget(image);
    }
    let Ok(mut done) = UPDATED.lock() else {
        return;
    };
    done.get_or_insert_with(HashMap::new)
        .insert(container.to_string(), now);
    if let Ok(mut latest) = LATEST.lock()
        && let Some((number, report)) = latest.as_mut()
        && settle(&mut report.items, &|name| name == container)
    {
        *number += 1;
    }
}

/// What a "Recreate" leaves to do: whether what was said of a newer image
/// stands, and whether the registry's answer for the tag may be old. It is
/// when the container moved without a download here: the tag was downloaded
/// on its own.
pub fn after_recreate(pull: bool, changed: bool, waits: bool) -> (bool, bool) {
    let keeps_mark = !pull && (!changed || waits);
    (keeps_mark, keeps_mark && changed)
}

/// An image name as it counts when two are compared: "nginx" is made again
/// as "nginx:latest", which is no other image.
pub fn counted_name(image: String) -> String {
    ghostship_engine::update::reference(&image).unwrap_or(image)
}

/// The newest report, numbered so each session sends a new one once.
static LATEST: Mutex<Option<(u64, UpdateReport)>> = Mutex::new(None);
/// When the last check started.
static LAST_CHECK: Mutex<Option<i64>> = Mutex::new(None);

/// The newest report and its number.
pub fn latest() -> Option<(u64, UpdateReport)> {
    LATEST.lock().ok()?.clone()
}

fn keep(mut report: UpdateReport) {
    // Held while the report is put in place, so an update can't slip between.
    let Ok(done) = UPDATED.lock() else {
        return;
    };
    // Updated while this check was running.
    let since = report.at;
    settle(&mut report.items, &|name| {
        updated_since(done.as_ref(), name, since)
    });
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
    let drops = crate::registry::drops();
    crate::registry::check_due(docker, settings, now).await;
    let mut found = report(docker, settings, &allowed, now).await;
    // An update ended while this was looking, and its tag's answer was
    // dropped: ask about it and look again, or the tag reads as not known.
    if crate::registry::drops() != drops {
        let now = crate::link::now();
        crate::registry::check_due(docker, settings, now).await;
        found = report(docker, settings, &allowed, now).await;
    }
    keep(found);
}

#[cfg(test)]
#[path = "update_check_tests.rs"]
mod tests;
