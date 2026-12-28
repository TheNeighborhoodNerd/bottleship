//! The words of "Choose from a host" on Import (2026-12-25).

use ghostship_proto::import_files::{List, Why, is_database};

pub const OR: &str = "or";
pub const BUTTON: &str = "Choose from a host";
pub const BUSY: &str = "Looking on your hosts…";
pub const CLOSE: &str = "Close";
pub const BACK: &str = "Back to the files";
pub const TITLE: &str = "Files found on your hosts";
pub const NEW: &str = "Off until you allow it.";
pub const NEW_MORE: &str = "A host shows files here only after someone allows it on that host. It is read only: nothing there can be changed.";
pub const HOSTS: &str = "Hosts";
pub const NO_HOSTS: &str = "No host is connected yet. You can still upload the file.";
pub const NONE: &str = "None found on this host, up to four folders deep. A file with another name isn't found: upload it instead.";
pub const CUT: &str = "This list may not be complete: the folder holds more than is looked through. Upload the file if it isn't here.";
pub const SHUT: &str = "Ghostship may not look in some of the folders on this host. Upload the file if it is in one of those.";
pub const FILE: &str = "File";
pub const SIZE: &str = "Size";
pub const CHANGED: &str = "Changed";
pub const LEFT: &str = "The page was left before the file was here.";
pub const NEXT: &str =
    "You may be asked for your password. Then you see what is in the file, as with an upload.";

pub const SHORT_OLD: &str = "Update needed";
pub const SHORT_NOT_ALLOWED: &str = "Not allowed yet";
pub const SHORT_RAN_OUT: &str = "Ran out";
pub const SHORT_PROBLEM: &str = "No answer";

pub const OPENS: &str = "This opens more than one file: every compose file in the folder can then be read, with the passwords in it, and so can the other files Import knows by name.";
pub const HOW: &str = "It can only be allowed on the host itself, never from Bottleship. In the command or file that starts Ghostship there:";
pub const ADD_WORD: &str = "Add this word to the ones in GHOSTSHIP_ALLOW:";
pub const WORD: &str = "import_files";
pub const ADD_FOLDER: &str = "Give it the folder, read only:";
pub const FOLDER_LINE: &str =
    "--mount type=bind,src=/opt,dst=/import/opt,readonly,bind-recursive=disabled";
pub const PODMAN: &str = "On Podman, and on Docker before version 25, write bind-nonrecursive in place of bind-recursive=disabled.";
pub const ONE_APP: &str = "Where that is enough, give it only the app's folder: src=/opt/caddy.";
pub const START_AGAIN: &str = "Start Ghostship again.";
pub const ENDS: &str = "It ends by itself 24 hours after Ghostship started. Take both out again when you are done. Until then you can upload the file instead.";

pub const OLD_TITLE: &str = "Update Ghostship first";
pub const OLD: &str = "The Ghostship on this host is too old for this. After its update you can see here how to allow it.";
pub const NO_FOLDER_TITLE: &str = "The word is there, the folder isn't";
pub const NO_FOLDER: &str = "This host allows it, but Ghostship has no folder to look in.";
pub const NO_WORD_TITLE: &str = "The folder is there, the word isn't";
pub const NO_WORD: &str = "Ghostship has the folder on this host, but isn't allowed to look in it.";
pub const WRITABLE_TITLE: &str = "The folder isn't read only";
pub const WRITABLE: &str =
    "Ghostship could change files in it, so it doesn't look. Give it the folder like this:";
pub const RAN_OUT_TITLE: &str = "The 24 hours are over";
pub const RAN_OUT: &str = "To use it again, start Ghostship again on that host. If you are done importing, take the word and the folder out first.";
pub const PROBLEM_TITLE: &str = "This host couldn't be asked";

/// Whose import it is, on Import.
pub fn from(list: List) -> &'static str {
    match list {
        List::Kuma => "Uptime Kuma",
        List::Services => "Homepage and Homarr",
        List::Caddy => "Caddy",
        List::Stacks => "Portainer",
        List::Alerts => "Dozzle",
        List::Homelable => "Homelable",
        List::Beszel => "Beszel",
    }
}

/// Why a host gave no list or no file.
pub fn why(why: Why) -> &'static str {
    match why {
        Why::NotAllowed | Why::NoWord | Why::NoFolder => "This host doesn't allow it any more.",
        Why::Writable => WRITABLE_TITLE,
        Why::RanOut => RAN_OUT_TITLE,
        Why::NoSafeWay => {
            "This host's system has no way to open files that is safe enough for this. Upload the file instead."
        }
        Why::Busy => "This host is still busy with another search or file. Try again in a moment.",
        Why::Slow => "The disk on this host took too long. Upload the file, or try again later.",
        Why::TooMany => {
            "This host gives no more lists or files this hour. Upload the file, or try again later."
        }
        Why::Gone => {
            "That file isn't there any more, or the list is older than five minutes. Look again."
        }
        Why::NotReadable => "Ghostship may not read this file. Upload it instead.",
        Why::TooBig => "That file is too big to import.",
        Why::Changing => {
            "The app kept writing to its file while it was being copied. Try again in a moment."
        }
        Why::NoRoom => "Ghostship couldn't keep the copy: look at the room on that host's disk.",
        Why::Other => "That didn't work on this host. Upload the file instead.",
    }
}

/// A file over the most its import reads. `size`: what the list said.
pub fn too_big(list: List, path: &str, size: u64) -> String {
    use super::words;
    let from = match list {
        List::Services if is_database(path) => "Homarr",
        List::Services => "Homepage",
        _ => from(list),
    };
    let help = match list {
        List::Kuma => words::TOO_BIG_KUMA,
        _ => words::TOO_BIG_UPLOAD,
    };
    let most = list.most(path);
    // Under it by itself: too big with the newest changes beside it, or it
    // has grown since.
    let size = Some(size).filter(|size| *size > most);
    format!("{} {help}", words::too_big(from, size, most))
}

/// For Activity.
pub fn log(list: List, path: &str) -> String {
    format!("read {path} to import it ({})", from(list))
}

pub fn log_done(path: &str) -> String {
    format!("{path} was read")
}

pub fn log_failed(path: &str, why: &str) -> String {
    format!("{path} wasn't read: {why}")
}

pub fn count(files: usize) -> String {
    match files {
        0 => "Nothing found".to_string(),
        1 => "1 file".to_string(),
        more => format!("{more} files"),
    }
}

pub fn found_on(host: &str, from: &str) -> String {
    format!("Files on {host} that the import from {from} knows")
}

pub fn not_allowed(host: &str) -> String {
    format!("{host} doesn't allow this yet")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn too_big_says_the_limit_and_what_helps() {
        let mb = 1024 * 1024;
        assert_eq!(
            too_big(List::Homelable, "homelab.db", 300 * mb),
            "This file is 300 MB, which is too big. The import from Homelable takes at most 16 MB, so this file can't be imported. Uploading it doesn't help: the limit is the same."
        );
        let homarr = too_big(List::Services, "appdata/db/db.sqlite", 65 * mb);
        assert!(homarr.contains("The import from Homarr takes at most 64 MB"));
        let homepage = too_big(List::Services, "services.yaml", mb);
        assert!(homepage.contains("The import from Homepage takes at most 256 KB"));
        // Too big only together with its log.
        let kuma = too_big(List::Kuma, "kuma.db", mb);
        assert!(kuma.starts_with("This file is too big. "));
        assert!(kuma.ends_with(super::super::words::TOO_BIG_KUMA));
    }
}
