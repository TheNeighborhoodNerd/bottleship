//! Heartbeats (step 49e, `f138`): for jobs Bottleship can't watch itself.
//!
//! A backup on another machine, a timed task or a script asks its own secret
//! address, `/heartbeat/<secret>`, each time it runs (`curl -fsS -m 10
//! https://…/heartbeat/hb_…`). When none comes within `every_seconds` and
//! `grace_seconds` of the last one (or of being made), the heartbeat is late:
//! one `heartbeat_late` alert, until a ping clears it with `heartbeat_back`.
//!
//! The secret is shown once, when it is made; only its SHA-256 is kept, as for
//! program tokens. A ping answers `204 No Content`, never `200`, so the
//! address (with its secret) is never counted on the visits page. A secret
//! can do one thing: say the job ran.

use rusqlite::{Connection, OptionalExtension};
use sha2::Digest;

use crate::events::{self, EventKind};

/// How a heartbeat's secret starts, so one is easy to recognise (and to
/// find if it leaks into a file).
pub const PREFIX: &str = "hb_";
/// The address a job asks; `{secret}` is the secret.
pub const PATH: &str = "/heartbeat/{secret}";
/// Shortest and longest wait between runs: a minute to 31 days.
pub const EVERY_RANGE: std::ops::RangeInclusive<i64> = 60..=31 * 24 * 60 * 60;
/// The most extra time before a late job counts as late: a day.
pub const MOST_GRACE: i64 = 24 * 60 * 60;
/// The longest name.
pub const MOST_NAME_CHARS: usize = 100;
/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "heartbeat";
/// The most heartbeats one Bottleship keeps.
pub const MOST: i64 = 200;

/// One heartbeat, as the admin's list shows it (never its secret).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heartbeat {
    pub id: i64,
    pub name: String,
    pub every_seconds: i64,
    pub grace_seconds: i64,
    pub made_at: i64,
    pub last_ping_at: Option<i64>,
    pub late: bool,
}

/// Why a heartbeat couldn't be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Name,
    Every,
    Grace,
    NameTaken,
    TooMany,
    NoRandom,
}

fn hash(secret: &str) -> Vec<u8> {
    sha2::Sha256::digest(secret.as_bytes()).to_vec()
}

/// Makes a heartbeat and gives its secret, shown once.
pub fn make(
    db: &Connection,
    name: &str,
    every_seconds: i64,
    grace_seconds: i64,
    now: i64,
) -> rusqlite::Result<Result<String, Refused>> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MOST_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Ok(Err(Refused::Name));
    }
    if !EVERY_RANGE.contains(&every_seconds) {
        return Ok(Err(Refused::Every));
    }
    if !(0..=MOST_GRACE).contains(&grace_seconds) {
        return Ok(Err(Refused::Grace));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM heartbeats", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM heartbeats WHERE name = ?1)",
        [name],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Refused::NameTaken));
    }
    let Ok(bytes) = crate::auth::random_bytes::<32>() else {
        return Ok(Err(Refused::NoRandom));
    };
    let secret = {
        use base64::Engine;
        [
            PREFIX,
            &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
        ]
        .concat()
    };
    db.execute(
        "INSERT INTO heartbeats (name, secret_hash, every_seconds, grace_seconds, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (name, hash(&secret), every_seconds, grace_seconds, now),
    )?;
    Ok(Ok(secret))
}

/// Whether `secret` has the shape of a heartbeat's: checked before any
/// database work, so a flood of made-up addresses never takes a write lock
/// (audit 2026-11-30, #390).
pub fn looks_like_secret(secret: &str) -> bool {
    secret.starts_with(PREFIX) && secret.len() <= 100
}

/// Whether a heartbeat has this secret. Only reads, so the address of a
/// job that doesn't exist never takes the write connection (a flood of
/// made-up secrets of the right shape would otherwise queue behind real
/// writes). The handler asks this first and pings only on `true`.
pub fn exists(db: &Connection, secret: &str) -> rusqlite::Result<bool> {
    if !looks_like_secret(secret) {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM heartbeats WHERE secret_hash = ?1)",
        [hash(secret)],
        |row| row.get(0),
    )
}

/// A ping: the job with this secret ran. `false` for a secret no heartbeat
/// has. A late heartbeat comes back (one `heartbeat_back`).
pub fn ping(db: &Connection, secret: &str, now: i64) -> rusqlite::Result<bool> {
    if !looks_like_secret(secret) {
        return Ok(false);
    }
    let found: Option<(i64, String, bool)> = db
        .query_row(
            "SELECT id, name, late FROM heartbeats WHERE secret_hash = ?1",
            [hash(secret)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? == 1)),
        )
        .optional()?;
    let Some((id, name, was_late)) = found else {
        return Ok(false);
    };
    db.execute(
        "UPDATE heartbeats SET last_ping_at = ?2, late = 0 WHERE id = ?1",
        (id, now),
    )?;
    if was_late {
        events::record(db, EventKind::HeartbeatBack, &name, now)?;
    }
    Ok(true)
}

/// Marks every heartbeat that is overdue as late, with one `heartbeat_late`
/// each. Run every minute with the uptime checks.
pub fn check(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let late: Vec<String> = db
        .prepare(
            "UPDATE heartbeats SET late = 1
             WHERE late = 0
               AND coalesce(last_ping_at, made_at) + every_seconds + grace_seconds < ?1
             RETURNING name",
        )?
        .query_map([now], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for name in late {
        events::record(db, EventKind::HeartbeatLate, &name, now)?;
    }
    Ok(())
}

/// Every heartbeat, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<Heartbeat>> {
    db.prepare(
        "SELECT id, name, every_seconds, grace_seconds, made_at, last_ping_at, late
         FROM heartbeats ORDER BY name",
    )?
    .query_map([], |row| {
        Ok(Heartbeat {
            id: row.get(0)?,
            name: row.get(1)?,
            every_seconds: row.get(2)?,
            grace_seconds: row.get(3)?,
            made_at: row.get(4)?,
            last_ping_at: row.get(5)?,
            late: row.get::<_, i64>(6)? == 1,
        })
    })?
    .collect()
}

/// Removes one; its secret stops working. The name, if it was there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "DELETE FROM heartbeats WHERE id = ?1 RETURNING name",
        [id],
        |row| row.get(0),
    )
    .optional()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn outbox(db: &Connection) -> Vec<(String, String)> {
        db.prepare("SELECT kind, subject FROM event_outbox ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_made_up_secret_is_answered_by_a_read_and_never_needs_a_write() {
        let db = db();
        let secret = make(&db, "Nightly backup", 3600, 600, 1_000)
            .unwrap()
            .unwrap();
        // A connection that refuses every write: `exists` still answers.
        db.execute_batch("PRAGMA query_only = ON").unwrap();
        assert!(exists(&db, &secret).unwrap());
        let made_up = format!("{PREFIX}{}", "A".repeat(43));
        assert!(!exists(&db, &made_up).unwrap());
        assert!(!exists(&db, "nonsense").unwrap());
        // And the ping itself is a write, which the same connection refuses.
        assert!(ping(&db, &secret, 2_000).is_err());
    }

    #[test]
    fn a_job_that_stops_pinging_is_late_once_and_back_on_its_next_ping() {
        let db = db();
        let secret = make(&db, "Nightly backup", 3600, 600, 1_000)
            .unwrap()
            .unwrap();
        assert!(secret.starts_with(PREFIX));
        // On time, then just inside its grace: nothing.
        check(&db, 1_000 + 3600 + 600).unwrap();
        assert!(outbox(&db).is_empty());
        // Past it: late, once.
        check(&db, 1_000 + 3600 + 601).unwrap();
        check(&db, 1_000 + 9000).unwrap();
        assert_eq!(
            outbox(&db),
            [("heartbeat_late".to_string(), "Nightly backup".to_string())]
        );
        assert!(list(&db).unwrap()[0].late);
        // The job runs again: back, and its clock starts over.
        assert!(ping(&db, &secret, 10_000).unwrap());
        assert_eq!(
            outbox(&db)[1],
            ("heartbeat_back".into(), "Nightly backup".into())
        );
        let beat = &list(&db).unwrap()[0];
        assert!(!beat.late);
        assert_eq!(beat.last_ping_at, Some(10_000));
        check(&db, 10_000 + 4200).unwrap();
        assert_eq!(outbox(&db).len(), 2);
        // A ping on time says nothing.
        assert!(ping(&db, &secret, 10_100).unwrap());
        assert_eq!(outbox(&db).len(), 2);
    }

    #[test]
    fn only_the_right_secret_counts_and_only_its_hash_is_kept() {
        let db = db();
        let secret = make(&db, "Offsite copy", 86_400, 0, 0).unwrap().unwrap();
        for wrong in ["", "hb_", "hb_nope", "bst_x", &secret[..secret.len() - 1]] {
            assert!(!ping(&db, wrong, 5).unwrap(), "{wrong:?}");
        }
        let kept: Vec<u8> = db
            .query_row("SELECT secret_hash FROM heartbeats", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, hash(&secret));
        assert!(
            !kept
                .windows(8)
                .any(|w| secret.as_bytes().windows(8).any(|s| s == w))
        );
        // Removed: its secret stops working.
        let id = list(&db).unwrap()[0].id;
        assert_eq!(remove(&db, id).unwrap().as_deref(), Some("Offsite copy"));
        assert!(!ping(&db, &secret, 6).unwrap());
    }

    #[test]
    fn odd_heartbeats_are_refused() {
        let db = db();
        assert_eq!(make(&db, " ", 3600, 0, 0).unwrap(), Err(Refused::Name));
        assert_eq!(make(&db, "a\nb", 3600, 0, 0).unwrap(), Err(Refused::Name));
        assert_eq!(
            make(&db, &"x".repeat(101), 3600, 0, 0).unwrap(),
            Err(Refused::Name)
        );
        assert_eq!(make(&db, "Job", 59, 0, 0).unwrap(), Err(Refused::Every));
        assert_eq!(make(&db, "Job", 3600, -1, 0).unwrap(), Err(Refused::Grace));
        assert_eq!(
            make(&db, "Job", 3600, MOST_GRACE + 1, 0).unwrap(),
            Err(Refused::Grace)
        );
        make(&db, "Job", 3600, 0, 0).unwrap().unwrap();
        assert_eq!(
            make(&db, "Job", 3600, 0, 0).unwrap(),
            Err(Refused::NameTaken)
        );
        let secrets: std::collections::HashSet<String> = (0..20)
            .map(|n| make(&db, &format!("Job {n}"), 3600, 0, 0).unwrap().unwrap())
            .collect();
        assert_eq!(secrets.len(), 20, "every secret is new");
    }
}
