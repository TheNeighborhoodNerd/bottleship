//! An app that answers much slower than usual (0.0.6): every check of the
//! last ten minutes took much longer than its week's middle one. Looked for
//! only while a place takes the alert.

use rusqlite::Connection;

use crate::events::EventKind;

const MINUTE: i64 = 60;
/// How long it must have been slow, and the fewest checks that say so (a
/// check may run less often than every minute).
const LASTS: i64 = 10 * MINUTE;
const FEWEST: usize = 3;
/// Slow is this many times the usual, and at least this much more, in
/// milliseconds: 300 ms where 40 is usual is no trouble.
const TIMES: i64 = 3;
const MORE: i64 = 1000;
/// What is usual: the checks up to a week old, the last hour left out, and
/// the fewest needed to know it.
const USUAL_SPAN: i64 = 7 * 24 * 60 * MINUTE;
const NOT_YET: i64 = 60 * MINUTE;
const USUAL_FEWEST: i64 = 100;
/// An app that was told to be slow is news again only after this long.
const AGAIN: i64 = 60 * MINUTE;

/// The answer times of the newest checks that cover ten minutes, when every
/// one was answered: the quickest and the middle one.
fn lately(db: &Connection, address: &str, now: i64) -> rusqlite::Result<Option<(i64, i64)>> {
    let mut statement = db.prepare(
        "SELECT at, up, ms FROM uptime_checks WHERE address = ?1 AND at <= ?2
          ORDER BY at DESC LIMIT 60",
    )?;
    let mut rows = statement.query((address, now))?;
    let mut times: Vec<i64> = Vec::new();
    while let Some(row) = rows.next()? {
        let (at, up, ms): (i64, bool, Option<i64>) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let Some(ms) = ms.filter(|_| up) else {
            return Ok(None);
        };
        times.push(ms);
        // A little under ten minutes: rounds are not to the second.
        if times.len() >= FEWEST && at <= now - LASTS + MINUTE {
            times.sort_unstable();
            return Ok(times
                .first()
                .copied()
                .zip(times.get(times.len() / 2).copied()));
        }
    }
    Ok(None)
}

/// The middle answer time of the week before the last hour.
fn usual(db: &Connection, address: &str, now: i64) -> rusqlite::Result<Option<i64>> {
    let (from, to) = (now - USUAL_SPAN, now - NOT_YET);
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM uptime_checks
          WHERE address = ?1 AND at > ?2 AND at <= ?3 AND up = 1 AND ms IS NOT NULL",
        (address, from, to),
        |row| row.get(0),
    )?;
    if count < USUAL_FEWEST {
        return Ok(None);
    }
    db.query_row(
        "SELECT ms FROM uptime_checks
          WHERE address = ?1 AND at > ?2 AND at <= ?3 AND up = 1 AND ms IS NOT NULL
          ORDER BY ms LIMIT 1 OFFSET ?4",
        (address, from, to, count / 2),
        |row| row.get(0),
    )
    .map(Some)
}

/// "4.2 seconds", "0.3": seconds with one decimal.
fn seconds(ms: i64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let seconds = ms as f64 / 1000.0;
    format!("{seconds:.1}")
}

/// "Nextcloud takes 4.2 seconds to answer. It is usually 0.3.": the whole
/// message.
fn said(name: &str, takes: i64, usual: i64) -> String {
    let name: String = name.chars().take(120).collect();
    // Under 0.05 of a second would read as "usually 0.0".
    let usual = if usual < 50 {
        "under 0.1".to_string()
    } else {
        seconds(usual)
    };
    format!(
        "{name} takes {} seconds to answer. It is usually {usual}.",
        seconds(takes)
    )
}

/// Tells the apps that have been slow for ten minutes, once until they
/// answer as usual again. Called after each round of checks.
pub fn look(db: &Connection, now: i64) -> rusqlite::Result<()> {
    if !crate::alerts::wanted(db, EventKind::AppSlow)? {
        return Ok(());
    }
    let away = super::maintenance::active_addresses(db, now)?;
    let monitors: Vec<(String, String, Option<i64>)> = db
        .prepare(
            "SELECT address, name, slow_at FROM monitors
              WHERE skip = 0 AND up = 1 AND upside_down = 0 AND checked_at > ?1",
        )?
        .query_map([now - 2 * LASTS], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (address, name, slow_at) in monitors {
        if away.contains(&address) {
            continue;
        }
        let Some((quickest, middle)) = lately(db, &address, now)? else {
            continue;
        };
        // The week is only read for an app that takes a second or more.
        let slow = if quickest > MORE {
            usual(db, &address, now)?
                .filter(|usual| quickest >= usual * TIMES && quickest >= usual + MORE)
        } else {
            None
        };
        match (slow, slow_at) {
            (Some(usual), None) => {
                db.execute(
                    "UPDATE monitors SET slow_at = ?2 WHERE address = ?1",
                    (&address, now),
                )?;
                crate::events::record_for(
                    db,
                    EventKind::AppSlow,
                    &said(&name, middle, usual),
                    Some(&address),
                    now,
                )?;
            }
            (None, Some(at)) if now - at >= AGAIN => {
                db.execute(
                    "UPDATE monitors SET slow_at = NULL WHERE address = ?1",
                    [&address],
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const A: &str = "http://a";
    const NOW: i64 = 1_000_000;

    fn db(kinds: &str) -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        crate::alerts::test_place(&db, kinds);
        db.execute(
            "INSERT INTO monitors (address, name, up, since, checked_at, seen_at)
             VALUES (?1, 'Nextcloud', 1, 1, ?2, ?2)",
            (A, NOW),
        )
        .unwrap();
        // Usually 0.3 seconds, for hours.
        for n in 0..200 {
            check(&db, NOW - 2 * 3600 - n * 60, Some(300));
        }
        db
    }

    fn check(db: &Connection, at: i64, ms: Option<i64>) {
        db.execute(
            "INSERT INTO uptime_checks (address, at, up, ms) VALUES (?1, ?2, ?3, ?4)",
            (A, at, ms.is_some(), ms),
        )
        .unwrap();
    }

    fn told(db: &Connection) -> Vec<String> {
        db.prepare("SELECT subject FROM event_outbox WHERE kind = 'app_slow'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn an_app_slow_for_ten_minutes_is_told_once() {
        let db = db("app_slow");
        for n in 0..5 {
            check(&db, NOW - n * 60, Some(4200));
        }
        look(&db, NOW).unwrap();
        assert!(told(&db).is_empty(), "five minutes");
        for n in 5..12 {
            check(&db, NOW - n * 60, Some(4200));
        }
        look(&db, NOW).unwrap();
        look(&db, NOW).unwrap();
        assert_eq!(
            told(&db),
            ["Nextcloud takes 4.2 seconds to answer. It is usually 0.3."]
        );
    }

    #[test]
    fn one_quick_answer_or_nobody_listening_tells_nothing() {
        let db = db("app_slow");
        for n in 0..12 {
            check(&db, NOW - n * 60, Some(if n == 4 { 310 } else { 4200 }));
        }
        look(&db, NOW).unwrap();
        assert!(told(&db).is_empty());

        let db = self::db("app_down");
        for n in 0..12 {
            check(&db, NOW - n * 60, Some(4200));
        }
        look(&db, NOW).unwrap();
        assert!(told(&db).is_empty());
    }
}
