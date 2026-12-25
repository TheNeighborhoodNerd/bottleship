//! Opening somebody else's SQLite file safely (#486): another program's
//! database that an admin uploads to import from it (Uptime Kuma's
//! `kuma.db`).
//!
//! The file is hostile until read. It is opened read-only and `immutable`
//! (nothing beside it is looked at or made), with SQLite's defensive
//! settings: no triggers, no views, an untrusted schema, no attached
//! databases, a limit on the size of any value, and a time limit on the
//! whole read. A file left in write-ahead mode is first marked as an
//! ordinary one (bytes 18 and 19 of its header; the pages are the same in
//! both), so it can be opened without its `-wal` file. Callers read only the
//! tables and columns they name, and check [`ordinary_table`] first.
//!
//! The same rules as the Homarr import's in-memory reader
//! ([`crate::homepage::homarr_db`]), for files too big to hold in memory.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::{Connection, OpenFlags};

/// The first 16 bytes of every SQLite file.
pub const MAGIC: &[u8; 16] = b"SQLite format 3\0";
/// SQLite's header.
const HEADER: usize = 100;

/// Whether these bytes look like the start of an SQLite file.
pub fn looks_like_sqlite(start: &[u8]) -> bool {
    start.starts_with(MAGIC)
}

/// Why a file couldn't be opened.
#[derive(Debug)]
pub enum OpenError {
    /// Not an SQLite file (or too short to be one).
    NotADatabase,
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
}

impl From<rusqlite::Error> for OpenError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<std::io::Error> for OpenError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Opens an uploaded file that only this program writes to (a temporary
/// copy): marks it as an ordinary (not write-ahead) file in place, then
/// opens it as described above. `max_value`: the longest text or blob read;
/// `max_time`: how long the reading may take before SQLite stops it.
pub fn open_upload(
    path: &Path,
    max_value: i32,
    max_time: Duration,
) -> Result<Connection, OpenError> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let mut head = [0u8; HEADER];
    if file.read_exact(&mut head).is_err() || !looks_like_sqlite(&head) {
        return Err(OpenError::NotADatabase);
    }
    if head[18] != 1 || head[19] != 1 {
        file.seek(SeekFrom::Start(18))?;
        file.write_all(&[1, 1])?;
        file.sync_all()?;
    }
    drop(file);
    let uri = ["file:", &uri_path(path), "?immutable=1"].concat();
    let mut db = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    harden(&mut db, max_value, max_time)?;
    Ok(db)
}

/// Puts the log beside a copied database (`path-wal`) into it, and says
/// whether the result is whole. For a copy made while its app was running;
/// the same limits as [`open_upload`].
pub fn put_log_in(path: &Path, max_time: Duration) -> Result<bool, OpenError> {
    let mut head = [0u8; HEADER];
    let mut file = OpenOptions::new().read(true).open(path)?;
    if file.read_exact(&mut head).is_err() || !looks_like_sqlite(&head) {
        return Ok(false);
    }
    drop(file);
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    harden(&mut db, i32::MAX, max_time)?;
    db.pragma_update(None, "query_only", false)?;
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    let said: String = db.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    Ok(said == "ok")
}

/// The path as a `file:` address: `%`, `?` and `#` (and anything not
/// printable ASCII) escaped.
fn uri_path(path: &Path) -> String {
    let mut out = String::new();
    for byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'%' | b'?' | b'#' => out.push_str(&format!("%{byte:02X}")),
            0x21..=0x7e => out.push(char::from(*byte)),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Everything off that a crafted file could use, and the limits.
fn harden(db: &mut Connection, max_value: i32, max_time: Duration) -> rusqlite::Result<()> {
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, max_value)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    // SQLite's advice for files from elsewhere: lower limits on what a
    // crafted schema can ask of the parser (Kuma's widest table has about
    // 90 columns; the reads here are short).
    db.set_limit(Limit::SQLITE_LIMIT_COLUMN, 500)?;
    db.set_limit(Limit::SQLITE_LIMIT_EXPR_DEPTH, 100)?;
    db.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, 100_000)?;
    db.pragma_update(None, "cell_size_check", true)?;
    db.pragma_update(None, "query_only", true)?;
    let started = Instant::now();
    db.progress_handler(500, Some(move || started.elapsed() > max_time))?;
    Ok(())
}

/// Whether there is an ordinary table by this name, without computed
/// columns: `None` when there is nothing, `Some(false)` for a view, a
/// virtual table or one with a computed column (which could make reading
/// costly).
pub fn ordinary_table(db: &Connection, table: &str) -> rusqlite::Result<Option<bool>> {
    let found: Result<(String, String), _> = db.query_row(
        "SELECT type, COALESCE(substr(sql, 1, 14), '') FROM sqlite_master WHERE name = ?1",
        [table],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    match found {
        Ok((kind, sql)) => {
            if kind != "table" || !sql.to_ascii_uppercase().starts_with("CREATE TABLE") {
                return Ok(Some(false));
            }
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(error) => return Err(error),
    }
    let computed: i64 = db.query_row(
        "SELECT COUNT(*) FROM pragma_table_xinfo(?1) WHERE hidden != 0",
        [table],
        |row| row.get(0),
    )?;
    Ok(Some(computed == 0))
}

/// The names of a table's columns (an older version of a program may not
/// have them all).
pub fn columns(db: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT name FROM pragma_table_info(?1)")?
        .query_map([table], |row| row.get(0))?
        .collect()
}

/// Whether an error is SQLite stopping the read at a limit (too long, too
/// big), not a damaged file.
pub fn hit_a_limit(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::OperationInterrupted | rusqlite::ErrorCode::TooBig)
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn made(dir: &Path, wal: bool) -> std::path::PathBuf {
        let path = dir.join("made.db");
        let db = Connection::open(&path).unwrap();
        if wal {
            db.pragma_update(None, "journal_mode", "wal").unwrap();
        }
        db.execute_batch(
            "CREATE TABLE monitor (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO monitor (name) VALUES ('a'), ('b');
             CREATE VIEW looks AS SELECT * FROM monitor;",
        )
        .unwrap();
        drop(db);
        path
    }

    #[test]
    fn a_write_ahead_file_opens_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path(), true);
        let db = open_upload(&path, 2048, Duration::from_secs(5)).unwrap();
        let count: i64 = db
            .query_row("SELECT count(*) FROM monitor", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 2);
        assert!(db.execute("DELETE FROM monitor", []).is_err());
        assert_eq!(ordinary_table(&db, "monitor").unwrap(), Some(true));
        assert_eq!(ordinary_table(&db, "looks").unwrap(), Some(false));
        assert_eq!(ordinary_table(&db, "nothing").unwrap(), None);
        // Nothing was made beside it.
        let beside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(beside.len(), 1);
    }

    #[test]
    fn views_and_long_values_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = made(dir.path(), false);
        let db = open_upload(&path, 2048, Duration::from_secs(5)).unwrap();
        assert!(
            db.query_row("SELECT count(*) FROM looks", [], |row| row.get::<_, i64>(0))
                .is_err()
        );
        assert!(
            db.query_row("SELECT zeroblob(4096)", [], |row| row.get::<_, Vec<u8>>(0))
                .is_err()
        );
    }

    #[test]
    fn not_a_database_is_said_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.db");
        std::fs::write(&path, b"{\"monitorList\": []}").unwrap();
        assert!(matches!(
            open_upload(&path, 2048, Duration::from_secs(5)),
            Err(OpenError::NotADatabase)
        ));
    }

    #[test]
    fn odd_paths_are_escaped() {
        assert_eq!(uri_path(Path::new("/a b/c?d#e%")), "/a%20b/c%3Fd%23e%25");
    }
}
