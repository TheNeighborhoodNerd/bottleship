//! Files Ghostship keeps for itself on the machine.
use std::io::Read;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use rustix::fs::{Mode, OFlags};

/// Writes `bytes` to `path` owner-only (0600), whole or not at all: a
/// fresh part file, synced, then renamed over the old one (#221). A
/// leftover part file (or a link someone put there) is removed, never
/// written through.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let part = path.with_extension("part");
    match std::fs::remove_file(&part) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&part, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// Opens `name` in `dir` without following a link, without blocking on a
/// FIFO; `None` unless what was opened is a regular file (or, with
/// `folder`, a folder).
pub fn open_in(dir: &OwnedFd, name: &std::ffi::CStr, folder: bool) -> Option<OwnedFd> {
    let wanted = if folder {
        rustix::fs::FileType::Directory
    } else {
        rustix::fs::FileType::RegularFile
    };
    // Looked at first, so a device is never opened; checked again once
    // open, so a swap in between is caught too.
    let before =
        rustix::fs::statat(dir.as_fd(), name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW).ok()?;
    if rustix::fs::FileType::from_raw_mode(before.st_mode) != wanted {
        return None;
    }
    let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    if folder {
        flags |= OFlags::DIRECTORY;
    }
    let fd = rustix::fs::openat(dir.as_fd(), name, flags, Mode::empty()).ok()?;
    let stat = rustix::fs::fstat(&fd).ok()?;
    let same = stat.st_dev == before.st_dev && stat.st_ino == before.st_ino;
    (same && rustix::fs::FileType::from_raw_mode(stat.st_mode) == wanted).then_some(fd)
}

pub fn names_in(dir: &OwnedFd) -> Vec<std::ffi::CString> {
    let Ok(listing) = rustix::fs::Dir::read_from(dir.as_fd()) else {
        return Vec::new();
    };
    let mut names: Vec<std::ffi::CString> = listing
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_owned())
        .filter(|name| name.as_bytes() != b"." && name.as_bytes() != b"..")
        .take(10_000)
        .collect();
    // Sorted before cutting, so a big folder gives the same files each time.
    names.sort();
    names.truncate(1000);
    names
}

/// A file's contents, if it is at most `most` bytes.
pub fn read_at_most(fd: OwnedFd, most: u64) -> Option<Vec<u8>> {
    let mut contents = Vec::new();
    std::fs::File::from(fd)
        .take(most + 1)
        .read_to_end(&mut contents)
        .ok()?;
    (contents.len() as u64 <= most).then_some(contents)
}

/// Reads a list Ghostship keeps in its data folder to guard something (the
/// image names in use, the volumes of protected containers). No file: the
/// empty list. A file that can't be read, or isn't what Ghostship wrote,
/// is an error, never the empty list: taking it as empty would give away
/// what it guards.
pub fn read_kept<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let broken = |why: String| {
        format!(
            "Ghostship can't read its own list {name} in its data folder ({why}), so it can't tell what that list guards and refuses. Look at the file on the machine; moving it away starts the list again"
        )
    };
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| broken(error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(broken(error.to_string())),
    }
}

/// Says a kept list's trouble in the log once, not at every look.
pub fn say_once(said: &std::sync::atomic::AtomicBool, why: &str) {
    if !said.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("{why}");
    }
}
