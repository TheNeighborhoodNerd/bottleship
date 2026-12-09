//! Making a backup into a file, while Bottleship keeps running.
//!
//! 1. With website files held still (no upload or deletion meanwhile), the
//!    database is copied with SQLite's `VACUUM INTO`, which gives a clean,
//!    consistent copy of a database in use. The website files that copy
//!    uses are hard-linked into a work folder: instant, no extra space, and
//!    an upload or deletion after that can't change what the backup holds.
//! 2. Files are let go again, and the copy, the key file and the linked
//!    website files are written out, locked, in pieces.
//!
//! The work folder is `backup-work/` in the data folder (the same disk as
//! the website files, so the links work). Anything left there by a crash is
//! deleted when Bottleship starts.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use super::BackupError;
use super::archive::{ArchiveWriter, Item, Note};
use super::lock::{BackupKey, Locking};
use crate::auth::KEY_FILE;
use crate::db::Db;
use crate::sites::store::FileStore;

/// The work folder inside the data folder.
pub const WORK: &str = "backup-work";
const DATABASE_COPY: &str = "bottleship.db.copy";

/// A finished backup file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub path: PathBuf,
    pub size: u64,
    pub note: Note,
}

/// Makes a backup into `target`. It is written beside it under a
/// temporary name first and only renamed to `target` once complete, so a
/// half-written backup never looks like a real one.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What the locked backup adds per file it holds (name, size, fingerprint),
/// rounded up, and per MiB of contents (each locked piece's tag and length).
const PER_FILE_EXTRA: u64 = 128;
const PER_MIB_EXTRA: u64 = 64;

pub async fn make(
    db: &Db,
    key: &BackupKey,
    website_files: bool,
    target: &Path,
    now: i64,
) -> Result<Made, BackupError> {
    // One backup at a time (a download during the scheduled one, say):
    // each checks for room as if it were alone.
    let _one = ONE_AT_A_TIME.lock().await;
    let data_dir = db.data_dir().to_path_buf();
    let work = new_work_folder(&data_dir)?;
    let result = make_in(db, key, website_files, target, now, &work).await;
    // The work folder only ever holds links and a copy: always removed.
    let _ = std::fs::remove_dir_all(&work);
    result
}

async fn make_in(
    db: &Db,
    key: &BackupKey,
    website_files: bool,
    target: &Path,
    now: i64,
    work: &Path,
) -> Result<Made, BackupError> {
    let copy = work.join(DATABASE_COPY);
    let store = FileStore::new(db.data_dir());

    // Room for the copy of the database first (step 46).
    let database_bytes = database_size(db.data_dir());
    super::check_room(work, database_bytes)?;
    let (layout, linked) = {
        let _still = crate::sites::hold_files_still().await;
        let into = copy.to_string_lossy().into_owned();
        // On a connection of its own: copying a big database takes a while,
        // and sign-ins and pages go on meanwhile (issue #12).
        let (layout, used) = db
            .on_own_connection(move |connection| {
                connection.execute("VACUUM INTO ?1", [&into])?;
                let layout: i64 = connection.query_row(
                    "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                    [],
                    |row| row.get(0),
                )?;
                let used = if website_files {
                    connection
                        .prepare("SELECT hash FROM site_blobs WHERE data IS NULL ORDER BY hash")?
                        .query_map([], |row| row.get::<_, Vec<u8>>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                } else {
                    Vec::new()
                };
                Ok((layout, used))
            })
            .await?;
        let work = work.to_path_buf();
        let linked = tokio::task::spawn_blocking(move || link_site_files(&store, &used, &work))
            .await
            .map_err(|_| BackupError::Interrupted)??;
        (layout, linked)
    };

    // Then room for the backup file: the copy, the website files and the
    // key, plus what locking adds for each file and each MiB.
    let contents = std::iter::once(copy.as_path())
        .chain(linked.iter().map(|(_, path)| path.as_path()))
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|found| found.len())
        .fold(super::restore::KEY_LEN, u64::saturating_add);
    let files = u64::try_from(linked.len())
        .unwrap_or(u64::MAX)
        .saturating_add(2);
    let going_in = contents
        .saturating_add(files.saturating_mul(PER_FILE_EXTRA))
        .saturating_add((contents / (1024 * 1024) + 1).saturating_mul(PER_MIB_EXTRA));
    super::check_room(target, going_in)?;
    let note = Note {
        bottleship_version: env!("CARGO_PKG_VERSION").to_string(),
        layout,
        made_at: now,
        website_files,
    };
    let key = key.clone();
    let data_dir = db.data_dir().to_path_buf();
    let path = target.to_path_buf();
    let written_note = note.clone();
    let written_to = path.clone();
    let size = tokio::task::spawn_blocking(move || {
        write_backup(
            &key,
            &written_note,
            &copy,
            &data_dir.join(KEY_FILE),
            &linked,
            &written_to,
        )
    })
    .await
    .map_err(|_| BackupError::Interrupted)??;
    Ok(Made { path, size, note })
}

/// The database's size on disk, with its write-ahead log.
fn database_size(data_dir: &Path) -> u64 {
    let file = data_dir.join(crate::config::DATABASE_FILE);
    let wal = data_dir.join(format!("{}-wal", crate::config::DATABASE_FILE));
    [file, wal]
        .iter()
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|found| found.len())
        .fold(0u64, u64::saturating_add)
}

/// A new, empty work folder of its own (two backups at once don't mix).
pub fn new_work_folder(data_dir: &Path) -> Result<PathBuf, BackupError> {
    let name = crate::auth::new_token().map_err(|_| BackupError::Random)?;
    let folder = data_dir.join(WORK).join(name);
    // Only Bottleship's user may look inside: it holds an unlocked copy of the
    // database while a backup is made.
    super::restore::private_folder(&folder)?;
    Ok(folder)
}

/// Deletes what a crash left in the work folder. Called when Bottleship starts.
pub fn clear_work(data_dir: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(data_dir.join(WORK)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Links (or, on another disk, copies) each website file into the work
/// folder. Called with files held still.
fn link_site_files(
    store: &FileStore,
    used: &[Vec<u8>],
    work: &Path,
) -> Result<Vec<([u8; 32], PathBuf)>, BackupError> {
    let mut linked = Vec::with_capacity(used.len());
    for (number, hash) in used.iter().enumerate() {
        let Ok(hash) = <[u8; 32]>::try_from(hash.as_slice()) else {
            continue;
        };
        let from = store.path_of(&hash);
        let to = work.join(format!("site-{number}"));
        if std::fs::hard_link(&from, &to).is_err() {
            // On another disk (or one without links) it is a real copy: room
            // for it first.
            if let Ok(found) = std::fs::metadata(&from) {
                super::check_room(work, found.len())?;
            }
            std::fs::copy(&from, &to).map_err(|error| {
                BackupError::Io(io::Error::new(
                    error.kind(),
                    format!("a subdomain's file is missing or unreadable ({error})"),
                ))
            })?;
        }
        linked.push((hash, to));
    }
    Ok(linked)
}

/// Writes the locked backup. Returns its size.
fn write_backup(
    key: &BackupKey,
    note: &Note,
    database: &Path,
    key_file: &Path,
    site_files: &[([u8; 32], PathBuf)],
    target: &Path,
) -> Result<u64, BackupError> {
    let part = part_path(target);
    let result = (|| {
        // Locked, but only Bottleship's user needs to read it.
        let file = {
            use std::os::unix::fs::OpenOptionsExt;
            File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&part)?
        };
        let locking = Locking::start(BufWriter::new(file), key)?;
        let mut archive = ArchiveWriter::start(locking, note)?;
        add_file(&mut archive, &Item::Database, database)?;
        add_file(&mut archive, &Item::KeyFile, key_file)?;
        for (hash, path) in site_files {
            add_file(&mut archive, &Item::SiteFile(*hash), path)?;
        }
        let file = archive
            .finish()?
            .finish()?
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?;
        file.sync_all()?;
        let size = file.metadata()?.len();
        std::fs::rename(&part, target)?;
        Ok::<_, BackupError>(size)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn add_file<W: Write>(archive: &mut ArchiveWriter<W>, item: &Item, path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    archive.add(item, size, &mut file)
}

/// The name a backup is written under until it is complete.
pub fn part_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    target.with_file_name(name)
}
