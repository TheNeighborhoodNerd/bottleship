//! Ghostship updating itself, when an admin presses "Update Ghostship".
//!
//! Ghostship starts a short-lived helper container from its own, known-good
//! image ([`host`]). The helper ([`helper`]) fetches the newest image for the
//! tag the host already uses, swaps Ghostship, waits until the new one talks
//! to Bottleship, and puts the old one back if it doesn't. It goes by ids,
//! never by names a Bottleship could give to another image.
//!
//! Everything it knows is in `self-update/` in the data folder: the journal
//! of the run going on, the copy of the state files, the last run's outcome
//! and the image that was last put back. While the journal is there,
//! Ghostship takes no other action and no change to what it allows.

pub mod helper;
pub mod host;

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use ghostship_proto::self_update::{Ended, Outcome};
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::config::Paired;

/// The helper container's name.
pub const HELPER: &str = "ghostship-update";
/// The helper's command: `ghostship self-update`.
pub const COMMAND: &str = "self-update";
/// What a new Ghostship has to reach Bottleship in.
pub const WAIT_SECONDS: i64 = 300;
/// The least time between two runs.
pub const AGAIN_SECONDS: i64 = 600;
/// A helper that had to start this often gives the run up: before the swap
/// at once, after it once putting the old one back was tried as often too.
pub const MAX_TRIES: u32 = 5;
/// What a change of version could rewrite, or what a put-back needs.
const STATE_FILES: [&str; 5] = [
    "ghostship.json",
    "registries.json",
    "passkeys",
    "passkey-once",
    "watch.json",
];
/// The most one of them is.
const MAX_STATE: u64 = 4 * 1024 * 1024;

/// How Ghostship is run here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runs {
    /// systemd makes its container from a quadlet file.
    Quadlet { unit: String },
    /// Docker, or `podman run`: the old container is set aside and a new one
    /// made from its settings.
    Container,
}

/// Where a run is. Each step can be done again after a crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Fetch,
    /// Stop the old one and copy its state.
    Swap,
    /// Start the new one.
    Start,
    Watch,
    PutBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub run: u64,
    pub started: i64,
    /// Bottleship's version: nothing newer is taken.
    pub bottleship: String,
    /// The engine socket and systemd's bus, as Ghostship reaches them: the
    /// helper has no settings of its own.
    pub socket: String,
    pub systemd: Option<String>,
    /// Ghostship's container, and the image it ran.
    pub name: String,
    pub old_id: String,
    pub old_image: String,
    /// The tag its file or container names.
    pub reference: String,
    pub runs: Runs,
    /// The user namespace to make a container with, in words the engine takes
    /// back. `None`: as Ghostship's own says.
    #[serde(default)]
    pub userns: Option<String>,
    /// The old container's restart policy (a container, not a quadlet).
    #[serde(default)]
    pub restart_policy: Option<String>,
    #[serde(default)]
    pub restart_retries: Option<i64>,
    pub stage: Stage,
    #[serde(default)]
    pub new_image: Option<String>,
    #[serde(default)]
    pub new_id: Option<String>,
    /// The new version, as its label says.
    #[serde(default)]
    pub to: Option<String>,
    /// The running version, as its label says.
    #[serde(default)]
    pub from: String,
    /// When the old one was stopped.
    #[serde(default)]
    pub swapped: i64,
    /// The new one has reached Bottleship. Noted before anything is removed,
    /// so that a helper starting again finishes and doesn't judge it anew.
    #[serde(default)]
    pub arrived: bool,
    /// The old container couldn't be removed: tried again once the run is
    /// closed, which makes room on a full disk.
    #[serde(skip)]
    pub left: bool,
    /// What `ghostship:previous` named before this run.
    #[serde(default)]
    pub before_previous: Option<String>,
    /// Why it is being put back.
    #[serde(default)]
    pub failed: Option<Ended>,
    /// How often a helper began its work: none yet means it has touched
    /// nothing.
    #[serde(default)]
    pub tries: u32,
    /// How often Ghostship started a helper again.
    #[serde(default)]
    pub starts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Last {
    outcome: Outcome,
    /// Bottleship has it.
    #[serde(default)]
    kept: bool,
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("self-update")
}

fn journal_file(data: &Path) -> PathBuf {
    folder(data).join("journal.json")
}

/// Whether a run is going on.
pub fn open(data: &Path) -> bool {
    journal_file(data).exists()
}

/// Whether a start at `now` was made by an update: a run is going on, or
/// ended a moment ago (a put-back ends its run just after it has started the
/// old version, which may still be on its way up).
pub fn started_by_update(data: &Path, now: i64) -> bool {
    open(data) || last(data).is_some_and(|last| now.saturating_sub(last.outcome.ended) < 120)
}

/// The run going on. One that can't be read is none: [`tidy`] removes it.
pub fn journal(data: &Path) -> Option<Journal> {
    serde_json::from_slice(&std::fs::read(journal_file(data)).ok()?).ok()
}

/// Whether there is no run: no journal, or text that is none. One that only
/// can't be read just now (too many open files, a disk error) says nothing,
/// and nothing is cleared away on its account.
pub fn no_run(data: &Path) -> bool {
    match std::fs::read(journal_file(data)) {
        Ok(bytes) => serde_json::from_slice::<Journal>(&bytes).is_err(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Writes `bytes` to `path` in this folder, owner-only, and makes sure they
/// are on disk.
fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let part = path.with_extension("part");
    // A leftover, or a link someone put there, is never written through.
    match std::fs::remove_file(&part) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&part)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&part, path)?;
    std::fs::File::open(folder)?.sync_all()
}

fn put_json(path: &Path, what: &impl Serialize) -> Result<(), String> {
    serde_json::to_vec(what)
        .map_err(|e| e.to_string())
        .and_then(|bytes| put(path, &bytes).map_err(|e| e.to_string()))
}

pub fn write(data: &Path, journal: &Journal) -> Result<(), String> {
    put_json(&journal_file(data), journal)
        .map_err(|e| format!("the update couldn't be noted down ({e})"))
}

/// Takes back a run that never began.
pub fn withdraw(data: &Path) {
    let _ = std::fs::remove_file(journal_file(data));
}

/// Takes a file out of the copy a put-back would use: what is taken away
/// while a run goes on must not come back with it.
pub fn drop_copy(data: &Path, name: &str) {
    match std::fs::remove_file(copy_of(data, name)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("The update's copy of {name} couldn't be removed: {error}");
        }
        _ => {}
    }
}

/// Where the copy of a state file is while a run goes on.
pub fn copy_of(data: &Path, name: &str) -> PathBuf {
    folder(data).join("state").join(name)
}

/// Ends the run: its outcome is kept for Bottleship, the copy of the state
/// and the journal go.
pub fn close(data: &Path, journal: &Journal, result: Ended, now: i64) {
    let outcome = Outcome {
        run: journal.run,
        started: journal.started,
        ended: now,
        from: journal.from.clone(),
        to: journal.to.clone(),
        result,
    };
    let last = Last {
        outcome,
        kept: false,
    };
    let kept_at = folder(data).join("outcome.json");
    let unsaved = put_json(&kept_at, &last).is_err();
    let _ = std::fs::remove_dir_all(folder(data).join("state"));
    let _ = std::fs::remove_file(folder(data).join("progress.json"));
    let _ = std::fs::remove_file(journal_file(data));
    // On a full disk the run's own files are the room it is written into.
    // Without this Bottleship would never hear how the run ended.
    if unsaved && let Err(error) = put_json(&kept_at, &last) {
        eprintln!("The update's outcome couldn't be saved: {error}");
    }
}

/// Removes what a run left behind when none is going on.
pub fn tidy(data: &Path) {
    if !no_run(data) {
        return;
    }
    let _ = std::fs::remove_file(journal_file(data));
    let _ = std::fs::remove_dir_all(folder(data).join("state"));
}

fn last(data: &Path) -> Option<Last> {
    serde_json::from_slice(&std::fs::read(folder(data).join("outcome.json")).ok()?).ok()
}

/// The last run's outcome, and whether Bottleship has it.
pub fn outcome(data: &Path) -> Option<(Outcome, bool)> {
    last(data).map(|last| (last.outcome, last.kept))
}

/// Bottleship has the outcome of `run`.
pub fn kept(data: &Path, run: u64) {
    if let Some(mut last) = last(data)
        && last.outcome.run == run
    {
        last.kept = true;
        let _ = put_json(&folder(data).join("outcome.json"), &last);
    }
}

/// The image that was put back last: not tried again.
pub fn refused(data: &Path) -> Option<String> {
    std::fs::read_to_string(folder(data).join("refused")).ok()
}

pub fn refuse(data: &Path, image: &str) {
    if let Err(error) = put(&folder(data).join("refused"), image.as_bytes()) {
        eprintln!("The image that failed couldn't be noted: {error}");
    }
}

/// The ids of containers updates have set aside, newest last.
const SET_ASIDE: &str = "set-aside";
const SET_ASIDE_KEPT: usize = 8;

pub fn set_aside(data: &Path) -> Vec<String> {
    std::fs::read_to_string(folder(data).join(SET_ASIDE))
        .map(|ids| ids.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Noted before the old container is renamed: one left behind is known as ours.
pub fn note_aside(data: &Path, id: &str) -> Result<(), String> {
    let mut ids = set_aside(data);
    ids.retain(|one| one != id);
    ids.push(id.to_string());
    let kept = ids.len().saturating_sub(SET_ASIDE_KEPT);
    put(
        &folder(data).join(SET_ASIDE),
        ids[kept..].join("\n").as_bytes(),
    )
    .map_err(|e| format!("the old container couldn't be noted down ({e})"))
}

/// Copies the state files, once the old Ghostship has stopped. The copy stays
/// in the data folder: nobody new can read it.
pub fn copy_state(data: &Path) -> Result<(), String> {
    let state = folder(data).join("state");
    let _ = std::fs::remove_dir_all(&state);
    for name in STATE_FILES {
        let path = data.join(name);
        let Ok(found) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !found.is_file() || found.len() > MAX_STATE {
            return Err(format!("{name} isn't a file Ghostship wrote"));
        }
        std::fs::read(&path)
            .and_then(|bytes| put(&state.join(name), &bytes))
            .map_err(|e| format!("{name} couldn't be copied ({e})"))?;
    }
    Ok(())
}

/// Puts the copied state back after the new version had it. What was used up
/// meanwhile stays used up: changes are locked, codes up to `now` are refused
/// and a passkey approval needs a new number.
pub fn restore_state(data: &Path, now: i64) -> Result<(), String> {
    let state = folder(data).join("state");
    let file = data.join("ghostship.json");
    let later = Paired::load(&file);
    // The pairing is written once, with the newer marks already in it: a try
    // cut off between a plain copy and the marks would lose them.
    let kept = Paired::load(&state.join("ghostship.json"));
    for name in STATE_FILES
        .into_iter()
        .filter(|name| kept.is_none() || *name != "ghostship.json")
    {
        match std::fs::read(state.join(name)) {
            Ok(bytes) => put(&data.join(name), &bytes)
                .map_err(|e| format!("{name} couldn't be put back ({e})"))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("the copy of {name} can't be read ({error})")),
        }
    }
    let _ = std::fs::remove_file(data.join("passkey-once"));
    if let Some(mut paired) = kept.or_else(|| Paired::load(&file)) {
        let later_step = later.as_ref().and_then(|later| later.last_code_step);
        paired.unlocked_until = None;
        paired.last_code_step = paired.last_code_step.max(later_step).max(Some(now / 30));
        paired.codes_refused |= later.is_some_and(|later| later.codes_refused);
        paired
            .save(&file)
            .map_err(|e| format!("the pairing couldn't be saved ({e})"))?;
    }
    Ok(())
}

/// What the never-older rule looks at.
pub struct Found<'a> {
    /// The tag still names the image that runs.
    pub same_image: bool,
    /// The tag names the image that was put back last.
    pub refused: bool,
    /// The running image's version label.
    pub running: &'a str,
    /// This program's own version.
    pub own: &'a str,
    /// The new image's version label.
    pub new: Option<&'a str>,
    /// Bottleship's version.
    pub bottleship: &'a str,
}

fn version(label: &str) -> Option<Version> {
    Version::parse(label.strip_prefix('v').unwrap_or(label)).ok()
}

fn core(version: &Version) -> (u64, u64, u64) {
    (version.major, version.minor, version.patch)
}

/// Why the image under the tag is not taken; `None` if it is.
pub fn decide(found: &Found) -> Option<Ended> {
    if found.same_image {
        return Some(Ended::AlreadyNewest);
    }
    let Some(new) = found.new.and_then(version) else {
        return Some(Ended::NoVersion);
    };
    match version(found.running) {
        // A nightly's label names its commit: the same label is the same
        // build. A release may be built again under its number.
        Some(running) if new == running && !new.pre.is_empty() => {
            return Some(Ended::AlreadyNewest);
        }
        Some(running) if new < running => return Some(Ended::ImageOlder),
        // Older nightlies have no number: only x.y.z can be compared.
        None if version(found.own).is_none_or(|own| core(&new) < core(&own)) => {
            return Some(Ended::ImageOlder);
        }
        _ => {}
    }
    if version(found.bottleship).is_none_or(|theirs| core(&new) > core(&theirs)) {
        return Some(Ended::BottleshipOlder);
    }
    found.refused.then_some(Ended::PutBackBefore)
}

/// Whether the new Ghostship is talking to Bottleship: connected, and has
/// heard from it. The old one's heartbeat is removed before the new one is
/// started, so this is never compared with the clock, which can be set back in
/// the middle of an update. The container's health check is no use here: it
/// stays healthy for minutes without a connection.
pub fn arrived(beat: &crate::health::Beat) -> bool {
    beat.connected && beat.heard > 0 && beat.heard >= beat.started
}

/// Removes the heartbeat in the data folder, so that the next one there is
/// from whatever starts next.
pub fn forget_beat(data: &Path) -> Result<(), String> {
    match std::fs::remove_file(data.join("health.json")) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("the old heartbeat couldn't be removed ({error})"))
        }
        _ => Ok(()),
    }
}

/// The update's helper, for host watch, which would otherwise report it at
/// every update as new and as holding the engine's socket. Only around a run:
/// at any other time a container by that name is reported like any other.
pub fn helper_of_a_run(data: &Path, now: i64, name: &str, labelled: bool) -> bool {
    name == HELPER
        && labelled
        && (open(data)
            || last(data)
                .is_some_and(|last| now.saturating_sub(last.outcome.ended) < AGAIN_SECONDS))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
