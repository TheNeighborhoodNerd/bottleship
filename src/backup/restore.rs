//! Checking and restoring a backup.
//!
//! A restore never leaves a half-restored data folder:
//!
//! 1. **Stage.** The backup is unlocked, checked and unpacked into
//!    `restore-incoming/` in the data folder, all in one pass. Every file's
//!    fingerprint is checked, the database is checked by SQLite, and a
//!    backup from a newer Bottleship is refused. Only when all of that passed is
//!    a `ready` note written. Anything wrong: the folder is deleted and the
//!    data folder is untouched.
//! 2. **Apply**, with Bottleship stopped (2026-11-14: no restore over a
//!    running Bottleship): the files in use are moved aside into
//!    `before-restore-…/`, and the staged ones moved into place. Each move
//!    is a rename on the same disk. If Bottleship stops halfway, the `ready` note
//!    is still there and the next start finishes the job.
//!
//! `bottleship restore <file>` does both at once (and refuses while Bottleship is
//! running). The first-run screen's "Restore from a backup" stages, then
//! restarts Bottleship inside the same process, which applies it before opening
//! the database.

use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use super::BackupError;
use super::archive::{ArchiveReader, Item, Note};
use super::lock::Opening;
use crate::auth::KEY_FILE;
use crate::config::DATABASE_FILE;
use crate::sites::store::FOLDER as SITE_FILES;

/// Where a backup is unpacked before it is put in place.
pub const STAGED: &str = "restore-incoming";
const READY: &str = "ready";
/// Written once [`apply_staged`] starts moving files in. If Bottleship stops
/// halfway, the next start finishes the job without asking again whether
/// Bottleship has accounts (the half-restored database already has some).
const APPLYING: &str = "applying";
/// Left in the data folder by [`apply_staged`], so the restore is written to
/// the activity log once the database is open ([`log_restore`]).
const RESTORED_NOTE: &str = "restored";
/// SQLite's two side files, which belong to the database in use and must go
/// with it (an old journal replayed into the restored database would
/// damage it).
#[cfg(test)]
pub(super) fn apply_staged_for_test(
    data_dir: &Path,
    moves: usize,
) -> Result<Option<(bool, Option<PathBuf>)>, BackupError> {
    apply_staged_stopping_after(data_dir, moves)
}

const SIDE_FILES: [&str; 2] = ["bottleship.db-wal", "bottleship.db-shm"];
/// Size of Bottleship's key file.
pub(super) const KEY_LEN: u64 = 32;

/// What was restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    pub note: Note,
    /// Where the data that was replaced went, if it was kept.
    pub kept_old: Option<PathBuf>,
}

/// Unlocks, checks and unpacks a backup into `restore-incoming/`. Nothing
/// in use is touched. `keep_old`: whether [`apply_staged`] keeps what it
/// replaces (the command does; a fresh install has nothing worth keeping).
pub fn stage(
    data_dir: &Path,
    input: impl Read,
    passphrase: &str,
    keep_old: bool,
    now: i64,
    hashing: &crate::auth::HashingGate,
) -> Result<Note, BackupError> {
    let staged = data_dir.join(STAGED);
    remove_if_there(&staged)?;
    private_folder(&staged)?;
    let result = unpack_and_check(&staged, input, passphrase, hashing);
    match result {
        Ok(note) => {
            let old = keep_old.then(|| format!("before-restore-{}", stamp(now)));
            let ready = format!(
                "{}\n{}\n",
                u8::from(note.website_files),
                old.as_deref().unwrap_or("")
            );
            write_synced(&staged.join(READY), ready.as_bytes())?;
            Ok(note)
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staged);
            Err(error)
        }
    }
}

fn unpack_and_check(
    staged: &Path,
    input: impl Read,
    passphrase: &str,
    hashing: &crate::auth::HashingGate,
) -> Result<Note, BackupError> {
    let opening = Opening::start(input)?;
    // The stretching counts as one password hash.
    let place = hashing.hold_on_helper_thread();
    let unlocked = opening.unlock(passphrase);
    drop(place);
    let unlocked = unlocked?;
    let (mut archive, note) = ArchiveReader::start(unlocked)?;
    let known = crate::db::known_layout();
    if note.layout > known {
        return Err(BackupError::Newer {
            found: note.layout,
            known,
        });
    }
    let (mut database, mut key) = (false, false);
    while let Some(entry) = archive.next_entry()? {
        // A website file's name is its fingerprint, so one given twice
        // would be refused when it is written (the same name).
        let mut website = false;
        let seen = match entry.item {
            Item::Database => &mut database,
            Item::KeyFile => &mut key,
            Item::SiteFile(_) => &mut website,
        };
        if *seen {
            return Err(BackupError::Incomplete("a file is in it twice"));
        }
        *seen = true;
        if entry.item == Item::KeyFile && entry.size != KEY_LEN {
            return Err(BackupError::Incomplete("its key file is the wrong size"));
        }
        // Room for this file before writing it (step 46): a backup too big
        // for the disk stops here, not with the disk full.
        super::check_room(staged, entry.size).map_err(|error| match error {
            BackupError::NoSpace { free, .. } => BackupError::NoSpaceToUnpack { free },
            other => other,
        })?;
        let path = staged.join(entry.item.name());
        if let Some(parent) = path.parent() {
            private_folder(parent)?;
        }
        let mut out = BufWriter::new(private_file(&path)?);
        archive.copy_to(&entry, &mut out)?;
        out.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()?;
    }
    if !database || !key {
        return Err(BackupError::Incomplete(
            "its database or key file is missing",
        ));
    }
    check_database(&staged.join(DATABASE_FILE), note.layout)?;
    Ok(note)
}

/// SQLite's own check of the whole file, and that its layout is what the
/// note says.
fn check_database(path: &Path, layout: i64) -> Result<(), BackupError> {
    let damaged = |_| BackupError::Incomplete("its database is damaged");
    let connection =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(damaged)?;
    let verdict: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(damaged)?;
    let found: i64 = connection
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(damaged)?;
    if verdict != "ok" || found != layout {
        return Err(BackupError::Incomplete("its database is damaged"));
    }
    Ok(())
}

/// Throws away a staged backup (one that must not be put in place).
pub fn discard_staged(data_dir: &Path) -> io::Result<()> {
    remove_if_there(&data_dir.join(STAGED))
}

/// Whether a checked backup is waiting to be put in place.
pub fn is_staged(data_dir: &Path) -> bool {
    data_dir.join(STAGED).join(READY).is_file()
}

/// Puts a staged backup in place. Run with Bottleship stopped, before the
/// database opens. Does nothing (returns `None`) if no checked backup is
/// waiting; a half-unpacked one (no `ready` note) is deleted.
pub fn apply_staged(data_dir: &Path) -> Result<Option<(bool, Option<PathBuf>)>, BackupError> {
    apply_staged_stopping_after(data_dir, usize::MAX)
}

/// [`apply_staged`], stopping as if Bottleship died after moving `moves` files
/// into place (for tests of finishing a restore at the next start).
fn apply_staged_stopping_after(
    data_dir: &Path,
    moves: usize,
) -> Result<Option<(bool, Option<PathBuf>)>, BackupError> {
    let staged = data_dir.join(STAGED);
    let ready = match std::fs::read_to_string(staged.join(READY)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            remove_if_there(&staged)?;
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let mut lines = ready.lines();
    let website_files = lines.next() == Some("1");
    let old = lines
        .next()
        .filter(|name| !name.is_empty())
        .map(|name| data_dir.join(name));
    let resuming = staged.join(APPLYING).exists();
    match &old {
        // It will hold the old key file.
        Some(old) => private_folder(old)?,
        // A restore from the first-run screen replaces a fresh Bottleship only.
        // The screen makes sure of that; this is a second guard. Not when
        // finishing a restore that was already moving files in: the
        // database in place is then the restored one, and throwing the rest
        // away would leave it with the wrong key file.
        None if !resuming && has_accounts(&data_dir.join(DATABASE_FILE))? => {
            eprintln!(
                "Bottleship threw away a backup restored from the first-run screen: Bottleship already has accounts."
            );
            remove_if_there(&staged)?;
            return Ok(None);
        }
        None => {}
    }

    write_synced(&staged.join(APPLYING), b"")?;

    // The side files first: an old journal must never meet the new database.
    for name in SIDE_FILES {
        set_aside(data_dir, name, old.as_deref())?;
    }
    let mut names = vec![DATABASE_FILE, KEY_FILE];
    if website_files {
        names.push(SITE_FILES);
    }
    let mut moved = 0;
    for name in names {
        let new = staged.join(name);
        if new.exists() {
            if moved == moves {
                return Err(BackupError::Interrupted);
            }
            set_aside(data_dir, name, old.as_deref())?;
            std::fs::rename(&new, data_dir.join(name))?;
            moved += 1;
        }
    }
    std::fs::remove_file(staged.join(READY))?;
    remove_if_there(&staged)?;
    write_synced(&data_dir.join(RESTORED_NOTE), b"")?;
    Ok(Some((website_files, old)))
}

/// Whether the database in use has any account (a missing one has none).
fn has_accounts(database: &Path) -> Result<bool, BackupError> {
    if !database.exists() {
        return Ok(false);
    }
    let unreadable = |error: rusqlite::Error| BackupError::Db(crate::db::DbError::Query(error));
    let connection = rusqlite::Connection::open(database).map_err(unreadable)?;
    let has_table: bool = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'accounts')",
            [],
            |row| row.get(0),
        )
        .map_err(unreadable)?;
    if !has_table {
        return Ok(false);
    }
    connection
        .query_row("SELECT EXISTS (SELECT 1 FROM accounts)", [], |row| {
            row.get(0)
        })
        .map_err(unreadable)
}

/// Moves what is in use out of the way: into `old` if it is kept, or away.
fn set_aside(data_dir: &Path, name: &str, old: Option<&Path>) -> io::Result<()> {
    let current = data_dir.join(name);
    if !current.exists() {
        return Ok(());
    }
    match old {
        Some(old) if !old.join(name).exists() => std::fs::rename(&current, old.join(name)),
        _ => remove_if_there(&current),
    }
}

/// Writes "a backup was restored" to the activity log if one was put in
/// place since the last start, once. Run after the database opens.
pub async fn log_restore(
    data_dir: &Path,
    auth: &crate::auth::Auth,
    now: i64,
) -> Result<(), BackupError> {
    let note = data_dir.join(RESTORED_NOTE);
    if !note.exists() {
        return Ok(());
    }
    auth.log_backup_restored(now)
        .await
        .map_err(|_| BackupError::Interrupted)?;
    remove_if_there(&note)?;
    Ok(())
}

/// Stages and applies at once: `bottleship restore <file>`, with Bottleship stopped.
pub fn restore_now(
    data_dir: &Path,
    input: impl Read,
    passphrase: &str,
    now: i64,
) -> Result<Restored, BackupError> {
    let _only_one = InUse::take(data_dir)?;
    let note = stage(
        data_dir,
        input,
        passphrase,
        true,
        now,
        &crate::auth::HashingGate::unlimited(),
    )?;
    let (_, kept_old) = apply_staged(data_dir)?.ok_or(BackupError::Interrupted)?;
    Ok(Restored { note, kept_old })
}

/// A folder only Bottleship's own user can open (it holds an unlocked database
/// and the key file).
pub fn private_folder(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

/// A new file only Bottleship's own user can read, like the key file Bottleship makes
/// on first start: a restored key file must not become readable by others.
fn private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    let removed = if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// `2026-11-14-0605`, in UTC, for folder and file names.
pub fn stamp(now: i64) -> String {
    jiff::Timestamp::from_second(now)
        .map(|moment| moment.strftime("%Y-%m-%d-%H%M%S").to_string())
        .unwrap_or_else(|_| now.to_string())
}

/// A hold on the data folder: Bottleship takes it while it runs, and a restore
/// from the command line takes it too, so a restore can't run beside a
/// running Bottleship. Let go when dropped (or when the process ends, however it
/// ends: the system lets go of the lock file).
#[derive(Debug)]
pub struct InUse {
    _file: File,
}

/// The lock file's name in the data folder.
pub const IN_USE: &str = "bottleship.lock";

impl InUse {
    pub fn take(data_dir: &Path) -> Result<Self, BackupError> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data_dir.join(IN_USE))?;
        #[cfg(unix)]
        {
            use rustix::fs::{FlockOperation, flock};
            flock(&file, FlockOperation::NonBlockingLockExclusive)
                .map_err(|_| BackupError::InUse)?;
        }
        Ok(Self { _file: file })
    }
}
