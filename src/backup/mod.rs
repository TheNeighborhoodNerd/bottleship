//! Backups (roadmap step 14, f12 and f13).
//!
//! A backup holds everything in the data folder Bottleship needs: the database,
//! the key file (without it two-factor secrets and widget keys are lost)
//! and, unless left out, the website files. It is always locked with the
//! admin's passphrase. Decided (2026-11-14):
//!
//! - always locked; a lost passphrase means the backups can't be opened;
//! - no restore over a running Bottleship (the first-run screen, or
//!   `bottleship restore <file>` with Bottleship stopped);
//! - website files in scheduled backups by default, with a switch;
//! - daily, keep the last [`KEEP_DAILY`], plus one copy kept for
//!   [`LONG_DAYS`] days.
//!
//! The parts: [`lock`] (the passphrase lock), [`archive`] (what is inside),
//! [`make`] (making one while Bottleship runs) and [`restore`].

pub mod archive;
pub mod lock;
pub mod make;
pub mod other_disk;
pub mod restore;
#[cfg(test)]
mod round_trip;
pub mod words;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::auth::BackupSealer;
use crate::db::{Db, DbError};
use lock::BackupKey;

/// How many scheduled backups are kept, newest first (3 was chosen over 7 to
/// save space, since website files are included).
pub const KEEP_DAILY: usize = 3;
/// How long the long copy is kept before a newer one replaces it.
pub const LONG_DAYS: i64 = 14;
/// The folder for scheduled backups, inside the data folder, unless
/// `BOTTLESHIP_BACKUP_DIR` names another (for another disk).
pub const DEFAULT_FOLDER: &str = "backups";
/// Every backup file's name ends with this.
pub const EXTENSION: &str = ".bottleship-backup";
const DAILY_PREFIX: &str = "bottleship-backup-";
const LONG_PREFIX: &str = "bottleship-backup-long-";
const DAY: i64 = 24 * 60 * 60;

/// Why a backup couldn't be made or restored. The words are shown to the
/// admin (on a page or at the command line), so they say what to do.
#[derive(Debug)]
pub enum BackupError {
    Lock(lock::LockError),
    Archive(archive::ArchiveError),
    /// Made by a newer Bottleship than this one.
    Newer {
        found: i64,
        known: i64,
    },
    /// Unlocked, but something Bottleship needs is missing or wrong.
    Incomplete(&'static str),
    /// Bottleship is running on this data folder (a restore needs it stopped).
    InUse,
    /// No passphrase has been set yet.
    NoPassphrase,
    Db(DbError),
    Io(io::Error),
    Random,
    Interrupted,
    /// Not enough free disk space (step 46), in bytes. Checked before
    /// writing, so nothing half-written fills the disk.
    NoSpace {
        needed: u64,
        free: u64,
    },
    /// Not enough free disk space for the next file of a backup being
    /// restored (how much the rest needs isn't known while unpacking).
    NoSpaceToUnpack {
        free: u64,
    },
}

/// Room always left free for Bottleship itself to keep running (its
/// database, sign-ins, logs) when a backup or restore checks for space.
/// The same as website uploads keep.
pub const SPARE_BYTES: u64 = crate::sites::SPACE_TO_SPARE;

/// Bytes free on the disk holding `path` (or the nearest folder above it
/// that exists), or `None` where that can't be told: not Unix, the disk
/// won't say, or says nothing useful (no size at all, as some network and
/// FUSE disks do). The check is only a guard, so "can't tell" never
/// refuses.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let mut place = path;
    while !place.exists() {
        place = place.parent()?;
    }
    #[cfg(unix)]
    {
        let disk = rustix::fs::statvfs(place).ok()?;
        (disk.f_blocks > 0).then(|| disk.f_bavail.saturating_mul(disk.f_frsize))
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Refuses when the disk holding `path` has less than `needed` bytes free
/// plus the spare room.
pub fn check_room(path: &Path, needed: u64) -> Result<(), BackupError> {
    if let Some(free) = free_bytes(path) {
        let needed = needed.saturating_add(SPARE_BYTES);
        if free < needed {
            return Err(BackupError::NoSpace { needed, free });
        }
    }
    Ok(())
}

fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1024 * 1024)
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lock(error) => write!(f, "{error}"),
            Self::Archive(error) => write!(f, "{error}"),
            Self::Newer { found, known } => write!(
                f,
                "this backup was made by a newer version of Bottleship (layout {found}; this version knows up to {known}). Update Bottleship first, then restore"
            ),
            Self::Incomplete(what) => write!(f, "this backup can't be used: {what}"),
            Self::InUse => write!(
                f,
                "Bottleship is running on this data folder. Stop it first (for example: docker stop <container>), then restore"
            ),
            Self::NoPassphrase => write!(f, "no backup passphrase has been set yet"),
            Self::Db(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "{error}"),
            Self::Random => write!(f, "the system's random number source is not working"),
            Self::Interrupted => write!(f, "the backup task stopped unexpectedly"),
            Self::NoSpace { needed, free } => write!(
                f,
                "there isn't enough free disk space: this needs about {} MB, and {} MB is free. Nothing was changed. Free some space (old backups, for example) and try again",
                megabytes(*needed),
                megabytes(*free)
            ),
            Self::NoSpaceToUnpack { free } => write!(
                f,
                "there isn't enough free disk space to unpack this backup ({} MB free). Nothing was changed. A restore needs about as much free space as the backup file's size, plus {} MB; free some space and try again",
                megabytes(*free),
                megabytes(SPARE_BYTES)
            ),
        }
    }
}

impl std::error::Error for BackupError {}

impl From<io::Error> for BackupError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<DbError> for BackupError {
    fn from(error: DbError) -> Self {
        Self::Db(error)
    }
}

impl From<lock::LockError> for BackupError {
    fn from(error: lock::LockError) -> Self {
        Self::Lock(error)
    }
}

impl From<archive::ArchiveError> for BackupError {
    fn from(error: archive::ArchiveError) -> Self {
        match error {
            // Reading through the lock: a damaged piece shows up as an
            // error in reading. Say it the lock's way.
            archive::ArchiveError::Io(io) if io.kind() == io::ErrorKind::InvalidData => {
                match io
                    .into_inner()
                    .and_then(|inner| inner.downcast::<lock::LockError>().ok())
                {
                    Some(lock) => Self::Lock(*lock),
                    None => Self::Lock(lock::LockError::WrongPassphraseOrDamaged),
                }
            }
            other => Self::Archive(other),
        }
    }
}

/// The backup settings, as the Backups page shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub has_passphrase: bool,
    pub daily: bool,
    /// Minutes after midnight, in the site's time zone.
    pub at_minute: i64,
    pub website_files: bool,
    pub last_tried_at: Option<i64>,
    /// `None` if the last scheduled backup worked.
    pub last_problem: Option<String>,
    pub long_kept_at: Option<i64>,
}

/// A backup file in the backups folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub name: String,
    pub size: u64,
    /// When it was made, from its name (seconds since 1970, UTC).
    pub made_at: i64,
    /// The copy kept for two weeks.
    pub long: bool,
}

/// Backups for one Bottleship. Cheap to clone.
#[derive(Clone)]
pub struct Backups {
    db: Db,
    sealer: BackupSealer,
    folder: Arc<PathBuf>,
    /// Told when a restore is staged and Bottleship should start again.
    restart: Arc<tokio::sync::Notify>,
    /// Passphrase stretching shares the password-hashing limit.
    hashing: crate::auth::HashingGate,
}

impl fmt::Debug for Backups {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Backups")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

impl Backups {
    /// `folder`: where scheduled backups go (`BOTTLESHIP_BACKUP_DIR`), or `None`
    /// for `backups/` in the data folder.
    pub fn new(db: Db, sealer: BackupSealer, folder: Option<PathBuf>) -> Self {
        let folder = folder.unwrap_or_else(|| db.data_dir().join(DEFAULT_FOLDER));
        Self {
            db,
            sealer,
            folder: Arc::new(folder),
            restart: Arc::new(tokio::sync::Notify::new()),
            hashing: crate::auth::HashingGate::unlimited(),
        }
    }

    /// Makes passphrase stretching share the password-hashing limit
    /// (`Auth::hashing_gate`).
    #[must_use]
    pub fn sharing_hashing_limit(mut self, hashing: crate::auth::HashingGate) -> Self {
        self.hashing = hashing;
        self
    }

    /// The limit, for the first-run restore.
    pub fn hashing_gate(&self) -> crate::auth::HashingGate {
        self.hashing.clone()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whether the backups folder is on the same disk as the data folder (a
    /// backup there doesn't survive that disk dying).
    pub fn same_disk(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        let device = |path: &Path| {
            // The folder may not exist yet: then it would be made inside its
            // nearest existing parent.
            path.ancestors()
                .find_map(|place| std::fs::metadata(place).ok())
                .map(|meta| meta.dev())
        };
        device(&self.folder) == device(self.db.data_dir())
    }

    pub async fn settings(&self) -> Result<Settings, BackupError> {
        Ok(self
            .db
            .read(|connection| {
                connection.query_row(
                    "SELECT sealed_key IS NOT NULL, daily, at_minute, website_files,
                            last_tried_at, last_problem, long_kept_at
                     FROM backup_settings WHERE id = 1",
                    [],
                    |row| {
                        Ok(Settings {
                            has_passphrase: row.get(0)?,
                            daily: row.get(1)?,
                            at_minute: row.get(2)?,
                            website_files: row.get(3)?,
                            last_tried_at: row.get(4)?,
                            last_problem: row.get(5)?,
                            long_kept_at: row.get(6)?,
                        })
                    },
                )
            })
            .await?)
    }

    /// The kept passphrase key, if one is set (and opens with this key file).
    pub async fn key(&self) -> Result<Option<BackupKey>, BackupError> {
        let sealed: Option<Vec<u8>> = self
            .db
            .read(|connection| {
                connection.query_row(
                    "SELECT sealed_key FROM backup_settings WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
            })
            .await?;
        Ok(sealed
            .and_then(|sealed| self.sealer.open(&sealed))
            .and_then(|bytes| BackupKey::from_bytes(&bytes)))
    }

    /// Sets (or changes) the passphrase. Slow (the stretching). Backups
    /// made before keep their old passphrase.
    pub async fn set_passphrase(&self, passphrase: String) -> Result<(), BackupError> {
        let place = self
            .hashing
            .hold()
            .await
            .map_err(|_| BackupError::Interrupted)?;
        let key = tokio::task::spawn_blocking(move || {
            let key = BackupKey::from_new_passphrase(&passphrase);
            drop(place);
            key
        })
        .await
        .map_err(|_| BackupError::Interrupted)??;
        let sealed = self
            .sealer
            .seal(&key.to_bytes())
            .map_err(|_| BackupError::Random)?;
        self.db
            .call(move |connection| {
                connection.execute(
                    "UPDATE backup_settings SET sealed_key = ?1 WHERE id = 1",
                    [sealed],
                )
            })
            .await?;
        Ok(())
    }

    /// Saves the schedule.
    pub async fn set_schedule(
        &self,
        daily: bool,
        at_minute: i64,
        website_files: bool,
    ) -> Result<(), BackupError> {
        let at_minute = at_minute.clamp(0, 24 * 60 - 1);
        self.db
            .call(move |connection| {
                connection.execute(
                    "UPDATE backup_settings SET daily = ?1, at_minute = ?2, website_files = ?3
                     WHERE id = 1",
                    rusqlite::params![daily, at_minute, website_files],
                )
            })
            .await?;
        Ok(())
    }

    /// Makes a backup for downloading, in the work folder. The caller sends
    /// it and then deletes it (see [`Download`]).
    pub async fn make_for_download(
        &self,
        website_files: bool,
        now: i64,
    ) -> Result<Download, BackupError> {
        let key = self.key().await?.ok_or(BackupError::NoPassphrase)?;
        let work = make::new_work_folder(self.db.data_dir())?;
        let name = format!("{DAILY_PREFIX}{}{EXTENSION}", restore::stamp(now));
        let made = make::make(&self.db, &key, website_files, &work.join(&name), now).await;
        match made {
            Ok(made) => Ok(Download {
                name,
                path: made.path,
                size: made.size,
                folder: work,
            }),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&work);
                Err(error)
            }
        }
    }

    /// The backups in the backups folder, newest first.
    pub fn kept(&self) -> io::Result<Vec<Kept>> {
        list(&self.folder)
    }

    /// Runs the scheduled backup if one is due. Called once a minute.
    pub async fn run_if_due(&self, now: i64) -> Result<bool, BackupError> {
        let settings = self.settings().await?;
        let zone = self.time_zone().await?;
        if !settings.daily || !is_due(settings.at_minute, settings.last_tried_at, now, &zone) {
            return Ok(false);
        }
        let problem = match self.scheduled(&settings, now).await {
            Ok(()) => None,
            Err(error) => Some(error.to_string()),
        };
        let long_kept_at = match &problem {
            None if settings
                .long_kept_at
                .is_none_or(|at| now - at >= LONG_DAYS * DAY) =>
            {
                Some(now)
            }
            _ => settings.long_kept_at,
        };
        if let Some(problem) = &problem {
            eprintln!("Bottleship's scheduled backup failed: {problem}");
        }
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                transaction.execute(
                    "UPDATE backup_settings
                     SET last_tried_at = ?1, last_problem = ?2, long_kept_at = ?3 WHERE id = 1",
                    rusqlite::params![now, problem, long_kept_at],
                )?;
                let kind = if problem.is_some() {
                    crate::events::EventKind::BackupFailed
                } else {
                    crate::events::EventKind::BackupFinished
                };
                let ok = kind == crate::events::EventKind::BackupFinished;
                crate::alerts::weekly::note_backup(&transaction, ok, now)?;
                crate::events::record(&transaction, kind, "scheduled", now)?;
                transaction.commit()
            })
            .await?;
        Ok(true)
    }

    async fn scheduled(&self, settings: &Settings, now: i64) -> Result<(), BackupError> {
        let key = self.key().await?.ok_or(BackupError::NoPassphrase)?;
        std::fs::create_dir_all(self.folder.as_path())?;
        let name = format!("{DAILY_PREFIX}{}{EXTENSION}", restore::stamp(now));
        let target = self.folder.join(&name);
        make::make(&self.db, &key, settings.website_files, &target, now).await?;

        // The long copy: every two weeks, this backup is set aside too. A
        // link to the same file, so it takes no extra space until the daily
        // one is deleted.
        let folder = self.folder.as_path();
        if settings
            .long_kept_at
            .is_none_or(|at| now - at >= LONG_DAYS * DAY)
        {
            let long = folder.join(format!("{LONG_PREFIX}{}{EXTENSION}", restore::stamp(now)));
            if std::fs::hard_link(&target, &long).is_err() {
                // A disk without links: a whole copy, so room for it first.
                check_room(folder, std::fs::metadata(&target)?.len())?;
                std::fs::copy(&target, &long)?;
            }
        }
        for old in to_delete(&list(folder)?) {
            std::fs::remove_file(folder.join(old))?;
        }
        Ok(())
    }

    async fn time_zone(&self) -> Result<jiff::tz::TimeZone, BackupError> {
        let name: String = self
            .db
            .read(|connection| {
                connection
                    .query_row(
                        "SELECT value FROM settings WHERE key = 'time_zone'",
                        [],
                        |row| row.get(0),
                    )
                    .or_else(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => Ok(String::new()),
                        other => Err(other),
                    })
            })
            .await?;
        Ok(crate::auth::time_zone(&name).unwrap_or(jiff::tz::TimeZone::UTC))
    }

    /// Asks Bottleship to start again (after a restore was staged).
    pub fn ask_for_restart(&self) {
        self.restart.notify_one();
    }

    /// Resolves when a restart was asked for.
    pub async fn restart_asked(&self) {
        self.restart.notified().await;
    }
}

/// A backup made for downloading. Its folder is deleted when this is
/// dropped; an open file keeps its contents readable until sent.
#[derive(Debug)]
pub struct Download {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    folder: PathBuf,
}

impl Download {
    /// The `Content-Disposition` header that makes a browser save it.
    pub fn content_disposition(&self) -> String {
        format!("attachment; filename=\"{}\"", self.name)
    }
}

/// Notes a backup or restore failure in Bottleship's log (what the person sees
/// says less).
pub fn log_failure(error: &BackupError) {
    eprintln!("Bottleship backups: {error}");
}

/// For a backup change that was made but couldn't be written to the
/// activity log: said on the server, since the change itself worked.
pub fn log_not_logged(error: &crate::auth::AuthError) {
    eprintln!("Bottleship could not write a backup change to the activity log: {error}");
}

impl Drop for Download {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Keeps checking whether the scheduled backup is due.
pub async fn keep_backing_up(backups: Backups) {
    let mut every_minute = tokio::time::interval(std::time::Duration::from_secs(60));
    every_minute.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every_minute.tick().await;
        let now = jiff::Timestamp::now().as_second();
        if let Err(error) = backups.run_if_due(now).await {
            eprintln!("Bottleship could not check its backup schedule: {error}");
        }
    }
}

/// Whether the backup at `at_minute` (site time) is due: the most recent
/// such moment is past and no backup was tried since.
pub fn is_due(
    at_minute: i64,
    last_tried_at: Option<i64>,
    now: i64,
    zone: &jiff::tz::TimeZone,
) -> bool {
    let Some(due) = last_due(at_minute, now, zone) else {
        return false;
    };
    last_tried_at.is_none_or(|tried| tried < due)
}

/// The most recent moment at or before `now` when the daily backup was due.
fn last_due(at_minute: i64, now: i64, zone: &jiff::tz::TimeZone) -> Option<i64> {
    let here = jiff::Timestamp::from_second(now)
        .ok()?
        .to_zoned_datetime(zone.clone());
    let hour = i8::try_from(at_minute / 60).ok()?;
    let minute = i8::try_from(at_minute % 60).ok()?;
    let today = here
        .date()
        .at(hour, minute, 0, 0)
        .to_zoned_datetime(zone.clone())
        .ok()?;
    let due = if today.timestamp().as_second() <= now {
        today
    } else {
        today.yesterday().ok()?
    };
    Some(due.timestamp().as_second())
}

/// The backups in `folder`, newest first. Other files are left out.
fn list(folder: &Path) -> io::Result<Vec<Kept>> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut kept = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(EXTENSION) else {
            continue;
        };
        let (long, stamp) = match stem.strip_prefix(LONG_PREFIX) {
            Some(stamp) => (true, stamp),
            None => match stem.strip_prefix(DAILY_PREFIX) {
                Some(stamp) => (false, stamp),
                None => continue,
            },
        };
        let Some(made_at) = read_stamp(stamp) else {
            continue;
        };
        kept.push(Kept {
            size: entry.metadata()?.len(),
            name,
            made_at,
            long,
        });
    }
    kept.sort_by(|a, b| b.made_at.cmp(&a.made_at).then(a.name.cmp(&b.name)));
    Ok(kept)
}

fn read_stamp(stamp: &str) -> Option<i64> {
    let civil = jiff::civil::DateTime::strptime("%Y-%m-%d-%H%M%S", stamp).ok()?;
    Some(
        civil
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

/// Which backups go, given all of them newest first: daily ones past the
/// newest [`KEEP_DAILY`], and every long copy but the newest.
pub fn to_delete(kept: &[Kept]) -> Vec<String> {
    let dailies = kept.iter().filter(|backup| !backup.long).skip(KEEP_DAILY);
    let longs = kept.iter().filter(|backup| backup.long).skip(1);
    dailies
        .chain(longs)
        .map(|backup| backup.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn backup(day: i64, long: bool) -> Kept {
        let made_at = 1_763_078_400 + day * DAY;
        let prefix = if long { LONG_PREFIX } else { DAILY_PREFIX };
        Kept {
            name: format!("{prefix}{}{EXTENSION}", restore::stamp(made_at)),
            size: 1,
            made_at,
            long,
        }
    }

    #[test]
    fn three_dailies_and_one_long_copy_are_kept() {
        // Newest first: five dailies, two long copies.
        let kept = vec![
            backup(20, false),
            backup(19, false),
            backup(18, false),
            backup(17, false),
            backup(16, false),
            backup(14, true),
            backup(0, true),
        ];
        assert_eq!(
            to_delete(&kept),
            vec![
                kept[3].name.clone(),
                kept[4].name.clone(),
                kept[6].name.clone()
            ]
        );
        assert!(to_delete(&kept[..3]).is_empty());
    }

    #[test]
    fn backup_names_are_read_back() {
        let dir = tempfile::tempdir().unwrap();
        for item in [backup(1, false), backup(2, true), backup(3, false)] {
            std::fs::write(dir.path().join(&item.name), b"x").unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::write(
            dir.path()
                .join("bottleship-backup-nonsense.bottleship-backup"),
            b"x",
        )
        .unwrap();
        let listed = list(dir.path()).unwrap();
        assert_eq!(
            listed,
            vec![backup(3, false), backup(2, true), backup(1, false)]
        );
    }

    #[test]
    fn the_daily_backup_is_due_once_a_day_at_its_time() {
        let zone = jiff::tz::TimeZone::get("America/Los_Angeles").unwrap();
        let at = |text: &str| -> i64 {
            jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", text)
                .unwrap()
                .to_zoned_datetime(zone.clone())
                .unwrap()
                .timestamp()
                .as_second()
        };
        let three = 3 * 60;
        // Never run: due straight away (the most recent 3:00 is past).
        assert!(is_due(three, None, at("2026-11-14 12:00"), &zone));
        // Ran at 3:01 today: not again until tomorrow's 3:00.
        let ran = at("2026-11-14 03:01");
        assert!(!is_due(three, Some(ran), at("2026-11-14 23:59"), &zone));
        assert!(!is_due(three, Some(ran), at("2026-11-15 02:59"), &zone));
        assert!(is_due(three, Some(ran), at("2026-11-15 03:00"), &zone));
        // Off for a few days: one backup when it comes back, not one per day missed.
        let late = at("2026-11-20 10:00");
        assert!(is_due(three, Some(ran), late, &zone));
        assert!(!is_due(three, Some(late), late + 60, &zone));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod space_tests {
    use super::*;

    #[test]
    fn more_than_the_disk_holds_is_refused_and_a_little_is_fine() {
        let folder = tempfile::tempdir().unwrap();
        assert!(free_bytes(folder.path()).is_some());
        let refused = check_room(folder.path(), u64::MAX / 2);
        assert!(
            matches!(refused, Err(BackupError::NoSpace { .. })),
            "{refused:?}"
        );
        assert!(refused.unwrap_err().to_string().contains("MB is free"));
        check_room(folder.path(), 1).unwrap();
        // A folder that isn't made yet is judged by the one above it.
        check_room(&folder.path().join("not/made/yet"), 1).unwrap();
    }
}
