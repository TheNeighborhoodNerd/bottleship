//! Images (C5 Task 9): tag, save a container as an image, search, and
//! move a `.tar` in pages through a file in the data folder
//! (`images-moving/`, owner-only; at most [`MAX_MOVES`] at once, kept in
//! one list so two at the same moment can't both slip in; each removed
//! when done or when nothing happened to it for [`MOVE_SECONDS`]; copies
//! of apps' files have places of their own, see [`Kind`]; never more than
//! [`MAX_IMPORT_BYTES`], and only with that much room left on the disk).
//! Pull is the update's own pull.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use bollard::Docker;
use bollard::models::ContainerConfig;
use bollard::query_parameters::{
    CommitContainerOptions, ImportImageOptions, ListContainersOptionsBuilder,
    RemoveImageOptionsBuilder, SearchImagesOptions, TagImageOptions,
};
use futures_util::StreamExt;
use ghostship_proto::images::{
    MAX_IMPORT_BYTES, MAX_MOVES, MAX_SEARCH, MOVE_SECONDS, PAGE_BYTES, SearchHit, WORD, clean_hits,
    move_ok,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// The biggest image saved for download: the same as an upload.
pub const MAX_EXPORT_BYTES: u64 = MAX_IMPORT_BYTES;
/// Room left on the disk after a move, whatever its size.
pub const KEEP_FREE_BYTES: u64 = 1 << 30;

/// What is being moved. Each kind has [`MAX_MOVES`] places of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Image,
    /// An app's file, for an import ([`crate::app_files`]).
    AppFile,
}

impl Kind {
    /// How long nothing may happen to one before it is given up.
    fn patience(self) -> Duration {
        Duration::from_secs(match self {
            Self::Image => MOVE_SECONDS,
            Self::AppFile => ghostship_proto::app_files::IDLE_SECONDS,
        })
    }

    fn full(self) -> String {
        let what = match self {
            Self::Image => "images are moving",
            Self::AppFile => "files are being copied for an import",
        };
        format!("{MAX_MOVES} {what} already: try again when one is done")
    }
}

#[derive(Debug)]
struct Move {
    kind: Kind,
    /// When something last happened to it.
    last: Instant,
    /// The machine is busy with it now: it isn't given up meanwhile.
    working: bool,
    /// No other move has this number, also not a later one of the same name.
    number: u64,
}

impl Move {
    fn given_up(&self, now: Instant) -> bool {
        !self.working && now.saturating_duration_since(self.last) >= self.kind.patience()
    }
}

/// The moves under way (by data folder and name). Checked and changed under
/// one lock: a move holds its place from start to [`end`].
type Moves = HashMap<(PathBuf, String), Move>;
static MOVES: LazyLock<Mutex<Moves>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Moves ended before they had a place: the two requests are worked on side
/// by side. They don't begin any more. Locked only with [`MOVES`] held.
static ENDED_EARLY: Mutex<VecDeque<(PathBuf, String)>> = Mutex::new(VecDeque::new());
const MAX_ENDED_EARLY: usize = 64;
/// How often a save that waits for the engine looks whether it still has
/// its place.
const STILL_WANTED: Duration = Duration::from_secs(1);
const NOT_WANTED: &str = "it was ended";

use crate::containers::{Target, is_protected};

pub fn refusal(allowed: &[String]) -> Option<String> {
    (!allowed.iter().any(|word| word == WORD))
        .then(|| format!("this machine doesn't allow \"{WORD}\""))
}

/// Why this machine refuses one image action, beyond [`refusal`]
/// (2026-12-24). Saving a container as an image copies its files and its
/// hidden values into something that can be downloaded or run with another
/// program: that needs `console`, as reading them does.
pub fn act_refusal(act: &ghostship_proto::images::ImageAct, allowed: &[String]) -> Option<String> {
    let word = ghostship_proto::reveal::WORD;
    (matches!(act, ghostship_proto::images::ImageAct::Commit { .. })
        && !allowed.iter().any(|allowed| allowed == word))
    .then(|| {
        format!(
            "saving a container as an image copies its files and hidden values: this machine doesn't allow \"{word}\" (only its own GHOSTSHIP_ALLOW can)"
        )
    })
}

/// `registry/name:tag` → (`registry/name`, `tag`); no tag is `latest`.
pub fn split_reference(reference: &str) -> (String, String) {
    let last_slash = reference.rfind('/').map_or(0, |at| at + 1);
    match reference[last_slash..].rfind(':') {
        Some(at) => (
            reference[..last_slash + at].to_string(),
            reference[last_slash + at + 1..].to_string(),
        ),
        None => (reference.to_string(), "latest".to_string()),
    }
}

/// A name a container of this machine was made from (2026-12-24). Such a
/// name stays on its image: a container made again, or a quadlet started
/// again, is made from whatever its name says then, with the powers the
/// machine gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The name with its tag, as the container has it.
    pub name: String,
    pub container: String,
    /// The image the container runs.
    pub made_from: String,
    /// The image the name says now; `None`: no image has the name.
    pub image: Option<String>,
}

/// A name in its plainest form, to compare two: with its tag, without
/// `localhost/`, `docker.io/` and `library/` (Podman and Docker write the
/// same image's name differently).
pub fn plain_name(reference: &str) -> String {
    let (repository, tag) = split_reference(reference.trim());
    let repository = repository.strip_prefix("localhost/").unwrap_or(&repository);
    format!("{}:{tag}", crate::update::normal_repository(repository))
}

/// The container made from `name`, if one was.
pub fn holder<'a>(held: &'a [Held], name: &str) -> Option<&'a str> {
    let name = plain_name(name);
    held.iter()
        .find(|one| plain_name(&one.name) == name)
        .map(|one| one.container.as_str())
}

/// The image a name says now; `None`: no image has it. An engine that
/// can't say is an error, never "no image" (a name read as free could be
/// taken away from its image).
async fn image_named(docker: &Docker, name: &str) -> Result<Option<String>, String> {
    match docker.inspect_image(name).await {
        Ok(image) => Ok(image.id),
        Err(bollard::errors::Error::DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(None),
        Err(error) => Err(format!("can't read the image {name}: {error}")),
    }
}

/// A name held without a container: one a stack file here names, or one a
/// quadlet seen running here was made from. systemd removes a stopped
/// quadlet's container, and a compose project's go when it is taken down,
/// so their names would be free to move just then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    /// What holds it, as said in a refusal: "the stack file web.container".
    pub by: String,
}

/// The names the stack files hold ([`ghostship_proto::stacks::files::held_image_names`]).
pub fn names_in_files(files: &[crate::stacks::FoundFile]) -> Vec<Named> {
    use ghostship_proto::stacks::files::{file_kind, held_image_names};
    let mut named: Vec<Named> = Vec::new();
    for file in files {
        let Some(kind) = file_kind(&file.name) else {
            continue;
        };
        for name in held_image_names(kind, &file.text) {
            if !named.iter().any(|known| known.name == name) {
                named.push(Named {
                    name,
                    by: format!("the stack file {}", file.name),
                });
            }
        }
    }
    named
}

/// A quadlet's container seen on this machine: remembered in the data
/// folder, so its name stays held while its unit is stopped.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SeenQuadlet {
    pub unit: String,
    pub image: String,
}

/// By container name.
pub type Seen = std::collections::BTreeMap<String, SeenQuadlet>;

/// The most quadlet containers remembered. A full list takes no new one
/// (never drops one to make room: that would let new containers push a
/// stopped one out).
pub const MAX_SEEN: usize = 300;

fn seen_path(data: &Path) -> PathBuf {
    data.join("quadlet-images.json")
}

/// The remembered quadlets. A file that can't be read is an error, never
/// "none remembered" ([`crate::files::read_kept`]).
pub fn seen(data: &Path) -> Result<Seen, String> {
    crate::files::read_kept(&seen_path(data))
}

static SEEN_LOCK: Mutex<()> = Mutex::new(());
static SEEN_TROUBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn save_seen(data: &Path, all: &Seen) {
    let saved = serde_json::to_vec(all)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::files::write_private(&seen_path(data), &bytes));
    if let Err(error) = saved {
        eprintln!("The list of quadlet images couldn't be saved: {error}");
    }
}

/// The quadlet containers in a container list, with the name each was made
/// from (none for one pinned to an exact image).
pub fn quadlets_in(containers: &[bollard::models::ContainerSummary]) -> Seen {
    let mut found = Seen::new();
    for container in containers {
        let labels = container.labels.as_ref();
        let unit = labels.and_then(|labels| labels.get("PODMAN_SYSTEMD_UNIT"));
        let Some(unit) = ghostship_proto::podman::quadlet_unit(unit.map(String::as_str)) else {
            continue;
        };
        let name = container
            .names
            .as_ref()
            .and_then(|names| names.first())
            .map(|name| name.trim_start_matches('/').to_string());
        let image = container
            .image
            .as_deref()
            .and_then(crate::update::reference);
        if let (Some(name), Some(image)) = (name, image) {
            found.insert(
                name,
                SeenQuadlet {
                    unit: unit.to_string(),
                    image,
                },
            );
        }
    }
    found
}

/// `all` with the quadlets seen `now`, and whether one found no room.
/// `None`: nothing to save.
pub fn with_seen(all: &Seen, now: &Seen) -> (Option<Seen>, bool) {
    let mut next = all.clone();
    let mut full = false;
    for (name, quadlet) in now {
        if next.get(name) == Some(quadlet) {
            continue;
        }
        if next.len() >= MAX_SEEN && !next.contains_key(name) {
            full = true;
            continue;
        }
        next.insert(name.clone(), quadlet.clone());
    }
    ((next != *all).then_some(next), full)
}

/// Remembers the quadlet containers of a container list. `true`: the list
/// is full and one wasn't taken (worth a [`forget_gone`]).
pub fn remember_seen(data: &Path, now: &Seen) -> bool {
    if now.is_empty() {
        return false;
    }
    let _one = SEEN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A list that can't be read is left as it is, never written over.
    let all = match seen(data) {
        Ok(all) => all,
        Err(why) => {
            crate::files::say_once(&SEEN_TROUBLE, &why);
            return false;
        }
    };
    let (next, full) = with_seen(&all, now);
    if let Some(next) = next {
        save_seen(data, &next);
    }
    full
}

/// Forgets the remembered quadlets whose unit systemd no longer knows
/// (its file is gone). One that systemd can't be asked about stays.
pub async fn forget_gone(data: &Path, bus: &zbus::Connection) {
    let mut gone = Vec::new();
    for (name, quadlet) in seen(data).unwrap_or_default() {
        if let Ok((load, _)) = crate::systemd::load_state(bus, &quadlet.unit).await
            && load == "not-found"
        {
            gone.push(name);
        }
    }
    if gone.is_empty() {
        return;
    }
    let _one = SEEN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Ok(mut all) = seen(data) else {
        return;
    };
    all.retain(|name, _| !gone.contains(name));
    save_seen(data, &all);
}

/// The remembered quadlets as held names. An error if the list can't be
/// read: no name is moved then.
pub fn names_seen(data: &Path) -> Result<Vec<Named>, String> {
    Ok(seen(data)?
        .into_iter()
        .map(|(name, quadlet)| Named {
            name: quadlet.image,
            by: format!("{name} ({})", quadlet.unit),
        })
        .collect())
}

/// The names held on this machine: the ones its containers were made
/// from, then `named` (stack files, remembered quadlets). An engine that
/// can't say is an error: nothing is named then. `named` is `None` on a
/// machine that lets Bottleship write stacks with any power: it can run
/// any image there with any power, so no name is held.
pub async fn held_names(docker: &Docker, named: Option<&[Named]>) -> Result<Vec<Held>, String> {
    let Some(named) = named else {
        return Ok(Vec::new());
    };
    let containers = docker
        .list_containers(Some(
            ListContainersOptionsBuilder::default().all(true).build(),
        ))
        .await
        .map_err(|error| format!("can't read this machine's containers: {error}"))?;
    let mut held: Vec<Held> = Vec::new();
    for container in containers {
        let Some(id) = container.id else { continue };
        let one = match docker.inspect_container(&id, None).await {
            Ok(one) => one,
            // Removed meanwhile: it holds nothing.
            Err(bollard::errors::Error::DockerResponseServerError {
                status_code: 404, ..
            }) => continue,
            Err(error) => {
                return Err(format!(
                    "can't read one of this machine's containers: {error}"
                ));
            }
        };
        let wanted = one
            .config
            .and_then(|config| config.image)
            .unwrap_or_default();
        // Pinned to one exact image: no name to move.
        let Some(name) = crate::update::reference(&wanted) else {
            continue;
        };
        if held.iter().any(|known| known.name == name) {
            continue;
        }
        let image = image_named(docker, &name).await?;
        held.push(Held {
            name,
            container: one.name.unwrap_or(id).trim_start_matches('/').to_string(),
            made_from: one.image.unwrap_or_default(),
            image,
        });
    }
    for one in named {
        let Some(name) = crate::update::reference(&one.name) else {
            continue;
        };
        if held.iter().any(|known| known.name == name) {
            continue;
        }
        let image = image_named(docker, &name).await?;
        held.push(Held {
            name,
            container: one.by.clone(),
            made_from: String::new(),
            image,
        });
    }
    Ok(held)
}

/// Whether a held name says another image than it did, and not the one its
/// container runs.
pub fn moved(held: &Held, now: Option<&str>) -> bool {
    now.is_some_and(|now| Some(now) != held.image.as_deref() && now != held.made_from)
}

/// Puts back every held name that moved since `before`: onto the image it
/// had, or off the image it was given if it had none. The names put back.
pub async fn put_back(docker: &Docker, before: &[Held]) -> Vec<String> {
    let mut back = Vec::new();
    for held in before {
        let now = match image_named(docker, &held.name).await {
            Ok(now) => now,
            Err(_) => {
                back.push(format!(
                    "{} (it couldn't be checked: check it on the machine)",
                    held.name
                ));
                continue;
            }
        };
        if !moved(held, now.as_deref()) {
            continue;
        }
        let (repo, tag) = split_reference(&held.name);
        let done = match &held.image {
            Some(image) => docker
                .tag_image(
                    image,
                    Some(TagImageOptions {
                        repo: Some(repo),
                        tag: Some(tag),
                    }),
                )
                .await
                .is_ok(),
            None => docker
                .remove_image(
                    &held.name,
                    Some(RemoveImageOptionsBuilder::default().force(false).build()),
                    None,
                )
                .await
                .is_ok(),
        };
        back.push(if done {
            held.name.clone()
        } else {
            format!(
                "{} (it couldn't be put back: check it on the machine)",
                held.name
            )
        });
    }
    back
}

fn held_refusal(held: &[Held], name: &str) -> Option<String> {
    holder(held, name).map(|container| {
        format!(
            "{container} uses the name {name}: a name a container or a stack here uses stays on its image. Choose another name"
        )
    })
}

fn back_refusal(back: &[String]) -> Option<String> {
    (!back.is_empty()).then(|| {
        format!(
            "containers or stacks here use {}: those names stay on the images they had",
            back.join(", ")
        )
    })
}

pub async fn tag(
    docker: &Docker,
    source: &str,
    target: &str,
    named: Option<&[Named]>,
) -> Result<String, String> {
    let held = held_names(docker, named).await?;
    if let Some(why) = held_refusal(&held, target) {
        return Err(why);
    }
    let (repo, tag) = split_reference(target);
    docker
        .tag_image(
            source,
            Some(TagImageOptions {
                repo: Some(repo),
                tag: Some(tag),
            }),
        )
        .await
        .map_err(|error| format!("can't name {source} {target}: {error}"))?;
    // Again by what the engine says, however it reads the name.
    if let Some(why) = back_refusal(&put_back(docker, &held).await) {
        return Err(why);
    }
    Ok(format!("{source} is also {target}"))
}

pub async fn commit(
    docker: &Docker,
    target: &Target,
    own_id: &str,
    image: &str,
    comment: &str,
    named: Option<&[Named]>,
) -> Result<String, String> {
    if is_protected(target, own_id) {
        return Err(format!("{} is protected", target.name));
    }
    let held = held_names(docker, named).await?;
    if let Some(why) = held_refusal(&held, image) {
        return Err(why);
    }
    let (repo, tag) = split_reference(image);
    let options = CommitContainerOptions {
        container: Some(target.id.clone()),
        repo: Some(repo),
        tag: Some(tag),
        comment: (!comment.is_empty()).then(|| comment.to_string()),
        pause: true,
        ..CommitContainerOptions::default()
    };
    docker
        .commit_container(options, ContainerConfig::default())
        .await
        .map_err(|error| format!("can't save {} as an image: {error}", target.name))?;
    if let Some(why) = back_refusal(&put_back(docker, &held).await) {
        return Err(why);
    }
    Ok(format!("saved {} as {image}", target.name))
}

pub async fn search(docker: &Docker, term: &str) -> Result<Vec<SearchHit>, String> {
    let found = docker
        .search_images(SearchImagesOptions {
            term: term.trim().to_string(),
            limit: Some(i32::try_from(MAX_SEARCH).unwrap_or(25)),
            filters: None,
        })
        .await
        .map_err(|error| format!("can't search: {error}"))?;
    let hits: Vec<SearchHit> = found
        .into_iter()
        .map(|item| SearchHit {
            name: item.name.unwrap_or_default(),
            description: item.description.unwrap_or_default(),
            stars: u64::try_from(item.star_count.unwrap_or(0).max(0)).unwrap_or(0),
            official: item.is_official.unwrap_or(false),
        })
        .collect();
    Ok(clean_hits(&hits))
}

fn folder(data: &Path) -> PathBuf {
    data.join("images-moving")
}

fn path(data: &Path, name: &str, ending: &str) -> Result<PathBuf, String> {
    if !move_ok(name) {
        return Err("that isn't a download or upload".to_string());
    }
    Ok(folder(data).join(format!("{name}.{ending}")))
}

/// Removes what a stop in the middle of a move or an import left behind.
/// For the start, before anything can be moving.
pub fn clear_moves(data: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(folder(data)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn moves() -> std::sync::MutexGuard<'static, Moves> {
    MOVES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn ended_early() -> std::sync::MutexGuard<'static, VecDeque<(PathBuf, String)>> {
    ENDED_EARLY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Takes one of the [`MAX_MOVES`] places of its kind for `name`, or says why
/// not. Those given up are freed first; their names come back so their files
/// can go.
fn reserve(data: &Path, name: &str, kind: Kind, now: Instant) -> Result<Vec<String>, String> {
    let mut moves = moves();
    let key = (data.to_path_buf(), name.to_string());
    if ended_early().contains(&key) {
        return Err(NOT_WANTED.to_string());
    }
    let stale: Vec<String> = moves
        .iter()
        .filter(|((folder, _), one)| folder == data && one.given_up(now))
        .map(|((_, name), _)| name.clone())
        .collect();
    for old in &stale {
        moves.remove(&(data.to_path_buf(), old.clone()));
    }
    let taken = moves
        .iter()
        .filter(|((folder, _), one)| folder == data && one.kind == kind)
        .count();
    if taken >= MAX_MOVES {
        return Err(kind.full());
    }
    let one = Move {
        kind,
        last: now,
        working: false,
        number: NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    };
    moves.insert(key, one);
    Ok(stale)
}

fn release(data: &Path, name: &str) {
    moves().remove(&(data.to_path_buf(), name.to_string()));
}

/// Something happened to a move: its time starts again.
fn touch(data: &Path, name: &str, working: Option<bool>) {
    if let Some(one) = moves().get_mut(&(data.to_path_buf(), name.to_string())) {
        one.last = Instant::now();
        one.working = working.unwrap_or(one.working);
    }
}

/// Keeps a move while the machine works on it, until this is dropped.
struct Working<'a> {
    data: &'a Path,
    name: &'a str,
    /// Its move's; `None` when that ended before this began.
    number: Option<u64>,
}

impl<'a> Working<'a> {
    fn on(data: &'a Path, name: &'a str) -> Self {
        touch(data, name, Some(true));
        let number = number(data, name);
        Self { data, name, number }
    }

    /// Whether the move still has its place.
    fn wanted(&self) -> bool {
        self.number.is_some() && number(self.data, self.name) == self.number
    }
}

fn number(data: &Path, name: &str) -> Option<u64> {
    moves()
        .get(&(data.to_path_buf(), name.to_string()))
        .map(|one| one.number)
}

impl Drop for Working<'_> {
    fn drop(&mut self) {
        if self.wanted() {
            touch(self.data, self.name, Some(false));
        }
    }
}

/// How long until `name` could be given up; `None` once it has no place.
fn time_left(data: &Path, name: &str, now: Instant) -> Option<Duration> {
    let moves = moves();
    let one = moves.get(&(data.to_path_buf(), name.to_string()))?;
    let patience = one.kind.patience();
    Some(if one.working {
        patience
    } else {
        patience.saturating_sub(now.saturating_duration_since(one.last))
    })
}

/// Removes a move's files once it is given up, whether or not another
/// begins: a copy can hold passwords.
async fn drop_when_given_up(data: PathBuf, name: String) {
    while let Some(left) = time_left(&data, &name, Instant::now()) {
        if left.is_zero() {
            end(&data, &name).await;
            return;
        }
        tokio::time::sleep(left).await;
    }
}

/// Bytes free for Ghostship in `dir`.
pub(crate) fn free_bytes(dir: &Path) -> Option<u64> {
    let disk = rustix::fs::statvfs(dir).ok()?;
    Some(disk.f_bavail.saturating_mul(disk.f_frsize))
}

/// Whether `bytes` fit with [`KEEP_FREE_BYTES`] to spare.
pub fn room_for(free: u64, bytes: u64) -> bool {
    free >= bytes.saturating_add(KEEP_FREE_BYTES)
}

/// A move's file, made new and owner-only.
async fn create_private(file_path: &Path) -> std::io::Result<tokio::fs::File> {
    tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file_path)
        .await
}

/// Takes a place for `name` and checks there is room for `bytes`: old
/// moves' files go (from this run or an earlier one).
async fn make_room(data: &Path, name: &str, bytes: u64, kind: Kind) -> Result<(), String> {
    let dir = folder(data);
    tokio::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .await
        .map_err(|error| format!("can't make the folder for moving images: {error}"))?;
    let stale = reserve(data, name, kind, Instant::now())?;
    for old in stale {
        end(data, &old).await;
    }
    let mut entries = match tokio::fs::read_dir(&dir).await {
        Ok(entries) => entries,
        Err(error) => {
            release(data, name);
            return Err(format!("can't read the folder for moving images: {error}"));
        }
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let old = entry
            .metadata()
            .await
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|at| at.elapsed().ok())
            .is_none_or(|age| age >= Duration::from_secs(MOVE_SECONDS));
        // One still being read was written long ago too.
        let moving = entry
            .path()
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| time_left(data, stem, Instant::now()).is_some());
        if old && !moving {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
    if !free_bytes(&dir).is_some_and(|free| room_for(free, bytes)) {
        release(data, name);
        return Err("there isn't enough room on the machine's disk for that".to_string());
    }
    tokio::spawn(drop_when_given_up(data.to_path_buf(), name.to_string()));
    Ok(())
}

/// Save the image to a file; its size.
pub async fn export_start(
    docker: &Docker,
    data: &Path,
    image: &str,
    export: &str,
) -> Result<u64, String> {
    let known = docker
        .inspect_image(image)
        .await
        .ok()
        .and_then(|found| found.size)
        .and_then(|size| u64::try_from(size).ok())
        .unwrap_or(0);
    if known > MAX_EXPORT_BYTES {
        return Err(format!("{image} is too big to download"));
    }
    let slow = docker.clone().with_timeout(Duration::from_secs(600));
    let saving = slow.export_image(image);
    let known = (known, MAX_EXPORT_BYTES);
    save(data, export, Kind::Image, known, image, saving).await
}

/// Saves what the engine sends to a move's file; its size. `known`, `most`:
/// about how big it will be, and may be. `what` names it in a refusal.
/// Stops once the move is ended, and lets go of the engine's answer.
pub(crate) async fn save(
    data: &Path,
    export: &str,
    kind: Kind,
    (known, most): (u64, u64),
    what: &str,
    saving: impl futures_util::Stream<Item = Result<hyper::body::Bytes, bollard::errors::Error>>,
) -> Result<u64, String> {
    let file_path = path(data, export, "tar")?;
    make_room(data, export, known, kind).await?;
    let working = Working::on(data, export);
    let mut file = match create_private(&file_path).await {
        Ok(file) => file,
        Err(error) => {
            release(data, export);
            return Err(format!("can't save {what}: {error}"));
        }
    };
    let mut saving = std::pin::pin!(saving);
    let mut size: u64 = 0;
    loop {
        let chunk = tokio::time::timeout(STILL_WANTED, saving.next()).await;
        if !working.wanted() {
            // Ended just before the file was made, it is still there.
            let _ = tokio::fs::remove_file(&file_path).await;
            return Err(format!("can't save {what}: {NOT_WANTED}"));
        }
        let chunk = match chunk {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(_) => continue,
        };
        let written = match chunk {
            Ok(bytes) if size + bytes.len() as u64 > most => {
                Err("it is too big to download".to_string())
            }
            Ok(bytes) => file
                .write_all(&bytes)
                .await
                .map(|()| bytes.len())
                .map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        match written {
            Ok(length) => size += length as u64,
            Err(why) => {
                drop(file);
                end(data, export).await;
                return Err(format!("can't save {what}: {why}"));
            }
        }
    }
    if let Err(error) = file.flush().await {
        drop(file);
        end(data, export).await;
        return Err(format!("can't save {what}: {error}"));
    }
    Ok(size)
}

/// One page of a saved image, and whether it is the last.
pub async fn export_page(
    data: &Path,
    export: &str,
    offset: u64,
) -> Result<(Vec<u8>, bool), String> {
    let file_path = path(data, export, "tar")?;
    touch(data, export, None);
    let mut file = tokio::fs::File::open(&file_path)
        .await
        .map_err(|_| "that download is over: start it again".to_string())?;
    let length = file
        .metadata()
        .await
        .map_err(|error| error.to_string())?
        .len();
    file.seek(std::io::SeekFrom::Start(offset.min(length)))
        .await
        .map_err(|error| error.to_string())?;
    let mut page = vec![0; PAGE_BYTES];
    let mut filled = 0;
    while filled < PAGE_BYTES {
        let read = file
            .read(&mut page[filled..])
            .await
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    page.truncate(filled);
    Ok((page, offset + filled as u64 >= length))
}

/// [`end`] as Bottleship asks for it: also for a move that is only about to
/// begin.
pub async fn end_asked(data: &Path, name: &str) {
    if move_ok(name) {
        let key = (data.to_path_buf(), name.to_string());
        let moves = moves();
        if !moves.contains_key(&key) {
            let mut early = ended_early();
            if early.len() >= MAX_ENDED_EARLY {
                early.pop_front();
            }
            early.push_back(key);
        }
    }
    end(data, name).await;
}

/// Remove a move's files and give its place back.
pub async fn end(data: &Path, name: &str) {
    for ending in ["tar", "size"] {
        if let Ok(file_path) = path(data, name, ending) {
            let _ = tokio::fs::remove_file(file_path).await;
        }
    }
    release(data, name);
}

pub async fn import_start(data: &Path, import: &str, size: u64) -> Result<(), String> {
    if size == 0 || size > MAX_IMPORT_BYTES {
        return Err("that file is empty or too big".to_string());
    }
    let size_path = path(data, import, "size")?;
    let tar_path = path(data, import, "tar")?;
    make_room(data, import, size, Kind::Image).await?;
    let made = async {
        let mut noted = create_private(&size_path).await?;
        noted.write_all(size.to_string().as_bytes()).await?;
        noted.flush().await?;
        create_private(&tar_path).await.map(drop)
    }
    .await;
    if let Err(error) = made {
        end(data, import).await;
        return Err(format!("can't take the upload: {error}"));
    }
    Ok(())
}

async fn expected(data: &Path, import: &str) -> Result<u64, String> {
    tokio::fs::read_to_string(path(data, import, "size")?)
        .await
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .ok_or_else(|| "that upload is over: start it again".to_string())
}

/// One page, in order: `offset` must be where the file ends now.
pub async fn import_page(
    data: &Path,
    import: &str,
    offset: u64,
    bytes: &[u8],
) -> Result<(), String> {
    let size = expected(data, import).await?;
    let file_path = path(data, import, "tar")?;
    touch(data, import, None);
    let mut file = tokio::fs::OpenOptions::new()
        .append(true)
        .open(&file_path)
        .await
        .map_err(|_| "that upload is over: start it again".to_string())?;
    let length = file
        .metadata()
        .await
        .map_err(|error| error.to_string())?
        .len();
    if length != offset || offset + bytes.len() as u64 > size {
        return Err("a page came out of order: start the upload again".to_string());
    }
    file.write_all(bytes)
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Load the whole upload into the engine, then remove it.
pub async fn import_end(
    docker: &Docker,
    data: &Path,
    import: &str,
    named: Option<&[Named]>,
) -> Result<String, String> {
    let size = expected(data, import).await?;
    let file_path = path(data, import, "tar")?;
    let _working = Working::on(data, import);
    let file = tokio::fs::File::open(&file_path)
        .await
        .map_err(|_| "that upload is over: start it again".to_string())?;
    let length = file
        .metadata()
        .await
        .map_err(|error| error.to_string())?
        .len();
    // `size` is what the browser's request said, a little more than the
    // file itself (the form around it): never less, never empty.
    if length == 0 || length > size {
        end(data, import).await;
        return Err("the upload didn't arrive whole: start it again".to_string());
    }
    let pages = futures_util::stream::unfold(file, |mut file| async move {
        let mut page = vec![0; PAGE_BYTES];
        match file.read(&mut page).await {
            Ok(0) => None,
            Ok(read) => {
                page.truncate(read);
                Some((
                    Ok::<_, std::io::Error>(hyper::body::Bytes::from(page)),
                    file,
                ))
            }
            Err(error) => Some((Err(error), file)),
        }
    });
    // An upload carries its own names: none may take a name a container
    // or a stack here uses.
    let held = match held_names(docker, named).await {
        Ok(held) => held,
        Err(why) => {
            end(data, import).await;
            return Err(why);
        }
    };
    let slow = docker.clone().with_timeout(Duration::from_secs(600));
    let mut loading = slow.import_image_stream(
        ImportImageOptions {
            quiet: true,
            platform: None,
        },
        pages,
        None,
    );
    let mut said = String::new();
    let mut failed = None;
    while let Some(step) = loading.next().await {
        match step {
            Ok(info) => {
                if let Some(stream) = info.stream {
                    said = stream.trim().chars().take(200).collect();
                }
                if let Some(error) = info.error_detail.and_then(|detail| detail.message) {
                    failed = Some(error);
                }
            }
            Err(error) => failed = Some(error.to_string()),
        }
    }
    end(data, import).await;
    // Whether or not it loaded whole.
    if let Some(why) = back_refusal(&put_back(docker, &held).await) {
        return Err(format!("the upload was loaded, but {why}"));
    }
    match failed {
        Some(why) => Err(format!("the engine couldn't load it: {why}")),
        None if said.is_empty() => Ok("loaded the image".to_string()),
        None => Ok(said),
    }
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
