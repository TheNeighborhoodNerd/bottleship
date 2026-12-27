//! Writing a stack's files (C3), only inside its own folder: the folder the
//! host named is opened once, the stack's subfolder is opened by descriptor
//! inside it, and every file is written as `<name>.bottleship-new`
//! (`O_NOFOLLOW | O_EXCL`, mode 0640), synced and renamed over its name in
//! that same folder. A link anywhere is refused, so nothing is ever written
//! outside. If a step fails, what was written is put back. One previous
//! version of each stack is kept in Ghostship's own data folder, which the
//! quadlet generator never reads, so Undo can swap back.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use ghostship_proto::stacks::check::{file_name_ok, stack_name_ok};
use ghostship_proto::stacks::{MAX_FILE_BYTES, StackFileMark, StackKind, StackPlace};
use rustix::fs::{AtFlags, FileType, Mode, OFlags};

use crate::files::{names_in, open_in, read_at_most};

/// The ending of a file being written; the generator ignores it.
pub const NEW_ENDING: &str = ".bottleship-new";
/// Mode of a written file and of a new stack folder.
pub const FILE_MODE: u32 = 0o640;
pub const FOLDER_MODE: u32 = 0o750;

/// A stack's files by name, as bytes.
pub type Files = BTreeMap<String, Vec<u8>>;

/// Where the previous version of a stack is kept:
/// `<data>/stacks-previous/<role>-<folder>/<name>/`.
pub fn previous_dir(data: &Path, place: &StackPlace) -> PathBuf {
    let role = match place.role {
        ghostship_proto::stacks::FolderRole::Quadlets => "quadlets",
        ghostship_proto::stacks::FolderRole::Stacks => "stacks",
        ghostship_proto::stacks::FolderRole::Compose => "compose",
        ghostship_proto::stacks::FolderRole::ComposeStacks => "compose-stacks",
    };
    data.join("stacks-previous")
        .join(format!("{role}-{}", place.folder))
        .join(&place.name)
}

fn said(what: &str, error: impl std::fmt::Display) -> String {
    format!("{what}: {error}")
}

/// Opens the folder the host named (never through a link).
pub fn open_root(folder: &Path) -> Result<OwnedFd, String> {
    rustix::fs::open(
        folder,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| said("the stacks folder can't be opened", error))
}

/// Opens the stack's own folder inside `root`, making it when `make` and it
/// is missing. A link, or anything but a folder, is refused.
pub fn open_stack(root: &OwnedFd, name: &str, make: bool) -> Result<Option<OwnedFd>, String> {
    if !stack_name_ok(name) {
        return Err(format!("\"{name}\" isn't a stack name Bottleship writes"));
    }
    match rustix::fs::statat(root, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(found) if FileType::from_raw_mode(found.st_mode) == FileType::Directory => {}
        Ok(_) => return Err(format!("{name} is a link or a file, not a stack folder")),
        Err(rustix::io::Errno::NOENT) if make => {
            rustix::fs::mkdirat(root, name, Mode::from_raw_mode(FOLDER_MODE))
                .map_err(|error| said("the stack folder can't be made", error))?;
        }
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(error) => return Err(said("the stack folder can't be read", error)),
    }
    let opened = open_in(root, &cstring(name)?, true)
        .ok_or_else(|| format!("{name} changed while it was being opened"))?;
    Ok(Some(opened))
}

fn cstring(name: &str) -> Result<std::ffi::CString, String> {
    std::ffi::CString::new(name).map_err(|_| format!("\"{name}\" isn't a file name"))
}

/// The stack's own variables, which Compose reads by itself.
const DOT_ENV: &str = ".env";

/// The stack's files now. A file that is a link (or anything but a regular
/// file) with a stack file's name is refused; leftover `.bottleship-new`
/// files are removed. A `.env` that can't be read is passed over instead,
/// and nothing is written over it ([`unread_dot_env_stays`]).
pub fn current_files(dir: &OwnedFd, kind: StackKind) -> Result<Files, String> {
    let most = u64::try_from(MAX_FILE_BYTES).unwrap_or(u64::MAX);
    let mut out = Files::new();
    for name in names_in(dir) {
        let shown = name.to_string_lossy().to_string();
        if shown.ends_with(NEW_ENDING) {
            let _ = rustix::fs::unlinkat(dir, name.as_c_str(), AtFlags::empty());
            continue;
        }
        if !file_name_ok(&shown, kind) {
            continue;
        }
        let found = rustix::fs::statat(dir, name.as_c_str(), AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|error| said("a file can't be read", error))?;
        match FileType::from_raw_mode(found.st_mode) {
            FileType::RegularFile => {}
            // A folder in the way is not a file of the stack.
            FileType::Directory => continue,
            _ if shown == DOT_ENV => continue,
            _ => return Err(format!("{shown} is a link or a device, not a file")),
        }
        match open_in(dir, &name, false).and_then(|fd| read_at_most(fd, most)) {
            Some(bytes) => {
                out.insert(shown, bytes);
            }
            None if shown == DOT_ENV => {}
            None => return Err(format!("{shown} can't be read (or is over 32 KiB)")),
        }
    }
    Ok(out)
}

/// What a write, an undo or a remove did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The names and hashes of the files written.
    pub marks: Vec<(String, String)>,
    /// Whether the version before was kept for Undo. `false`: the change
    /// was made, but Undo can't bring the old one back.
    pub kept: bool,
}

/// The words for a change made whose previous version wasn't kept.
pub const NOT_KEPT: &str =
    "The change was made, but the version before couldn't be kept, so Undo can't bring it back.";

/// Each file the editor saw must still be so (`""`: must not exist yet),
/// and a file written over or removed must have been seen.
pub fn expected(
    current: &Files,
    writing: &[(String, Vec<u8>)],
    remove: &[String],
    expect: &[StackFileMark],
    hash: &dyn Fn(&[u8]) -> String,
) -> Result<(), String> {
    for mark in expect {
        let now = current.get(&mark.name).map(|bytes| hash(bytes));
        let same = match now {
            None => mark.hmac.is_empty(),
            Some(now) => now == mark.hmac,
        };
        if !same {
            return Err(format!(
                "{} changed on the machine since you opened it.",
                mark.name
            ));
        }
    }
    for name in writing.iter().map(|(name, _)| name).chain(remove) {
        if current.contains_key(name) && !expect.iter().any(|mark| mark.name == *name) {
            return Err(format!(
                "{name} changed on the machine since you opened it."
            ));
        }
    }
    Ok(())
}

/// The whole stack must be as Bottleship last saw it: every file there
/// has its mark, and no marked file is gone. For Undo and Remove.
pub fn same_as_seen(
    current: &Files,
    expect: &[StackFileMark],
    hash: &dyn Fn(&[u8]) -> String,
) -> Result<(), String> {
    let names: Vec<String> = current.keys().cloned().collect();
    expected(current, &[], &names, expect, hash)?;
    if let Some(gone) = expect
        .iter()
        .find(|mark| !mark.hmac.is_empty() && !current.contains_key(&mark.name))
    {
        return Err(format!(
            "{} changed on the machine since you opened it.",
            gone.name
        ));
    }
    Ok(())
}

fn write_one(dir: &OwnedFd, name: &str, bytes: &[u8]) -> Result<(), String> {
    let part = format!("{name}{NEW_ENDING}");
    let _ = rustix::fs::unlinkat(dir, part.as_str(), AtFlags::empty());
    let fd = rustix::fs::openat(
        dir,
        part.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(FILE_MODE),
    )
    .map_err(|error| said(&format!("{name} can't be written"), error))?;
    let mut file = std::fs::File::from(fd);
    let written = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| said(&format!("{name} can't be written"), error))
        .and_then(|()| {
            rustix::fs::renameat(dir, part.as_str(), dir, name)
                .map_err(|error| said(&format!("{name} can't be put in place"), error))
        });
    if written.is_err() {
        let _ = rustix::fs::unlinkat(dir, part.as_str(), AtFlags::empty());
    }
    written
}

/// Writes `writing` and removes `remove` in the open stack folder; if any
/// step fails, every file touched goes back to `before` (or is removed if it
/// wasn't there). The names and hashes of the files written.
pub fn apply(
    dir: &OwnedFd,
    before: &Files,
    writing: &[(String, Vec<u8>)],
    remove: &[String],
    hash: &dyn Fn(&[u8]) -> String,
) -> Result<Vec<(String, String)>, String> {
    let mut touched: Vec<&str> = Vec::new();
    let mut failed: Option<String> = None;
    for (name, bytes) in writing {
        touched.push(name);
        if let Err(why) = write_one(dir, name, bytes) {
            failed = Some(why);
            break;
        }
    }
    if failed.is_none() {
        for name in remove {
            if !before.contains_key(name) {
                continue;
            }
            touched.push(name);
            if let Err(error) = rustix::fs::unlinkat(dir, name.as_str(), AtFlags::empty()) {
                failed = Some(said(&format!("{name} can't be removed"), error));
                break;
            }
        }
    }
    if let Some(why) = failed {
        for name in touched {
            match before.get(name) {
                Some(old) => {
                    let _ = write_one(dir, name, old);
                }
                None => {
                    let _ = rustix::fs::unlinkat(dir, name, AtFlags::empty());
                }
            }
        }
        return Err(format!("{why}; what was written was put back"));
    }
    Ok(writing
        .iter()
        .map(|(name, bytes)| (name.clone(), hash(bytes)))
        .collect())
}

/// Replaces the kept previous version with `files` (owner only).
pub fn keep_previous(previous: &Path, files: &Files) -> Result<(), String> {
    match std::fs::remove_dir_all(previous) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(said("the previous version can't be replaced", error));
        }
        _ => {}
    }
    std::fs::create_dir_all(previous)
        .map_err(|error| said("the previous version can't be kept", error))?;
    for (name, bytes) in files {
        crate::files::write_private(&previous.join(name), bytes)
            .map_err(|error| said("the previous version can't be kept", error))?;
    }
    Ok(())
}

/// The kept previous version, or `None` when there is none.
pub fn read_previous(previous: &Path, kind: StackKind) -> Result<Option<Files>, String> {
    let listing = match std::fs::read_dir(previous) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(said("the previous version can't be read", error)),
    };
    let mut out = Files::new();
    for entry in listing.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !file_name_ok(&name, kind) || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let bytes = std::fs::read(entry.path())
            .map_err(|error| said("the previous version can't be read", error))?;
        out.insert(name, bytes);
    }
    Ok(Some(out))
}

fn names_ok(
    kind: StackKind,
    writing: &[(String, Vec<u8>)],
    remove: &[String],
) -> Result<(), String> {
    for name in writing.iter().map(|(name, _)| name).chain(remove) {
        if !file_name_ok(name, kind) {
            return Err(format!("\"{name}\" isn't a file name Bottleship writes"));
        }
    }
    Ok(())
}

/// A `.env` on the machine that [`current_files`] couldn't read is never
/// written over: Undo couldn't bring it back.
fn unread_dot_env_stays(
    dir: &OwnedFd,
    before: &Files,
    writing: &[(String, Vec<u8>)],
) -> Result<(), String> {
    let wanted = writing.iter().any(|(name, _)| name == DOT_ENV);
    if !wanted || before.contains_key(DOT_ENV) {
        return Ok(());
    }
    match rustix::fs::statat(dir, DOT_ENV, AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => Ok(()),
        _ => Err(".env on this machine is a link or can't be read (or is over 32 KiB), so it isn't written over. Change it on the machine.".to_string()),
    }
}

/// What of `before` is kept for Undo. `.env` holds the host's own values,
/// so it is kept only when the change wrote or removed it: Undo of a change
/// that left it alone (a Git deploy always does) leaves it alone too. One the
/// change made is kept as empty, so Undo empties it.
fn kept_for_undo(before: &Files, writing: &[(String, Vec<u8>)], remove: &[String]) -> Files {
    let mut kept = before.clone();
    if writing.iter().any(|(name, _)| name == DOT_ENV) {
        kept.entry(DOT_ENV.to_string()).or_default();
    } else if !remove.iter().any(|name| name == DOT_ENV) {
        kept.remove(DOT_ENV);
    }
    kept
}

/// Writes a stack: checks `expect`, applies, then keeps what was there as
/// the previous version. The names and hashes of the files written.
#[allow(clippy::too_many_arguments)]
pub fn write_stack(
    folder: &Path,
    place: &StackPlace,
    previous: &Path,
    writing: &[(String, Vec<u8>)],
    remove: &[String],
    expect: &[StackFileMark],
    hash: &dyn Fn(&[u8]) -> String,
) -> Result<Written, String> {
    // Every name checked before anything is made or changed.
    names_ok(place.kind, writing, remove)?;
    let root = open_root(folder)?;
    let dir = open_stack(&root, &place.name, true)?
        .ok_or_else(|| "the stack folder can't be made".to_string())?;
    write_in(&dir, place.kind, previous, writing, remove, expect, hash)
}

/// [`write_stack`] in a stack folder already open.
pub fn write_in(
    dir: &OwnedFd,
    kind: StackKind,
    previous: &Path,
    writing: &[(String, Vec<u8>)],
    remove: &[String],
    expect: &[StackFileMark],
    hash: &dyn Fn(&[u8]) -> String,
) -> Result<Written, String> {
    names_ok(kind, writing, remove)?;
    let before = current_files(dir, kind)?;
    expected(&before, writing, remove, expect, hash)?;
    unread_dot_env_stays(dir, &before, writing)?;
    let marks = apply(dir, &before, writing, remove, hash)?;
    let kept = keep_previous(previous, &kept_for_undo(&before, writing, remove)).is_ok();
    Ok(Written { marks, kept })
}

/// Undo: the previous version back in place, and what was there kept as
/// the previous one (so Undo again redoes). `expect`: the stack as
/// Bottleship last saw it (`None` only for Ghostship's own put-back after
/// a failed deploy, of files it has just written itself).
pub fn undo_stack(
    folder: &Path,
    place: &StackPlace,
    previous: &Path,
    expect: Option<&[StackFileMark]>,
    hash: &dyn Fn(&[u8]) -> String,
) -> Result<Written, String> {
    let earlier = read_previous(previous, place.kind)?
        .ok_or_else(|| "No earlier version of this stack is kept.".to_string())?;
    let root = open_root(folder)?;
    let dir = open_stack(&root, &place.name, true)?
        .ok_or_else(|| "the stack folder can't be made".to_string())?;
    let now = current_files(&dir, place.kind)?;
    if let Some(expect) = expect {
        same_as_seen(&now, expect, hash)?;
    }
    let writing: Vec<(String, Vec<u8>)> = earlier.into_iter().collect();
    unread_dot_env_stays(&dir, &now, &writing)?;
    // A `.env` the earlier version doesn't hold stays as it is.
    let remove: Vec<String> = now
        .keys()
        .filter(|name| *name != DOT_ENV)
        .filter(|name| !writing.iter().any(|(written, _)| written == *name))
        .cloned()
        .collect();
    let marks = apply(&dir, &now, &writing, &remove, hash)?;
    let kept = keep_previous(previous, &kept_for_undo(&now, &writing, &remove)).is_ok();
    Ok(Written { marks, kept })
}

/// Remove: the files kept as the previous version, then removed, then the
/// empty stack folder. Undo brings them back.
pub fn remove_stack_files(
    folder: &Path,
    place: &StackPlace,
    previous: &Path,
    expect: &[StackFileMark],
    hash: &dyn Fn(&[u8]) -> String,
) -> Result<(), String> {
    let root = open_root(folder)?;
    let Some(dir) = open_stack(&root, &place.name, false)? else {
        return Err("that stack isn't on this machine any more".to_string());
    };
    let now = current_files(&dir, place.kind)?;
    same_as_seen(&now, expect, hash)?;
    // Nothing is removed unless Undo can bring it back.
    keep_previous(previous, &now)?;
    let names: Vec<String> = now.keys().cloned().collect();
    apply(&dir, &now, &[], &names, &|_: &[u8]| String::new())?;
    drop(dir);
    // Only when empty: anything else in it (a data folder) stays.
    let _ = rustix::fs::unlinkat(&root, place.name.as_str(), AtFlags::REMOVEDIR);
    Ok(())
}

#[cfg(test)]
#[path = "stacks_write_tests.rs"]
mod tests;
