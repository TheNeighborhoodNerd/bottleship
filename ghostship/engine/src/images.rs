//! Images (C5 Task 9): tag, save a container as an image, search, and
//! move a `.tar` in pages through a file in the data folder
//! (`images-moving/`, owner-only; at most [`MAX_MOVES`] at once, kept in
//! one list so two at the same moment can't both slip in; each removed
//! when done or after [`MOVE_SECONDS`]; never more than
//! [`MAX_IMPORT_BYTES`], and only with that much room left on the disk).
//! Pull is the update's own pull.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use bollard::Docker;
use bollard::models::ContainerConfig;
use bollard::query_parameters::{
    CommitContainerOptions, ImportImageOptions, SearchImagesOptions, TagImageOptions,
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

/// The moves under way (by data folder and name) and when each began.
/// Checked and changed under one lock: a move holds its place from start
/// to [`end`].
type Moves = HashMap<(PathBuf, String), Instant>;
static MOVES: LazyLock<Mutex<Moves>> = LazyLock::new(|| Mutex::new(HashMap::new()));

use crate::containers::{Target, is_protected};

pub fn refusal(allowed: &[String]) -> Option<String> {
    (!allowed.iter().any(|word| word == WORD))
        .then(|| format!("this machine doesn't allow \"{WORD}\""))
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

pub async fn tag(docker: &Docker, source: &str, target: &str) -> Result<String, String> {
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
    Ok(format!("{source} is also {target}"))
}

pub async fn commit(
    docker: &Docker,
    target: &Target,
    own_id: &str,
    image: &str,
    comment: &str,
) -> Result<String, String> {
    if is_protected(target, own_id) {
        return Err(format!("{} is protected", target.name));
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

/// Takes one of the [`MAX_MOVES`] places for `name`, or says why not.
/// Places older than [`MOVE_SECONDS`] are given back first; their names
/// come back so their files can go.
fn reserve(data: &Path, name: &str) -> Result<Vec<String>, String> {
    let mut moves = MOVES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let limit = Duration::from_secs(MOVE_SECONDS);
    let stale: Vec<String> = moves
        .iter()
        .filter(|((folder, _), began)| folder == data && began.elapsed() >= limit)
        .map(|((_, name), _)| name.clone())
        .collect();
    for old in &stale {
        moves.remove(&(data.to_path_buf(), old.clone()));
    }
    if moves.keys().filter(|(folder, _)| folder == data).count() >= MAX_MOVES {
        return Err(format!(
            "{MAX_MOVES} images are moving already: try again when one is done"
        ));
    }
    moves.insert((data.to_path_buf(), name.to_string()), Instant::now());
    Ok(stale)
}

fn release(data: &Path, name: &str) {
    MOVES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&(data.to_path_buf(), name.to_string()));
}

/// Bytes free for Ghostship in `dir`.
fn free_bytes(dir: &Path) -> Option<u64> {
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
async fn make_room(data: &Path, name: &str, bytes: u64) -> Result<(), String> {
    let dir = folder(data);
    tokio::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .await
        .map_err(|error| format!("can't make the folder for moving images: {error}"))?;
    let stale = reserve(data, name)?;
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
        if old {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
    if !free_bytes(&dir).is_some_and(|free| room_for(free, bytes)) {
        release(data, name);
        return Err("there isn't enough room on the machine's disk for that".to_string());
    }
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
    save(data, export, known, MAX_EXPORT_BYTES, image, saving).await
}

/// Saves what the engine sends to a move's file; its size. `known`: about
/// how big it will be. `what` names it in a refusal.
pub(crate) async fn save(
    data: &Path,
    export: &str,
    known: u64,
    most: u64,
    what: &str,
    saving: impl futures_util::Stream<Item = Result<hyper::body::Bytes, bollard::errors::Error>>,
) -> Result<u64, String> {
    let file_path = path(data, export, "tar")?;
    make_room(data, export, known).await?;
    let mut file = match create_private(&file_path).await {
        Ok(file) => file,
        Err(error) => {
            release(data, export);
            return Err(format!("can't save {what}: {error}"));
        }
    };
    let mut saving = std::pin::pin!(saving);
    let mut size: u64 = 0;
    while let Some(chunk) = saving.next().await {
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
    make_room(data, import, size).await?;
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
pub async fn import_end(docker: &Docker, data: &Path, import: &str) -> Result<String, String> {
    let size = expected(data, import).await?;
    let file_path = path(data, import, "tar")?;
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
    match failed {
        Some(why) => Err(format!("the engine couldn't load it: {why}")),
        None if said.is_empty() => Ok("loaded the image".to_string()),
        None => Ok(said),
    }
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
