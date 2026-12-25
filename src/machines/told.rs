//! What a host's readings are worth telling once (0.0.6): it started again,
//! and security updates are waiting. Trouble that begins and ends is in
//! [`super::conditions`].

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension};

use super::{conditions, words};
use crate::events::EventKind;

/// A host's security updates are told at most this often.
const SECURITY_EVERY: i64 = 7 * 24 * 60 * 60;
/// A start further back than this isn't news.
const START_NEWS: i64 = 24 * 60 * 60;
/// How far two readings of the same start may lie apart: a reading takes a
/// moment to arrive.
const SLACK: i64 = 120;
/// A computer has the right time this long after it started.
const CLOCK_SET: i64 = 10 * 60;
/// What [`due`] keeps a host's security updates under.
const SECURITY: &str = "security_updates";

/// The last reading kept of a host: when it came, and how long the host had
/// been running then.
pub(super) fn last_reading(db: &Connection, machine: &str) -> rusqlite::Result<Option<(i64, i64)>> {
    db.query_row(
        "SELECT at, uptime FROM machine_stats WHERE machine_id = ?1 ORDER BY at DESC LIMIT 1",
        [machine],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// When the host started, if that was since the reading before. A host that
/// doesn't say how long it has been running (0) is never said to have
/// restarted.
fn restarted(before: (i64, i64), uptime: i64, now: i64) -> Option<i64> {
    let (last, was_up) = before;
    if uptime <= 0 || was_up <= 0 || uptime > START_NEWS {
        return None;
    }
    let (start, start_before) = (now - uptime, last - was_up);
    // Still up since that start: the clock was set in between. A computer
    // without a clock of its own starts with an old time, and Bottleship may
    // run on it.
    if was_up < CLOCK_SET && uptime > was_up {
        return None;
    }
    // Later than the start known, and not before the last reading: a reading
    // that was held up on its way shows a later start too.
    (start > start_before + SLACK && start >= last - SLACK / 2).then_some(start)
}

/// Tells that a host restarted, when its new reading says so. `before`: its
/// reading before this one ([`last_reading`]).
pub(super) fn tell_restart(
    db: &Connection,
    machine: &str,
    before: Option<(i64, i64)>,
    uptime: i64,
    now: i64,
) -> rusqlite::Result<()> {
    let Some(before) = before else {
        return Ok(());
    };
    let Some(start) = restarted(before, uptime, now) else {
        return Ok(());
    };
    let name = super::machine_name(db, machine)?;
    let zone = crate::uptime::maintenance::site_zone(db)?;
    let said = words::host_restarted(
        &name,
        &crate::web::clock::time_of_day(start, &zone),
        before.1,
    );
    conditions::alert(db, machine, &name, EventKind::HostRestarted, &said, now)?;
    Ok(())
}

/// Whether something about a host may be told now: not when it was told
/// within `every` seconds. What was told is then kept with [`note`].
pub(super) fn due(
    db: &Connection,
    machine: &str,
    what: &str,
    every: i64,
    now: i64,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM machine_told WHERE machine = ?1 AND what = ?2 AND at > ?3)",
        (machine, short(what), now - every),
        |row| row.get(0),
    )
}

/// Notes that something about a host was told, and which version of it.
pub(super) fn note(
    db: &Connection,
    machine: &str,
    what: &str,
    version: Option<&str>,
    now: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO machine_told (machine, what, at, version) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (machine, what) DO UPDATE
            SET at = excluded.at, version = COALESCE(excluded.version, version)",
        (machine, short(what), now, version.map(short)),
    )?;
    Ok(())
}

/// Something about a host is over: it is news again when it comes back.
pub(super) fn forget(db: &Connection, machine: &str, what: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM machine_told WHERE machine = ?1 AND what = ?2",
        (machine, short(what)),
    )?;
    Ok(())
}

/// What something is kept under: no longer than the table takes.
fn short(what: &str) -> String {
    what.chars().take(80).collect()
}

/// The app updates told of a host, as a whole, and each one's prefix.
const APPS: &str = "app_updates";
const APP: &str = "app:";
/// They are told at most once a day; a little under, as the daily report
/// doesn't come to the second.
const APPS_EVERY: i64 = 20 * 60 * 60;

/// A container with a newer image: its name, and which image that is, when
/// its host says.
pub(super) type Newer = (String, Option<String>);

/// Tells which containers have a newer image waiting that wasn't told yet,
/// at most once a day for each host. The report is Ghostship's own daily one:
/// nothing more is asked of any registry for this. `unknown`: those whose
/// registry didn't answer this time, which keep what was told of them.
pub(super) fn tell_app_updates(
    db: &Connection,
    machine: &str,
    newer: &[Newer],
    unknown: &[String],
    now: i64,
) -> rusqlite::Result<()> {
    if !crate::alerts::wanted(db, EventKind::AppUpdates)? {
        return Ok(());
    }
    let key = |name: &str| short(&[APP, name].concat());
    let known: HashMap<String, Option<String>> = db
        .prepare(
            "SELECT what, version FROM machine_told WHERE machine = ?1 AND substr(what, 1, 4) = ?2",
        )?
        .query_map((machine, APP), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    // Updated since: news again next time.
    let still: HashSet<String> = newer
        .iter()
        .map(|(name, _)| name)
        .chain(unknown)
        .map(|name| key(name))
        .collect();
    for gone in known.keys().filter(|what| !still.contains(*what)) {
        forget(db, machine, gone)?;
    }
    let fresh: Vec<&str> = newer
        .iter()
        .filter(|(name, version)| match (known.get(&key(name)), version) {
            (None, _) => true,
            // Another one than was told. One of the two unknown: the same.
            (Some(Some(told)), Some(version)) => *told != short(version),
            _ => false,
        })
        .map(|(name, _)| name.as_str())
        .collect();
    if fresh.is_empty() || !due(db, machine, APPS, APPS_EVERY, now)? {
        return Ok(());
    }
    let name = super::machine_name(db, machine)?;
    let said = words::app_updates(&name, &fresh);
    if conditions::alert(db, machine, &name, EventKind::AppUpdates, &said, now)? {
        note(db, machine, APPS, None, now)?;
        for (name, version) in newer {
            note(db, machine, &key(name), version.as_deref(), now)?;
        }
    }
    Ok(())
}

/// Tells that security updates are waiting on a host, at most once a week.
pub(super) fn tell_security(
    db: &Connection,
    machine: &str,
    updates: Option<ghostship_proto::Updates>,
    now: i64,
) -> rusqlite::Result<()> {
    let Some(updates) = updates.filter(|updates| updates.security > 0) else {
        return Ok(());
    };
    if !due(db, machine, SECURITY, SECURITY_EVERY, now)? {
        return Ok(());
    }
    let name = super::machine_name(db, machine)?;
    let count = updates.count.max(updates.security);
    let said = words::security_updates(&name, count, updates.security);
    if conditions::alert(db, machine, &name, EventKind::SecurityUpdates, &said, now)? {
        note(db, machine, SECURITY, None, now)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const DAY: i64 = 24 * 60 * 60;

    fn db() -> (Connection, String) {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let (id, _) = super::super::add(&db, "storage-box", 0).unwrap().unwrap();
        (db, id)
    }

    fn told(db: &Connection) -> Vec<(String, String)> {
        db.prepare("SELECT kind, subject FROM event_outbox ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_start_since_the_last_reading_is_a_restart() {
        let now = 100 * DAY;
        // Up 41 days a minute ago, up 30 seconds now.
        assert_eq!(restarted((now - 60, 41 * DAY), 30, now), Some(now - 30));
        // Off for a day after twenty minutes up: up longer than before.
        assert_eq!(
            restarted((now - DAY, 1200), 1800, now),
            Some(now - 1800),
            "however long it was off"
        );
        // Its clock was set two hours on, half a minute after the start.
        assert_eq!(restarted((now - 7200, 30), 90, now), None);
        // Still the same start, also when the reading was held up a while.
        assert_eq!(restarted((now - 60, 600), 660, now), None);
        assert_eq!(restarted((now - 60, 40_000), 39_500, now), None);
        // A start long past, and a host that doesn't say.
        assert_eq!(restarted((now - 3 * DAY, 300), 2 * DAY, now), None);
        assert_eq!(restarted((now - 60, 0), 30, now), None);
        assert_eq!(restarted((now - 60, 300), 0, now), None);
    }

    #[test]
    fn a_restart_is_told_with_its_time_and_how_long_it_ran() {
        let (db, id) = db();
        // 03:12 in UTC, the zone until one is chosen.
        let start = 200 * DAY + 3 * 3600 + 12 * 60;
        tell_restart(&db, &id, None, 60, start + 60).unwrap();
        assert!(told(&db).is_empty(), "the first reading is no news");
        tell_restart(&db, &id, Some((start - 90, 41 * DAY + 100)), 60, start + 60).unwrap();
        assert_eq!(
            told(&db),
            vec![(
                "host_restarted".to_string(),
                "storage-box restarted at 03:12. It had been running for 41 days.".to_string()
            )]
        );
    }

    #[test]
    fn app_updates_are_told_once_each_and_once_a_day() {
        let (db, id) = db();
        let names = |all: &[&str]| -> Vec<Newer> {
            all.iter()
                .map(|one| match one.split_once('@') {
                    Some((name, version)) => (name.to_string(), Some(version.to_string())),
                    None => ((*one).to_string(), None),
                })
                .collect()
        };
        tell_app_updates(&db, &id, &names(&["sonarr"]), &[], 10).unwrap();
        assert!(told(&db).is_empty(), "no place takes it");
        crate::alerts::test_place(&db, "app_updates");
        for (newer, at) in [
            (names(&["jellyfin", "sonarr"]), DAY),
            // The same two the next day, and one more within the day.
            (names(&["jellyfin", "sonarr"]), 2 * DAY),
            (names(&["jellyfin", "sonarr", "radarr"]), 3 * DAY),
            (
                names(&["jellyfin", "sonarr", "radarr", "lidarr"]),
                3 * DAY + 600,
            ),
            // Sonarr was updated; a day later there is a newer one again.
            (names(&["jellyfin", "radarr"]), 4 * DAY),
            (names(&["jellyfin", "radarr", "sonarr@one"]), 5 * DAY),
        ] {
            tell_app_updates(&db, &id, &newer, &[], at).unwrap();
        }
        // A registry that didn't answer once doesn't make it news again.
        let unknown = ["sonarr".to_string()];
        tell_app_updates(&db, &id, &[], &unknown, 6 * DAY).unwrap();
        tell_app_updates(&db, &id, &names(&["sonarr@one"]), &[], 7 * DAY).unwrap();
        // Not updated, and a newer one still: that is news.
        tell_app_updates(&db, &id, &names(&["sonarr@two"]), &[], 8 * DAY).unwrap();
        tell_app_updates(&db, &id, &names(&["sonarr"]), &[], 9 * DAY).unwrap();
        let said: Vec<String> = told(&db).into_iter().map(|(_, said)| said).collect();
        assert_eq!(
            said,
            [
                "storage-box: newer versions of jellyfin and sonarr.",
                "storage-box: a newer version of radarr.",
                "storage-box: a newer version of sonarr.",
                "storage-box: a newer version of sonarr.",
            ]
        );
    }

    #[test]
    fn what_the_hourly_limit_left_out_is_told_later() {
        let (db, id) = db();
        crate::alerts::test_place(&db, "app_updates");
        let now = 50 * DAY;
        for _ in 0..conditions::alerts_per_hour() {
            conditions::alert(&db, &id, "storage-box", EventKind::MachineWarning, "x", now)
                .unwrap();
        }
        let kinds = || -> Vec<String> {
            told(&db)
                .into_iter()
                .map(|(kind, _)| kind)
                .filter(|kind| kind != "machine_warning")
                .collect()
        };
        let waiting = Some(ghostship_proto::Updates {
            count: 1,
            security: 1,
        });
        let newer = [("sonarr".to_string(), None)];
        tell_security(&db, &id, waiting, now + 60).unwrap();
        tell_app_updates(&db, &id, &newer, &[], now + 60).unwrap();
        assert!(kinds().is_empty());
        for at in [now + 3700, now + 3800] {
            tell_security(&db, &id, waiting, at).unwrap();
            tell_app_updates(&db, &id, &newer, &[], at).unwrap();
        }
        assert_eq!(kinds(), ["security_updates", "app_updates"]);
    }

    #[test]
    fn security_updates_are_told_once_a_week() {
        let (db, id) = db();
        let waiting = |count, security| Some(ghostship_proto::Updates { count, security });
        tell_security(&db, &id, None, 1000).unwrap();
        tell_security(&db, &id, waiting(12, 0), 1000).unwrap();
        assert!(told(&db).is_empty());
        for at in [2000, 2060, 2000 + 6 * DAY] {
            tell_security(&db, &id, waiting(12, 3), at).unwrap();
        }
        assert_eq!(
            told(&db),
            vec![(
                "security_updates".to_string(),
                "storage-box has 12 system updates waiting, 3 of them for security.".to_string()
            )]
        );
        tell_security(&db, &id, waiting(1, 1), 2000 + 7 * DAY).unwrap();
        assert_eq!(
            told(&db)[1].1,
            "storage-box has 1 system update waiting, for security."
        );
    }
}
