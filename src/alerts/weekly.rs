//! "Your week" (0.0.6): one message on Sunday morning with what happened, for
//! the places that take it.

use std::time::Duration;

use jiff::civil::Weekday;
use rusqlite::{Connection, OptionalExtension};

use crate::db::Db;
use crate::events::EventKind;

/// The settings row with the day the last one was sent.
const TOLD: &str = "weekly_told";
const LOOK: Duration = Duration::from_secs(5 * 60);
/// Between these hours of the site's zone. Later that day it is no longer
/// sent: ticking it on a Sunday evening doesn't bring one at once.
const FROM: i8 = 9;
const UNTIL: i8 = 12;
const DAY: i64 = 24 * 60 * 60;
const WEEK: i64 = 7 * DAY;

/// Notes how a scheduled backup went, and forgets those older than the week.
pub(crate) fn note_backup(db: &Connection, ok: bool, now: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM backup_runs WHERE at < ?1", [now - WEEK - DAY])?;
    db.execute(
        "INSERT OR REPLACE INTO backup_runs (at, ok) VALUES (?1, ?2)",
        (now, ok),
    )?;
    Ok(())
}

/// "2 apps", "1 new device".
fn count(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The apps that didn't answer twice in a row this week (one missed check is
/// no outage, as for the alert), and the most checks one of them missed.
fn apps_down(db: &Connection, now: i64) -> rusqlite::Result<(i64, i64, i64)> {
    db.query_row(
        "WITH looked AS (
             SELECT c.address, c.up,
                    LAG(c.up) OVER (PARTITION BY c.address ORDER BY c.at) AS was
               FROM uptime_checks c JOIN monitors m ON m.address = c.address
              WHERE c.at > ?1 AND m.skip = 0
         ), missed AS (
             SELECT address, SUM(up = 0) AS misses, MAX(up = 0 AND was = 0) AS down
               FROM looked GROUP BY address
         )
         SELECT COUNT(*), COALESCE(SUM(down), 0),
                COALESCE(MAX(CASE WHEN down THEN misses END), 0) FROM missed",
        [now - WEEK],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
}

/// What the week was, in one line: "2 apps were briefly down, every backup
/// ran, 1 new device, fullest disk 78%." Only what Bottleship knows.
fn said(db: &Connection, now: i64) -> rusqlite::Result<String> {
    let mut parts: Vec<String> = Vec::new();
    let (apps, down, most) = apps_down(db, now)?;
    if apps > 0 {
        parts.push(match down {
            0 => "no app was down".to_string(),
            n => {
                let briefly = if most <= 60 { " briefly" } else { "" };
                let was = if n == 1 { "was" } else { "were" };
                format!("{} {was}{briefly} down", count(n, "app", "apps"))
            }
        });
    }
    let (runs, failed): (i64, i64) = db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(ok = 0), 0) FROM backup_runs WHERE at > ?1",
        [now - WEEK],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    match (runs, failed) {
        (0, _) => {}
        // Seven a week, give or take the hour they run at.
        (6.., 0) => parts.push("every backup ran".to_string()),
        (n, 0) => parts.push(format!("{} ran", count(n, "backup", "backups"))),
        (_, n) => parts.push(format!("{} failed", count(n, "backup", "backups"))),
    }
    // A source's first look finds the whole household: those aren't new.
    let (listed, new): (i64, i64) = db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(first_seen > ?1 AND first_seen NOT IN (
                    SELECT first_look FROM network_sources WHERE first_look IS NOT NULL)), 0)
           FROM network_devices",
        [now - WEEK],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if listed > 0 {
        parts.push(match new {
            0 => "no new devices".to_string(),
            n => count(n, "new device", "new devices"),
        });
    }
    let fullest: Option<f64> = db.query_row(
        "SELECT MAX(json_extract(disk.value, '$.used') * 100.0 / json_extract(disk.value, '$.total'))
           FROM machine_stats_hours h, json_each(h.reading, '$.disks') AS disk
          WHERE h.highest = 0 AND h.hour > ?1 AND json_valid(h.reading)
            AND json_extract(disk.value, '$.total') > 0
            AND h.hour = (SELECT MAX(hour) FROM machine_stats_hours
                           WHERE machine_id = h.machine_id AND highest = 0)",
        [now - DAY],
        |row| row.get(0),
    )?;
    if let Some(percent) = fullest {
        parts.push(format!("fullest disk {:.0}%", percent.floor()));
    }
    if parts.is_empty() {
        parts.push("nothing to report".to_string());
    }
    let mut line = parts.join(", ");
    if let Some(first) = line.get(..1).map(str::to_uppercase) {
        line.replace_range(..1, &first);
    }
    line.push('.');
    Ok(line)
}

/// Sends it when it is Sunday morning and it wasn't sent yet.
fn look(db: &Connection, now: i64) -> rusqlite::Result<()> {
    if !super::wanted(db, EventKind::WeeklySummary)? {
        return Ok(());
    }
    let zone = crate::uptime::maintenance::site_zone(db)?;
    let Ok(here) = jiff::Timestamp::from_second(now).map(|at| at.to_zoned_datetime(zone)) else {
        return Ok(());
    };
    if here.weekday() != Weekday::Sunday || !(FROM..UNTIL).contains(&here.hour()) {
        return Ok(());
    }
    let today = here.date().to_string();
    let last: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key = ?1", [TOLD], |row| {
            row.get(0)
        })
        .optional()?;
    if last.as_deref() == Some(today.as_str()) {
        return Ok(());
    }
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        (TOLD, &today),
    )?;
    crate::events::record(db, EventKind::WeeklySummary, &said(db, now)?, now)
}

/// Looks for as long as Bottleship runs.
pub async fn keep_telling(db: Db) {
    let mut every = tokio::time::interval(LOOK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let told = db
            .call(|db| {
                let step = db.transaction()?;
                look(&step, crate::web::now())?;
                step.commit()
            })
            .await;
        if let Err(error) = told {
            eprintln!("Bottleship could not write the weekly summary: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Sunday 2026-11-15, 09:30 UTC.
    const SUNDAY: i64 = 1_794_735_000;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn told(db: &Connection) -> Vec<String> {
        db.prepare("SELECT subject FROM event_outbox WHERE kind = 'weekly_summary'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn it_comes_once_on_sunday_morning_to_those_who_take_it() {
        let db = db();
        look(&db, SUNDAY).unwrap();
        assert!(told(&db).is_empty(), "no place takes it");
        super::super::test_place(&db, "weekly_summary");
        look(&db, SUNDAY - DAY).unwrap();
        look(&db, SUNDAY - 2 * 3600).unwrap();
        look(&db, SUNDAY + 6 * 3600).unwrap();
        assert!(told(&db).is_empty(), "Saturday, too early and too late");
        look(&db, SUNDAY).unwrap();
        look(&db, SUNDAY + 600).unwrap();
        assert_eq!(told(&db), ["Nothing to report."]);
        look(&db, SUNDAY + WEEK).unwrap();
        assert_eq!(told(&db).len(), 2);
    }

    #[test]
    fn it_says_what_happened() {
        let db = db();
        for (address, name) in [
            ("http://a", "Jellyfin"),
            ("http://b", "Sonarr"),
            ("http://c", "Pi"),
        ] {
            db.execute(
                "INSERT INTO monitors (address, name, up, since, checked_at, seen_at)
                 VALUES (?1, ?2, 1, 1, ?3, ?3)",
                (address, name, SUNDAY),
            )
            .unwrap();
            for n in 0..20 {
                // Two were down for a while; the third missed one check.
                let up = match name {
                    "Pi" => n != 5,
                    _ => !(5..9).contains(&n),
                };
                db.execute(
                    "INSERT INTO uptime_checks (address, at, up) VALUES (?1, ?2, ?3)",
                    (address, SUNDAY - DAY + n * 60, up),
                )
                .unwrap();
            }
        }
        for day in 0..7 {
            note_backup(&db, true, SUNDAY - day * DAY - 3600).unwrap();
        }
        db.execute_batch(&format!(
            "INSERT INTO network_sources (source, first_look, last_look) VALUES ('connection:1', {0}, {0});
             INSERT INTO network_devices (mac, first_seen, last_seen)
             VALUES ('02:00:00:00:00:01', {0}, {0}), ('02:00:00:00:00:02', {0} + 60, {0} + 60);",
            SUNDAY - 2 * DAY
        ))
        .unwrap();
        let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
        db.execute(
            "INSERT INTO machine_stats_hours (machine_id, hour, highest, reading) VALUES (?1, ?2, 0, ?3)",
            (
                &id,
                SUNDAY - 3600,
                r#"{"disks":[{"name":"a","used":20,"total":100},{"name":"b","used":789,"total":1000}]}"#,
            ),
        )
        .unwrap();
        assert_eq!(
            said(&db, SUNDAY).unwrap(),
            "2 apps were briefly down, every backup ran, 1 new device, fullest disk 78%."
        );
        note_backup(&db, false, SUNDAY - 60).unwrap();
        assert!(said(&db, SUNDAY).unwrap().contains(", 1 backup failed, "));
    }
}
