//! Network, Analytics: how much each device and app moved over a day, a
//! week or a month, worked out from what is already kept: each device's
//! rate at every look ([`super::history`], five minutes apart) and each
//! container's use by the hour and the day ([`crate::machines::usage`]).
//! A reading stands for the five minutes after it, so every number here is
//! an estimate, and the page says so.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use rusqlite::{Connection, params};

use super::history::{INTERNET, STEP};

/// Readings are added up into half hours: fine enough for the time zones
/// that are half an hour off, small enough for a month of many devices.
pub const SLOT: i64 = 1_800;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
/// The most apps listed.
const MOST_APPS: usize = 10;

/// The time shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    Day,
    Week,
    Month,
}

impl Span {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    /// Anything not understood is the week.
    pub fn parse(word: &str) -> Self {
        match word {
            "day" => Self::Day,
            "month" => Self::Month,
            _ => Self::Week,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    pub fn days(self) -> i64 {
        match self {
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
        }
    }
}

fn local(at: i64, zone: &TimeZone) -> ZonedDateTime {
    Timestamp::from_second(at)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(zone.clone())
}

fn starts(day: Date, zone: &TimeZone) -> Option<i64> {
    Some(
        day.to_zoned_datetime(zone.clone())
            .ok()?
            .timestamp()
            .as_second(),
    )
}

/// The time shown, in the site's time zone: the last 24 hours, by the hour,
/// or whole days with today as the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from: i64,
    pub until: i64,
    pub now: i64,
}

impl Window {
    pub fn new(span: Span, now: i64, zone: &TimeZone) -> Self {
        let here = local(now, zone);
        let hour = now - i64::from(here.minute()) * 60 - i64::from(here.second());
        let by_hours = Self {
            from: hour + HOUR - span.days() * DAY,
            until: hour + HOUR,
            now,
        };
        if span == Span::Day {
            return by_hours;
        }
        let today = here.date();
        let whole_days = || {
            Some(Self {
                from: starts(today.checked_sub((span.days() - 1).days()).ok()?, zone)?,
                until: starts(today.tomorrow().ok()?, zone)?,
                now,
            })
        };
        whole_days().unwrap_or(by_hours)
    }

    /// How many half hours it holds.
    fn slots(self) -> usize {
        usize::try_from((self.until - self.from + SLOT - 1) / SLOT).unwrap_or(0)
    }

    fn at(self, slot: usize) -> i64 {
        self.from + i64::try_from(slot).unwrap_or(0) * SLOT
    }
}

/// What one device moved: bytes in all, and both ways together for each
/// half hour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    pub mac: String,
    pub down: i64,
    pub up: i64,
    pub slots: Vec<i64>,
}

impl Used {
    pub fn total(&self) -> i64 {
        self.down.saturating_add(self.up)
    }
}

/// What was read for a window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Read {
    /// The biggest first.
    pub devices: Vec<Used>,
    /// Which half hours have any reading at all: the others are unknown,
    /// not quiet.
    pub seen: Vec<bool>,
    /// The same length of time just before, by device: `(down, up)`. Only
    /// when the history reaches back that far.
    pub before: Option<HashMap<String, (i64, i64)>>,
}

impl Read {
    /// Whether anything was read during a bar; if not, it is unknown.
    pub fn any(&self, window: Window, bar: &Bar) -> bool {
        self.seen
            .iter()
            .enumerate()
            .any(|(slot, seen)| *seen && (bar.from..bar.until).contains(&window.at(slot)))
    }
}

/// Reads a window. `gear` is left out: what goes through a router, a switch
/// or an access point is its clients' traffic and would count twice.
pub fn read(db: &Connection, window: Window, gear: &HashSet<String>) -> rusqlite::Result<Read> {
    let slots = window.slots();
    let mut seen = vec![false; slots];
    let mut found: HashMap<String, Used> = HashMap::new();
    let mut ask =
        db.prepare("SELECT at, mac, down, up FROM network_samples WHERE at >= ?1 AND at < ?2")?;
    let mut rows = ask.query(params![window.from, window.until])?;
    while let Some(row) = rows.next()? {
        let at: i64 = row.get(0)?;
        let Ok(slot) = usize::try_from((at - window.from) / SLOT) else {
            continue;
        };
        if let Some(mark) = seen.get_mut(slot) {
            *mark = true;
        }
        let mac = row.get_ref(1)?.as_str()?;
        if mac == INTERNET || gear.contains(mac) {
            continue;
        }
        let down = row.get::<_, i64>(2)?.saturating_mul(STEP);
        let up = row.get::<_, i64>(3)?.saturating_mul(STEP);
        if !found.contains_key(mac) {
            found.insert(
                mac.to_string(),
                Used {
                    mac: mac.to_string(),
                    down: 0,
                    up: 0,
                    slots: vec![0; slots],
                },
            );
        }
        if let Some(used) = found.get_mut(mac) {
            used.down = used.down.saturating_add(down);
            used.up = used.up.saturating_add(up);
            if let Some(sum) = used.slots.get_mut(slot) {
                *sum = sum.saturating_add(down).saturating_add(up);
            }
        }
    }
    let mut devices: Vec<Used> = found
        .into_values()
        .filter(|used| used.total() > 0)
        .collect();
    devices.sort_by(|a, b| b.total().cmp(&a.total()).then_with(|| a.mac.cmp(&b.mac)));
    Ok(Read {
        devices,
        seen,
        before: before(db, window, gear)?,
    })
}

fn before(
    db: &Connection,
    window: Window,
    gear: &HashSet<String>,
) -> rusqlite::Result<Option<HashMap<String, (i64, i64)>>> {
    let from = window.from - (window.now - window.from);
    let oldest: Option<i64> =
        db.query_row("SELECT MIN(at) FROM network_samples", [], |row| row.get(0))?;
    if oldest.is_none_or(|oldest| oldest > from + HOUR) {
        return Ok(None);
    }
    let mut ask = db.prepare(
        "SELECT mac, SUM(down) * ?3, SUM(up) * ?3 FROM network_samples
          WHERE at >= ?1 AND at < ?2 GROUP BY mac",
    )?;
    let rows = ask.query_map(params![from, window.from, STEP], |row| {
        Ok((row.get::<_, String>(0)?, (row.get(1)?, row.get(2)?)))
    })?;
    let mut found = HashMap::new();
    for row in rows {
        let (mac, sums) = row?;
        if mac != INTERNET && !gear.contains(&mac) {
            found.insert(mac, sums);
        }
    }
    Ok(Some(found))
}

/// Several devices' half hours added together.
pub fn together<'a>(devices: impl IntoIterator<Item = &'a Used>, window: Window) -> Vec<i64> {
    let mut sums = vec![0_i64; window.slots()];
    for used in devices {
        for (sum, more) in sums.iter_mut().zip(&used.slots) {
            *sum = sum.saturating_add(*more);
        }
    }
    sums
}

/// One bar of the graph: when it starts and ends, and each series' bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub from: i64,
    pub until: i64,
    pub parts: Vec<i64>,
}

/// The graph's bars: an hour each for a day, six hours for a week, a day
/// for a month, cut where the site's own clock says.
pub fn bars(window: Window, span: Span, zone: &TimeZone, series: &[Vec<i64>]) -> Vec<Bar> {
    let mut found: Vec<Bar> = Vec::new();
    let mut last = None;
    for slot in 0..window.slots() {
        let at = window.at(slot);
        let here = local(at, zone);
        let part = match span {
            Span::Day => here.hour(),
            Span::Week => here.hour() / 6,
            Span::Month => 0,
        };
        let key = (here.date(), part);
        if last != Some(key) {
            last = Some(key);
            found.push(Bar {
                from: at,
                until: at,
                parts: vec![0; series.len()],
            });
        }
        if let Some(bar) = found.last_mut() {
            bar.until = (at + SLOT).min(window.until);
            for (sum, one) in bar.parts.iter_mut().zip(series) {
                *sum = sum.saturating_add(one.get(slot).copied().unwrap_or(0));
            }
        }
    }
    found
}

/// The average bytes in each hour of each weekday (Monday first); `None`
/// where nothing was read.
pub type Hours = [[Option<i64>; 24]; 7];

pub fn by_hour(window: Window, zone: &TimeZone, total: &[i64], seen: &[bool]) -> Hours {
    let mut sums = [[(0_i64, 0_i64); 24]; 7];
    for (slot, (bytes, seen)) in total.iter().zip(seen).enumerate() {
        if !seen {
            continue;
        }
        let here = local(window.at(slot), zone);
        let day = usize::try_from(here.weekday().to_monday_zero_offset()).unwrap_or(0);
        let hour = usize::try_from(here.hour()).unwrap_or(0);
        if let Some((sum, count)) = sums.get_mut(day).and_then(|day| day.get_mut(hour)) {
            *sum = sum.saturating_add(*bytes);
            *count += 1;
        }
    }
    // Two half hours make the hour.
    sums.map(|day| day.map(|(sum, count)| (count > 0).then(|| sum.saturating_mul(2) / count)))
}

/// The one hour with the most: when it started, and its bytes.
pub fn busiest(window: Window, zone: &TimeZone, total: &[i64]) -> Option<(i64, i64)> {
    let mut best: Option<(i64, i64)> = None;
    let mut current: Option<((Date, i8), i64, i64)> = None;
    for (slot, bytes) in total.iter().enumerate() {
        let at = window.at(slot);
        let here = local(at, zone);
        let key = (here.date(), here.hour());
        let (from, sum) = match current {
            Some((same, from, sum)) if same == key => (from, sum.saturating_add(*bytes)),
            _ => (at, *bytes),
        };
        current = Some((key, from, sum));
        if sum > best.map_or(0, |(_, most)| most) {
            best = Some((from, sum));
        }
    }
    best
}

/// A moment's weekday (0 is Monday), hour and minute on the site's clock.
pub fn clock(at: i64, zone: &TimeZone) -> (usize, i8, i8) {
    let here = local(at, zone);
    (
        usize::try_from(here.weekday().to_monday_zero_offset()).unwrap_or(0),
        here.hour(),
        here.minute(),
    )
}

/// One container's traffic in a window.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub machine: String,
    pub machine_name: String,
    pub name: String,
    pub down: f64,
    pub up: f64,
}

/// The containers that moved the most: from the hours, which are kept a
/// week, or for a month from the days.
pub fn apps(db: &Connection, window: Window, span: Span) -> rusqlite::Result<Vec<App>> {
    let (table, column, long, from) = match span {
        Span::Day | Span::Week => ("container_hours", "hour", HOUR, window.from),
        // Kept by the day in UTC: the day that is mostly inside counts.
        Span::Month => ("container_days", "day", DAY, window.from - DAY / 2),
    };
    // Each row's average rate, times how long it stands for: one still
    // running has only had the time up to now.
    let mut ask = db.prepare(&format!(
        "SELECT u.machine_id, m.name, u.name,
                SUM(CAST(u.receive_sum AS REAL) / COALESCE(u.network_readings, u.readings)
                    * MAX(0, MIN(?3, ?2 - u.{column}))),
                SUM(CAST(u.send_sum AS REAL) / COALESCE(u.network_readings, u.readings)
                    * MAX(0, MIN(?3, ?2 - u.{column})))
           FROM {table} u JOIN machines m ON m.id = u.machine_id
          WHERE u.{column} >= ?1 AND COALESCE(u.network_readings, u.readings) > 0
          GROUP BY u.machine_id, u.name
         HAVING SUM(u.receive_sum + u.send_sum) > 0"
    ))?;
    let rows = ask.query_map(params![from, window.now, long], |row| {
        Ok(App {
            machine: row.get(0)?,
            machine_name: row.get(1)?,
            name: row.get(2)?,
            down: row.get(3)?,
            up: row.get(4)?,
        })
    })?;
    let mut found: Vec<App> = rows.collect::<Result<_, _>>()?;
    found.sort_by(|a, b| {
        (b.down + b.up)
            .total_cmp(&(a.down + a.up))
            .then_with(|| a.name.cmp(&b.name))
    });
    found.truncate(MOST_APPS);
    Ok(found)
}

/// A quarter of the graph's height, in round numbers of KB, MB, GB…, so
/// four of them hold `most`.
pub fn quarter(most: i64) -> i64 {
    let least = (most.max(4) + 3) / 4;
    let mut unit = 1_i64;
    while least / unit >= 1024 {
        unit = unit.saturating_mul(1024);
    }
    for tenths in [
        10, 15, 20, 25, 30, 40, 50, 100, 150, 200, 250, 300, 400, 500, 1000, 1500, 2000, 2500,
        3000, 4000, 5000,
    ] {
        let step = unit.saturating_mul(tenths) / 10;
        if step >= least {
            return step;
        }
    }
    unit.saturating_mul(1024)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const TV: &str = "02:00:00:00:00:01";
    const PC: &str = "02:00:00:00:00:02";
    const SWITCH: &str = "02:00:00:00:00:03";
    /// 2026-12-22 (a Tuesday) 10:30 UTC.
    const NOW: i64 = 1_797_935_400;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn sample(db: &Connection, at: i64, mac: &str, down: i64, up: i64) {
        db.execute(
            "INSERT INTO network_samples (at, mac, down, up) VALUES (?1, ?2, ?3, ?4)",
            params![at, mac, down, up],
        )
        .unwrap();
    }

    #[test]
    fn windows_follow_the_sites_own_days() {
        let new_york = jiff::tz::db().get("America/New_York").unwrap();
        let week = Window::new(Span::Week, NOW, &new_york);
        // Six days ago at midnight in New York is 05:00 UTC.
        assert_eq!((week.from - 5 * HOUR) % DAY, 0);
        assert_eq!(week.until - week.from, 7 * DAY);
        assert!(week.until > NOW);
        let day = Window::new(Span::Day, NOW, &TimeZone::UTC);
        assert_eq!((day.until - day.from, day.until), (DAY, NOW + 1_800));
    }

    #[test]
    fn gear_and_the_internet_line_are_not_counted_twice() {
        let db = db();
        let window = Window::new(Span::Day, NOW, &TimeZone::UTC);
        let at = NOW - HOUR;
        sample(&db, at, TV, 1_000, 100);
        sample(&db, at + STEP, TV, 1_000, 100);
        sample(&db, at, PC, 10, 5);
        sample(&db, at, SWITCH, 9_000, 9_000);
        sample(&db, at, INTERNET, 9_000, 9_000);
        let gear = HashSet::from([SWITCH.to_string()]);
        let found = read(&db, window, &gear).unwrap();
        let names: Vec<_> = found.devices.iter().map(|used| used.mac.as_str()).collect();
        assert_eq!(names, [TV, PC]);
        assert_eq!(
            (found.devices[0].down, found.devices[0].up),
            (600_000, 60_000)
        );
        assert_eq!(found.seen.iter().filter(|seen| **seen).count(), 1);
        // Nothing is known about the day before.
        assert_eq!(found.before, None);
        sample(&db, window.from - DAY + SLOT, TV, 7, 0);
        let found = read(&db, window, &gear).unwrap();
        assert_eq!(found.before.unwrap().get(TV), Some(&(7 * STEP, 0)));
    }

    #[test]
    fn bars_and_hours_add_up_to_the_same() {
        let db = db();
        let zone = TimeZone::UTC;
        let window = Window::new(Span::Week, NOW, &zone);
        // Monday 21 December, 21:00 and 21:30.
        let monday = NOW - 10 * HOUR - 1_800 - 3 * HOUR;
        sample(&db, monday, TV, 100, 0);
        sample(&db, monday + 1_800, TV, 300, 0);
        let found = read(&db, window, &HashSet::new()).unwrap();
        let total = together(&found.devices, window);
        let bars = bars(window, Span::Week, &zone, std::slice::from_ref(&total));
        assert_eq!(bars.len(), 28);
        assert_eq!(bars.iter().map(|bar| bar.parts[0]).sum::<i64>(), 120_000);
        assert_eq!(busiest(window, &zone, &total), Some((monday, 120_000)));
        let hours = by_hour(window, &zone, &total, &found.seen);
        assert_eq!(hours[0][21], Some(120_000));
        assert_eq!(hours[0][20], None);
        assert_eq!(clock(monday, &zone), (0, 21, 0));
    }

    #[test]
    fn apps_are_their_average_over_the_time_they_ran() {
        let db = db();
        db.execute(
            "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
             VALUES ('machine-1', 'Media box', '', '', '', '', '', 0)",
            [],
        )
        .unwrap();
        let hour = NOW - NOW.rem_euclid(HOUR);
        for (name, at, receive) in [
            ("video", hour - HOUR, 200),
            ("video", hour, 200),
            ("quiet", hour, 0),
        ] {
            db.execute(
                "INSERT INTO container_hours (machine_id, name, hour, cpu_sum, memory_sum, memory_max, receive_sum, send_sum, readings, network_readings)
                 VALUES ('machine-1', ?1, ?2, 0, 0, 0, ?3, 0, 2, 2)",
                params![name, at, receive],
            )
            .unwrap();
        }
        let window = Window::new(Span::Day, NOW, &TimeZone::UTC);
        let found = apps(&db, window, Span::Day).unwrap();
        // A whole hour and the half hour of this one, at 100 bytes a second.
        assert_eq!(found.len(), 1);
        assert!((found[0].down - 540_000.0).abs() < 1.0, "{found:?}");
    }

    #[test]
    fn the_scale_is_round_and_holds_the_highest() {
        let gb = 1024_i64.pow(3);
        assert_eq!(quarter(110 * gb), 30 * gb);
        assert_eq!(quarter(0), 1);
        for most in [1, 5_000, 777_777, 3 * gb, 900 * gb, 5_000 * gb] {
            assert!(quarter(most) * 4 >= most, "{most}");
        }
    }
}
