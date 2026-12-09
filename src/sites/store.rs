//! Where the files of hosted websites live: in the data folder, one file per
//! distinct content, named by its fingerprint (`site-files/ab/abcdef…`).
//!
//! Website files used to sit in the database, which meant every upload and
//! every file was held whole in memory, and SQLite caps one value near 1 GB.
//! The owner dropped the size limits (2026-11-13); the owner chose files on disk
//! (2026-11-14, option B in the plan) so big videos can be streamed and read
//! in parts. A backup must copy this folder as well as the database.
//!
//! Files are written to `site-files/incoming/` first, under a random name,
//! and only moved to their real name once complete and checked. Anything
//! left in `incoming/` (a crash in the middle of an upload) is deleted when
//! Bottleship starts.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The folder inside the data folder.
pub const FOLDER: &str = "site-files";
const INCOMING: &str = "incoming";

/// The website file store.
/// Left free on the disk while an upload comes in, for the database and the
/// logs (review, 2026-11-18).
pub const DISK_RESERVE: u64 = 512 * 1024 * 1024;

/// How often, in bytes received, an upload looks at the free space again.
pub const SPACE_CHECK_EVERY: u64 = 8 * 1024 * 1024;

/// Whether an upload at `written` bytes, adding `piece`, looks at the disk:
/// at its start, and each time it passes a multiple of [`SPACE_CHECK_EVERY`].
/// A count that would overflow always looks (never a reason to skip it).
fn looks_again(written: u64, piece: u64) -> bool {
    match written.checked_add(piece) {
        Some(after) => written == 0 || written / SPACE_CHECK_EVERY != after / SPACE_CHECK_EVERY,
        None => true,
    }
}

/// Uploads from build jobs (a site token) received at once (#132). One
/// more is refused, not queued, so a token can never make the admin's own
/// uploads wait.
pub static RECEIVING_SCRIPTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Uploads from an admin's browser received at once; more wait their turn.
/// With [`RECEIVING_SCRIPTS`], at most four uploads ever come in together.
pub static RECEIVING_PAGES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// A build job's upload is measured over windows this long: one that sends
/// less than [`SCRIPT_MIN_PER_WINDOW`] in a window (or nothing at all) is
/// dropped, so it can't hold its turn by trickling.
pub const SCRIPT_PIECE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The least a build job's upload must send in each [`SCRIPT_PIECE_WAIT`].
/// Far below any real connection (64 KiB a minute).
pub const SCRIPT_MIN_PER_WINDOW: u64 = 64 * 1024;

/// The sites with a build job's upload coming in now: one per site, so one
/// site's token can't take both [`RECEIVING_SCRIPTS`] turns.
static SITES_RECEIVING: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<i64>>> =
    std::sync::LazyLock::new(Default::default);

/// A site's one upload turn, given back when dropped.
#[derive(Debug)]
pub struct SiteTurn(i64);

impl SiteTurn {
    /// The site's turn, or `None` if one of its uploads is already coming in.
    pub fn take(site: i64) -> Option<Self> {
        let mut receiving = SITES_RECEIVING.lock().ok()?;
        // `then`, never `then_some`: a turn made and dropped while the lock
        // is held would wait on it for ever, and give back another upload's.
        receiving.insert(site).then(|| Self(site))
    }
}

impl Drop for SiteTurn {
    fn drop(&mut self) {
        if let Ok(mut receiving) = SITES_RECEIVING.lock() {
            receiving.remove(&self.0);
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileStore {
    root: PathBuf,
}

impl FileStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            root: data_dir.join(FOLDER),
        }
    }

    /// Where the file with this fingerprint lives (whether or not it exists).
    pub fn path_of(&self, hash: &[u8]) -> PathBuf {
        let name = crate::auth::hex(hash);
        let folder = name.get(..2).unwrap_or("00");
        self.root.join(folder).join(&name)
    }

    /// A new file being written, under a random name in `incoming/`. It is
    /// deleted when dropped unless [`FileStore::keep`] moves it into place.
    pub fn incoming(&self) -> io::Result<Incoming> {
        let folder = self.root.join(INCOMING);
        std::fs::create_dir_all(&folder)?;
        let name = crate::sites::visitors::new_token()
            .map_err(|_| io::Error::other("no random numbers"))?;
        let path = folder.join(name);
        let file = File::options().write(true).create_new(true).open(&path)?;
        Ok(Incoming {
            path: Some(path),
            file: Some(file),
            hasher: Sha256::new(),
            written: 0,
        })
    }

    /// Moves a finished file into place under its fingerprint. If that
    /// content is already stored, whole, the new copy is simply dropped.
    pub fn keep(&self, mut incoming: Incoming) -> io::Result<Kept> {
        let hash = incoming.hasher.clone().finalize().to_vec();
        let size = incoming.written;
        // Not forced to disk here, one file at a time: that made a site of
        // thousands of small files take minutes. [`FileStore::flush`] does
        // it once for the whole upload, before the database notes the
        // files. A file cut short by a crash before then is unused, and is
        // replaced (below) or tidied at the next start.
        if let Some(mut file) = incoming.file.take() {
            file.flush()?;
        }
        let target = self.path_of(&hash);
        // Already stored, at the right size: the new copy is dropped. A
        // stored copy of the wrong size (cut short by a crash or a full
        // disk) is replaced, never reused.
        let complete = std::fs::metadata(&target).is_ok_and(|found| found.len() == size);
        if !complete {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if let Some(path) = incoming.path.take() {
                std::fs::rename(&path, &target)?;
            }
        }
        Ok(Kept { hash, size })
    }

    /// Bytes free for Bottleship on the disk the store is on, or `None` where
    /// that can't be told (not Linux or another Unix).
    pub fn free_bytes(&self) -> io::Result<Option<u64>> {
        std::fs::create_dir_all(&self.root)?;
        Ok(crate::backup::free_bytes(&self.root))
    }

    /// Whether `piece` more bytes may be added to an upload that has
    /// `written` so far, leaving [`DISK_RESERVE`] free. The disk is looked at
    /// again every [`SPACE_CHECK_EVERY`] bytes, so uploads running at once
    /// each see what the others wrote (#132); between looks each may add at
    /// most that much, and few run together ([`RECEIVING_SCRIPTS`], [`RECEIVING_PAGES`]).
    pub fn room_for(&self, written: u64, piece: u64) -> io::Result<bool> {
        if !looks_again(written, piece) {
            return Ok(true);
        }
        Ok(self.free_bytes()?.is_none_or(|free| {
            free >= DISK_RESERVE
                .saturating_add(piece)
                .saturating_add(SPACE_CHECK_EVERY)
        }))
    }

    /// Forces the stored files with these fingerprints onto the disk, so a
    /// power cut can't leave them empty once the database says they're
    /// there. On Linux one flush of the whole disk the store is on
    /// (`syncfs`), far quicker than one per file; elsewhere, file by file.
    pub fn flush(&self, hashes: &[Vec<u8>]) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            let _ = hashes;
            let root = File::open(&self.root)?;
            rustix::fs::syncfs(&root).map_err(io::Error::from)
        }
        #[cfg(not(target_os = "linux"))]
        {
            hashes
                .iter()
                .try_for_each(|hash| File::open(self.path_of(hash))?.sync_all())
        }
    }

    /// Deletes a stored file that nothing uses any more. A file that is
    /// already gone is not a problem.
    pub fn forget(&self, hash: &[u8]) -> io::Result<()> {
        match std::fs::remove_file(self.path_of(hash)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Deletes what a crash left half-written. Called when Bottleship starts.
    pub fn clear_incoming(&self) -> io::Result<()> {
        match std::fs::remove_dir_all(self.root.join(INCOMING)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Deletes every stored file whose fingerprint isn't in `used`. Run at
    /// start-up only, when no upload is under way.
    pub fn forget_all_but(&self, used: &std::collections::HashSet<Vec<u8>>) -> io::Result<()> {
        let used: std::collections::HashSet<String> =
            used.iter().map(|hash| crate::auth::hex(hash)).collect();
        let folders = match std::fs::read_dir(&self.root) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        for folder in folders {
            let folder = folder?;
            if folder.file_name() == INCOMING || !folder.file_type()?.is_dir() {
                continue;
            }
            for file in std::fs::read_dir(folder.path())? {
                let file = file?;
                let name = file.file_name();
                if !used.contains(name.to_string_lossy().as_ref()) {
                    std::fs::remove_file(file.path())?;
                }
            }
        }
        Ok(())
    }

    /// A temporary file for an upload as it arrives, in `incoming/` (so it is
    /// on the same disk, and cleared at start-up if left behind).
    pub fn upload_file(&self) -> io::Result<Incoming> {
        self.incoming()
    }
}

/// A file being written into the store. Counts and fingerprints what is
/// written; deleted on drop unless kept.
#[derive(Debug)]
pub struct Incoming {
    path: Option<PathBuf>,
    file: Option<File>,
    hasher: Sha256,
    written: u64,
}

impl Incoming {
    /// How many bytes were written so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Where it is being written (for reading an upload back).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Finishes writing and gives the file back for reading, still deleted
    /// when the [`Incoming`] is dropped.
    pub fn reopen(&mut self) -> io::Result<File> {
        if let Some(mut file) = self.file.take() {
            file.flush()?;
        }
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| io::Error::other("already kept"))?;
        File::open(path)
    }
}

impl Write for Incoming {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("already finished"))?;
        let written = file.write(bytes)?;
        let done = bytes.get(..written).unwrap_or(bytes);
        self.hasher.update(done);
        self.written = self.written.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        drop(self.file.take());
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A file moved into the store: its fingerprint and size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub hash: Vec<u8>,
    pub size: u64,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// #132: the disk is looked at when an upload starts and each time it
    /// passes another 8 MiB, never more than that apart.
    #[test]
    fn an_upload_looks_at_the_disk_every_few_megabytes() {
        let every = SPACE_CHECK_EVERY;
        assert!(looks_again(0, 10), "at the start");
        assert!(!looks_again(10, 10));
        assert!(!looks_again(every - 20, 10));
        assert!(looks_again(every - 5, 10), "passing the first boundary");
        assert!(!looks_again(every + 5, 10));
        assert!(
            looks_again(every + 5, every),
            "a big piece always passes one"
        );
        assert!(looks_again(u64::MAX - 1, 10), "never overflows");
        // With room to spare (a test's temporary folder), it is allowed.
        let folder = tempfile::tempdir().unwrap();
        let store = FileStore::new(folder.path());
        if store
            .free_bytes()
            .unwrap()
            .is_some_and(|free| free > DISK_RESERVE + 2 * every)
        {
            assert!(store.room_for(0, 4096).unwrap());
        }
    }

    /// #132: one build-job upload per site at a time; its turn comes back
    /// when it ends, however it ends.
    #[test]
    fn a_site_has_one_upload_turn() {
        let site = -132;
        let first = SiteTurn::take(site).expect("free");
        assert!(SiteTurn::take(site).is_none(), "already one");
        let other = SiteTurn::take(site - 1).expect("another site's is separate");
        drop(first);
        assert!(SiteTurn::take(site).is_some(), "given back");
        drop(other);
    }

    #[test]
    fn a_kept_file_lives_under_its_fingerprint_and_a_dropped_one_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let store = FileStore::new(folder.path());

        let mut first = store.incoming().unwrap();
        first.write_all(b"hello").unwrap();
        let kept = store.keep(first).unwrap();
        assert_eq!(kept.size, 5);
        assert_eq!(kept.hash, Sha256::digest(b"hello").to_vec());
        assert_eq!(std::fs::read(store.path_of(&kept.hash)).unwrap(), b"hello");

        // The same content again: stored once.
        let mut again = store.incoming().unwrap();
        again.write_all(b"hello").unwrap();
        assert_eq!(store.keep(again).unwrap(), kept);

        // Dropped before being kept: nothing left behind.
        let mut dropped = store.incoming().unwrap();
        dropped.write_all(b"half").unwrap();
        let path = dropped.path().unwrap().to_path_buf();
        drop(dropped);
        assert!(!path.exists());

        // A stored copy cut short (a crash, a full disk) is replaced, not
        // reused.
        std::fs::write(store.path_of(&kept.hash), b"hel").unwrap();
        let mut whole = store.incoming().unwrap();
        whole.write_all(b"hello").unwrap();
        assert_eq!(store.keep(whole).unwrap(), kept);
        assert_eq!(std::fs::read(store.path_of(&kept.hash)).unwrap(), b"hello");

        store.flush(std::slice::from_ref(&kept.hash)).unwrap();

        store.forget(&kept.hash).unwrap();
        assert!(!store.path_of(&kept.hash).exists());
        store.forget(&kept.hash).unwrap();
    }

    #[test]
    fn start_up_clears_half_written_files() {
        let folder = tempfile::tempdir().unwrap();
        let store = FileStore::new(folder.path());
        let mut left = store.incoming().unwrap();
        left.write_all(b"crash").unwrap();
        let path = left.path().unwrap().to_path_buf();
        std::mem::forget(left);
        assert!(path.exists());
        store.clear_incoming().unwrap();
        assert!(!path.exists());
    }
}
