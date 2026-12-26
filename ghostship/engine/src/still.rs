//! Whether a SQLite database copied while its app runs was still meanwhile.
//! Knows nothing of containers: the caller looks at the files, before and
//! after its copy, and hands over what it saw.
//!
//! SQLite writes in one of two ways. With a log (`-wal`) new changes go
//! there, and whoever puts the copy together sees from the logs whether they
//! belong together (Bottleship's `from_host`). Without one, SQLite keeps the
//! old pages in a journal (`-journal`), writes into the database itself, and
//! then removes, empties or blanks the journal. So such a copy is whole when
//! no journal was in use on either side of it and the file didn't change.

use std::time::Duration;

/// How often a database that changed under the copy is copied.
pub const TRIES: usize = 3;
/// Between two tries.
pub const PAUSE: Duration = Duration::from_secs(1);
/// What to say when it never was.
pub const BUSY: &str =
    "the app kept writing to its file while it was being copied: try again in a moment";
/// As much of a journal as [`in_use`] needs.
pub const JOURNAL_START: usize = 8;

/// A database's files at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look<T> {
    pub size: u64,
    /// When it was last written, as exactly as the caller can tell.
    pub modified: T,
    /// There is a `-wal` beside it.
    pub log: bool,
    /// There is a `-journal` beside it, and it is [`in_use`].
    pub journal: bool,
}

/// Whether a journal that starts like this belongs to a change under way
/// (or cut off). SQLite can also keep a finished one, with its start blanked.
pub fn in_use(start: &[u8]) -> bool {
    start.iter().take(JOURNAL_START).any(|byte| *byte != 0)
}

/// Whether what was copied between these two looks is whole, as far as the
/// database itself goes. With a log that is for the logs to say.
pub fn still<T: PartialEq>(before: &Look<T>, after: &Look<T>) -> bool {
    before.log
        || (!before.journal
            && !after.journal
            && before.size == after.size
            && before.modified == after.modified)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::path::Path;

    fn look(path: &Path) -> Look<std::time::SystemTime> {
        let beside = |ending: &str| {
            let mut name = path.as_os_str().to_owned();
            name.push(ending);
            std::fs::read(name).ok()
        };
        let meta = std::fs::metadata(path).unwrap();
        Look {
            size: meta.len(),
            modified: meta.modified().unwrap(),
            log: beside("-wal").is_some(),
            journal: beside("-journal").is_some_and(|start| in_use(&start)),
        }
    }

    #[test]
    fn a_copy_is_whole_only_when_nothing_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("app.db");
        let journal = dir.path().join("app.db-journal");
        std::fs::write(&db, "pages").unwrap();
        let quiet = look(&db);
        assert!(still(&quiet, &look(&db)));

        // A change under way, seen before or after the copy.
        std::fs::write(&journal, [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]).unwrap();
        let changing = look(&db);
        assert!(!still(&changing, &quiet));
        assert!(!still(&quiet, &changing));
        // Even when nothing else differs: it may stand still halfway.
        assert!(!still(&changing, &changing));

        // A finished journal that is kept, blanked or emptied.
        std::fs::write(&journal, [0; 512]).unwrap();
        assert!(still(&quiet, &look(&db)));
        std::fs::write(&journal, "").unwrap();
        assert!(still(&quiet, &look(&db)));

        // A whole change in between, of the same size.
        let later = quiet.modified + Duration::from_millis(1);
        let file = std::fs::File::options().write(true).open(&db).unwrap();
        file.set_modified(later).unwrap();
        assert!(!still(&quiet, &look(&db)));
    }

    #[test]
    fn with_a_log_the_logs_decide() {
        let before = Look {
            size: 1,
            modified: 1,
            log: true,
            journal: false,
        };
        let after = Look {
            size: 2,
            modified: 2,
            ..before.clone()
        };
        assert!(still(&before, &after));
    }
}
