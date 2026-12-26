//! Maintenance times (#521, task 6). While one is on, the checks it names
//! (by address or by group) are not asked, send no alerts and leave no gap
//! in their uptime: they simply are not counted. A one-off time is a start
//! and an end; a weekly one is chosen days, a clock time and a length in the
//! site's time zone, so it keeps its clock time when the clocks change.
//! When it ends the checks are asked again at the next round, and one that
//! is down then is told as usual.

use std::collections::HashSet;

use jiff::{Span, Timestamp, tz::TimeZone};
use rusqlite::{Connection, OptionalExtension};

/// The most maintenance times.
pub const MOST: i64 = 50;
pub const MOST_NAME_CHARS: usize = 60;
/// The longest weekly time: a week.
pub const MOST_MINUTES: i64 = 7 * 24 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub id: i64,
    pub name: String,
    pub weekly: bool,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    /// Bit 0 is Monday, bit 6 is Sunday.
    pub weekdays: i64,
    pub start_minute: i64,
    pub length_minutes: i64,
}

/// What an admin typed, already read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub weekly: bool,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    pub weekdays: i64,
    pub start_minute: i64,
    pub length_minutes: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NameMissing,
    /// A one-off time that does not end after it starts.
    BadTimes,
    /// A weekly time with no day, or a clock time or length out of range.
    BadWeek,
    /// Nothing chosen to put into maintenance.
    NoTargets,
    TooMany,
}

/// Whether the window is on at `now`.
pub fn is_on(window: &Window, now: i64, zone: &TimeZone) -> bool {
    if !window.weekly {
        return matches!((window.starts_at, window.ends_at), (Some(a), Some(b)) if a <= now && now < b);
    }
    let Ok(here) = Timestamp::from_second(now).map(|at| at.to_zoned_datetime(zone.clone())) else {
        return false;
    };
    let length = window.length_minutes.clamp(0, MOST_MINUTES) * 60;
    let (hour, minute) = (window.start_minute / 60, window.start_minute % 60);
    // A time that began earlier and runs past midnight is still on.
    for back in 0..=(length / 86_400 + 1) {
        let Ok(day) = here.date().checked_sub(Span::new().days(back)) else {
            continue;
        };
        let bit = i64::from(day.weekday().to_monday_zero_offset());
        if window.weekdays >> bit & 1 == 0 {
            continue;
        }
        let Ok(start) = day
            .at(hour as i8, minute as i8, 0, 0)
            .to_zoned_datetime(zone.clone())
        else {
            continue;
        };
        let begins = start.timestamp().as_second();
        if begins <= now && now < begins + length {
            return true;
        }
    }
    false
}

pub fn list(db: &Connection) -> rusqlite::Result<Vec<Window>> {
    db.prepare(
        "SELECT id, name, weekly, starts_at, ends_at, weekdays, start_minute, length_minutes
         FROM check_maintenance ORDER BY name COLLATE NOCASE, id",
    )?
    .query_map([], |row| {
        Ok(Window {
            id: row.get(0)?,
            name: row.get(1)?,
            weekly: row.get::<_, i64>(2)? == 1,
            starts_at: row.get(3)?,
            ends_at: row.get(4)?,
            weekdays: row.get(5)?,
            start_minute: row.get(6)?,
            length_minutes: row.get(7)?,
        })
    })?
    .collect()
}

/// The addresses and groups a window names.
pub fn targets(db: &Connection, id: i64) -> rusqlite::Result<(Vec<String>, Vec<i64>)> {
    let rows: Vec<(Option<String>, Option<i64>)> = db
        .prepare(
            "SELECT address, group_id FROM check_maintenance_targets WHERE maintenance_id = ?1",
        )?
        .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut addresses = Vec::new();
    let mut groups = Vec::new();
    for (address, group) in rows {
        addresses.extend(address);
        groups.extend(group);
    }
    Ok((addresses, groups))
}

pub fn add(
    db: &Connection,
    draft: &Draft,
    addresses: &[String],
    groups: &[i64],
) -> rusqlite::Result<Result<i64, Refused>> {
    let name = draft.name.trim();
    if name.is_empty()
        || name.chars().count() > MOST_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Ok(Err(Refused::NameMissing));
    }
    if draft.weekly {
        let ok = draft.weekdays & 0b111_1111 != 0
            && draft.weekdays >> 7 == 0
            && (0..1440).contains(&draft.start_minute)
            && (1..=MOST_MINUTES).contains(&draft.length_minutes);
        if !ok {
            return Ok(Err(Refused::BadWeek));
        }
    } else if !matches!((draft.starts_at, draft.ends_at), (Some(a), Some(b)) if a < b) {
        return Ok(Err(Refused::BadTimes));
    }
    if addresses.is_empty() && groups.is_empty() {
        return Ok(Err(Refused::NoTargets));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM check_maintenance", [], |row| {
        row.get(0)
    })?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    db.execute(
        "INSERT INTO check_maintenance (name, weekly, starts_at, ends_at, weekdays, start_minute, length_minutes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (
            name,
            i64::from(draft.weekly),
            draft.starts_at.filter(|_| !draft.weekly),
            draft.ends_at.filter(|_| !draft.weekly),
            if draft.weekly { draft.weekdays } else { 0 },
            if draft.weekly { draft.start_minute } else { 0 },
            if draft.weekly { draft.length_minutes } else { 0 },
        ),
    )?;
    let id = db.last_insert_rowid();
    for address in addresses {
        db.execute(
            "INSERT INTO check_maintenance_targets (maintenance_id, address) VALUES (?1, ?2)",
            (id, address),
        )?;
    }
    for group in groups {
        db.execute(
            "INSERT INTO check_maintenance_targets (maintenance_id, group_id) VALUES (?1, ?2)",
            (id, group),
        )?;
    }
    Ok(Ok(id))
}

/// Deletes a maintenance time; its name, if it was there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let name: Option<String> = db
        .query_row(
            "SELECT name FROM check_maintenance WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    if name.is_some() {
        db.execute(
            "DELETE FROM check_maintenance_targets WHERE maintenance_id = ?1",
            [id],
        )?;
        db.execute("DELETE FROM check_maintenance WHERE id = ?1", [id])?;
    }
    Ok(name)
}

/// The site's time zone, as Settings has it.
pub fn site_zone(db: &Connection) -> rusqlite::Result<TimeZone> {
    let name: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key = 'time_zone'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(name
        .and_then(|name| crate::auth::time_zone(&name))
        .unwrap_or(TimeZone::UTC))
}

/// The addresses of every check in maintenance at `now`: named directly or
/// through a group, or through a group its group sits in.
pub fn active_addresses(db: &Connection, now: i64) -> rusqlite::Result<HashSet<String>> {
    let windows = list(db)?;
    if windows.is_empty() {
        return Ok(HashSet::new());
    }
    let zone = site_zone(db)?;
    let mut found = HashSet::new();
    for window in windows.iter().filter(|window| is_on(window, now, &zone)) {
        let (addresses, groups) = targets(db, window.id)?;
        found.extend(addresses);
        // A time said of a group covers the groups inside it.
        for group in super::groups::covered(db, &groups)? {
            let members: Vec<String> = db
                .prepare("SELECT address FROM check_group_members WHERE group_id = ?1")?
                .query_map([group], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            found.extend(members);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn at(text: &str, zone: &TimeZone) -> i64 {
        let civil: jiff::civil::DateTime = text.parse().unwrap();
        civil
            .to_zoned_datetime(zone.clone())
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn weekly(days: i64, start_minute: i64, length: i64) -> Window {
        Window {
            id: 1,
            name: "Backups".into(),
            weekly: true,
            starts_at: None,
            ends_at: None,
            weekdays: days,
            start_minute,
            length_minutes: length,
        }
    }

    #[test]
    fn a_one_off_time_is_on_from_its_start_until_its_end() {
        let zone = TimeZone::UTC;
        let w = Window {
            weekly: false,
            starts_at: Some(1000),
            ends_at: Some(2000),
            ..weekly(0, 0, 0)
        };
        assert!(!is_on(&w, 999, &zone));
        assert!(is_on(&w, 1000, &zone));
        assert!(!is_on(&w, 2000, &zone));
    }

    #[test]
    fn a_weekly_time_runs_past_midnight() {
        let zone = TimeZone::UTC;
        // Saturday (bit 5) 23:00 for two hours: still on Sunday 00:30.
        let w = weekly(1 << 5, 23 * 60, 120);
        assert!(is_on(&w, at("2026-12-05T23:30:00", &zone), &zone));
        assert!(is_on(&w, at("2026-12-06T00:30:00", &zone), &zone));
        assert!(!is_on(&w, at("2026-12-06T01:30:00", &zone), &zone));
        // Not on another day at the same hour.
        assert!(!is_on(&w, at("2026-12-04T23:30:00", &zone), &zone));
    }

    #[test]
    fn a_weekly_time_keeps_its_clock_time_when_the_clocks_change() {
        let zone = TimeZone::get("Europe/Berlin").unwrap();
        // Every day at 03:00 for one hour. 2026-03-29 is the spring change
        // (02:00 jumps to 03:00); 2026-10-25 the autumn one.
        let w = weekly(0b111_1111, 3 * 60, 60);
        for day in [
            "2026-03-28",
            "2026-03-29",
            "2026-03-30",
            "2026-10-25",
            "2026-10-26",
        ] {
            assert!(
                is_on(&w, at(&format!("{day}T03:30:00"), &zone), &zone),
                "{day}"
            );
            assert!(
                !is_on(&w, at(&format!("{day}T04:30:00"), &zone), &zone),
                "{day}"
            );
        }
    }

    #[test]
    fn what_is_refused_is_said() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let once = Draft {
            name: "Router".into(),
            weekly: false,
            starts_at: Some(10),
            ends_at: Some(20),
            weekdays: 0,
            start_minute: 0,
            length_minutes: 0,
        };
        let one = vec!["https://a.lan/".to_string()];
        assert_eq!(add(&db, &once, &[], &[]).unwrap(), Err(Refused::NoTargets));
        let backwards = Draft {
            ends_at: Some(5),
            ..once.clone()
        };
        assert_eq!(
            add(&db, &backwards, &one, &[]).unwrap(),
            Err(Refused::BadTimes)
        );
        let nameless = Draft {
            name: " ".into(),
            ..once.clone()
        };
        assert_eq!(
            add(&db, &nameless, &one, &[]).unwrap(),
            Err(Refused::NameMissing)
        );
        let no_day = Draft {
            weekly: true,
            weekdays: 0,
            start_minute: 60,
            length_minutes: 30,
            ..once.clone()
        };
        assert_eq!(add(&db, &no_day, &one, &[]).unwrap(), Err(Refused::BadWeek));
        assert!(add(&db, &once, &one, &[]).unwrap().is_ok());
    }

    #[test]
    fn checks_in_a_group_are_in_maintenance_with_it() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO monitors (address, name, seen_at) VALUES ('https://a.lan/', 'A', 0), ('https://b.lan/', 'B', 0)",
            [],
        )
        .unwrap();
        let group = super::super::groups::add_group(&db, "Media", None)
            .unwrap()
            .unwrap();
        super::super::groups::assign(&db, "https://a.lan/", Some(group), &[]).unwrap();
        let once = Draft {
            name: "Move".into(),
            weekly: false,
            starts_at: Some(100),
            ends_at: Some(200),
            weekdays: 0,
            start_minute: 0,
            length_minutes: 0,
        };
        add(&db, &once, &[], &[group]).unwrap().unwrap();
        let now_on = active_addresses(&db, 150).unwrap();
        assert!(now_on.contains("https://a.lan/") && !now_on.contains("https://b.lan/"));
        assert!(active_addresses(&db, 250).unwrap().is_empty());
    }
}
