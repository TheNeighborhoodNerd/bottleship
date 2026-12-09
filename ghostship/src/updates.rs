//! The count of waiting package updates, from a small file the host's timer
//! writes (`GHOSTSHIP_UPDATES_FILE`): `{"at": <seconds>, "count": 12,
//! "security": 3}`. Ghostship never runs the package manager. Read the way
//! the drive file is: a regular file, small, and only while fresh.

use std::path::Path;

use ghostship_proto::Updates;
use serde_json::Value;

/// The host's timer runs daily; an older file is not believed.
const FRESH_SECONDS: i64 = 3 * 24 * 60 * 60;
const MAX_FILE_BYTES: u64 = 4096;

/// What the file says, or nothing (missing, stale, too big, wrong shape).
pub fn read(path: &Path, now: i64) -> Option<Updates> {
    let contents = crate::drives::read_file(path)?;
    parse(&contents, now)
}

/// Reads the file's contents. Public for tests.
pub fn parse(contents: &[u8], now: i64) -> Option<Updates> {
    if contents.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    let file: Value = serde_json::from_slice(contents).ok()?;
    let at = file.get("at")?.as_i64()?;
    if !(now.saturating_sub(FRESH_SECONDS)..=now.saturating_add(300)).contains(&at) {
        return None;
    }
    let number =
        |name: &str| -> Option<u32> { u32::try_from(file.get(name)?.as_u64()?.min(100_000)).ok() };
    let count = number("count")?;
    // Security updates are some of all of them.
    let security = number("security").unwrap_or(0).min(count);
    Some(Updates { count, security })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_fresh_small_file_gives_the_counts_and_anything_else_gives_none() {
        let now = 1_000_000;
        let good = format!(r#"{{"at": {now}, "count": 12, "security": 3}}"#);
        assert_eq!(
            parse(good.as_bytes(), now),
            Some(Updates {
                count: 12,
                security: 3
            })
        );
        // Security can't be more than the whole; a missing one is none.
        let odd = format!(r#"{{"at": {now}, "count": 2, "security": 9}}"#);
        assert_eq!(parse(odd.as_bytes(), now).unwrap().security, 2);
        let none = format!(r#"{{"at": {now}, "count": 5}}"#);
        assert_eq!(parse(none.as_bytes(), now).unwrap().security, 0);
        let stale = format!(r#"{{"at": {}, "count": 5}}"#, now - 4 * 24 * 3600);
        assert_eq!(parse(stale.as_bytes(), now), None);
        assert_eq!(parse(b"nonsense", now), None);
        assert_eq!(parse(&vec![b' '; 5000], now), None);
    }
}
