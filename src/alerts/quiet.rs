//! Quiet hours (2026-12-23): one time, on chosen days, in which alerts are
//! not sent to the places on Settings, Alerts. Nothing else changes: checks
//! and rules keep running, and the bell and Activity, Alerts keep every
//! alert (a maintenance time is the opposite: it stops chosen checks).
//!
//! What was held back is kept in `held_alerts` as it happens; when quiet
//! hours end, [`super::morning`] sends one message about it.
//!
//! Bottleship itself stopping is told by the host that watches it, which
//! doesn't know of quiet hours, so that is always sent.

use jiff::{Span, Timestamp, civil::Date, tz::TimeZone};
use rusqlite::{Connection, OptionalExtension};

use crate::events::Event;

/// Held alerts are kept this long.
const KEEP_SECONDS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quiet {
    pub on: bool,
    /// The days they start on. Bit 0 is Monday, bit 6 is Sunday.
    pub weekdays: i64,
    pub start_minute: i64,
    /// At or before the start: on the next day.
    pub end_minute: i64,
    /// Send [`Event::urgent`] ones anyway.
    pub urgent: bool,
}

impl Default for Quiet {
    fn default() -> Self {
        Self {
            on: false,
            weekdays: 0b111_1111,
            start_minute: 23 * 60,
            end_minute: 7 * 60,
            urgent: true,
        }
    }
}

impl Quiet {
    /// Whether this can be kept: at least one day, and two different times.
    pub fn is_valid(&self) -> bool {
        (1..=0b111_1111).contains(&self.weekdays)
            && (0..1440).contains(&self.start_minute)
            && (0..1440).contains(&self.end_minute)
            && self.start_minute != self.end_minute
    }

    pub fn has_day(&self, bit: usize) -> bool {
        self.weekdays >> bit & 1 == 1
    }

    /// The quiet time that is on at `now`: when it began and when it ends.
    pub fn period(&self, now: i64, zone: &TimeZone) -> Option<(i64, i64)> {
        if !self.on {
            return None;
        }
        let today = Timestamp::from_second(now)
            .ok()?
            .to_zoned_datetime(zone.clone())
            .date();
        // One that began yesterday and runs past midnight is still on.
        [today, today.checked_sub(Span::new().days(1)).ok()?]
            .into_iter()
            .find_map(|day| {
                let (begins, ends) = self.starting_on(day, zone)?;
                (begins <= now && now < ends).then_some((begins, ends))
            })
    }

    /// The quiet time that starts on `day`, if that day is chosen.
    fn starting_on(&self, day: Date, zone: &TimeZone) -> Option<(i64, i64)> {
        let bit = usize::try_from(day.weekday().to_monday_zero_offset()).ok()?;
        if !self.has_day(bit) {
            return None;
        }
        let last = if self.end_minute <= self.start_minute {
            day.checked_add(Span::new().days(1)).ok()?
        } else {
            day
        };
        let begins = clock_time(day, self.start_minute, zone)?;
        let ends = clock_time(last, self.end_minute, zone)?;
        Some((begins, ends))
    }

    /// How long it lasts on an ordinary day, in minutes.
    pub fn length(&self) -> i64 {
        (self.end_minute - self.start_minute).rem_euclid(1440)
    }

    /// The first quiet time of the coming week, or the one on now, that the
    /// clocks changing makes longer or shorter: the day it starts on and its
    /// length in minutes.
    pub fn clock_change(&self, now: i64, zone: &TimeZone) -> Option<(Date, i64)> {
        if !self.on {
            return None;
        }
        let mut day = Timestamp::from_second(now)
            .ok()?
            .to_zoned_datetime(zone.clone())
            .date()
            .checked_sub(Span::new().days(1))
            .ok()?;
        for _ in 0..9 {
            if let Some((begins, ends)) = self.starting_on(day, zone) {
                let lasts = (ends - begins) / 60;
                if ends > now && lasts != self.length() {
                    return Some((day, lasts));
                }
            }
            day = day.checked_add(Span::new().days(1)).ok()?;
        }
        None
    }
}

fn clock_time(day: Date, minute: i64, zone: &TimeZone) -> Option<i64> {
    let hour = i8::try_from(minute / 60).ok()?;
    let minute = i8::try_from(minute % 60).ok()?;
    let at = day
        .at(hour, minute, 0, 0)
        .to_zoned_datetime(zone.clone())
        .ok()?;
    Some(at.timestamp().as_second())
}

/// "23:00" as minutes since midnight.
pub fn minutes(typed: &str) -> Option<i64> {
    let (hour, minute) = typed.trim().split_once(':')?;
    // A browser may add the seconds.
    let minute = minute.split(':').next()?;
    let (hour, minute): (i64, i64) = (hour.parse().ok()?, minute.parse().ok()?);
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some(hour * 60 + minute)
}

/// Minutes since midnight as "23:00".
pub fn clock(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub fn get(db: &Connection) -> rusqlite::Result<Quiet> {
    Ok(db
        .query_row(
            "SELECT is_on, weekdays, start_minute, end_minute, urgent FROM quiet_hours",
            [],
            |row| {
                Ok(Quiet {
                    on: row.get(0)?,
                    weekdays: row.get(1)?,
                    start_minute: row.get(2)?,
                    end_minute: row.get(3)?,
                    urgent: row.get(4)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

/// Keeps them; `false` (and nothing kept) when they aren't valid.
pub fn set(db: &Connection, quiet: &Quiet) -> rusqlite::Result<bool> {
    if !quiet.is_valid() {
        return Ok(false);
    }
    db.execute(
        "INSERT INTO quiet_hours (id, is_on, weekdays, start_minute, end_minute, urgent)
         VALUES (1, ?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (id) DO UPDATE SET is_on = excluded.is_on, weekdays = excluded.weekdays,
             start_minute = excluded.start_minute, end_minute = excluded.end_minute,
             urgent = excluded.urgent",
        (
            quiet.on,
            quiet.weekdays,
            quiet.start_minute,
            quiet.end_minute,
            quiet.urgent,
        ),
    )?;
    Ok(true)
}

/// The quiet hours running now, as when they began and end; `None` outside
/// them.
pub(crate) fn running(db: &Connection, now: i64) -> rusqlite::Result<Option<(i64, i64)>> {
    let quiet = get(db)?;
    if !quiet.on {
        return Ok(None);
    }
    let zone = crate::uptime::maintenance::site_zone(db)?;
    Ok(quiet.period(now, &zone))
}

/// Whether this event isn't sent now.
pub(super) fn holds(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<bool> {
    let quiet = get(db)?;
    if !quiet.on || (quiet.urgent && event.urgent) {
        return Ok(false);
    }
    let zone = crate::uptime::maintenance::site_zone(db)?;
    Ok(quiet.period(now, &zone).is_some())
}

/// Notes that this event was held back.
pub(super) fn hold(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM held_alerts WHERE at < ?1",
        [now - KEEP_SECONDS],
    )?;
    let subject: String = event.subject.chars().take(200).collect();
    db.execute(
        "INSERT INTO held_alerts (kind, subject, address, at, told) VALUES (?1, ?2, ?3, ?4, 0)",
        (event.kind.key(), subject, &event.address, now),
    )?;
    Ok(())
}

/// How many alerts were held back from `begins` up to `ends`.
pub fn held_between(db: &Connection, begins: i64, ends: i64) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT COUNT(*) FROM held_alerts WHERE at >= ?1 AND at < ?2",
        [begins, ends],
        |row| row.get(0),
    )
}

/// Quiet hours for the page: how they are set, the zone their times are in,
/// and, while they are on, how many alerts they held back so far.
pub struct Now {
    pub quiet: Quiet,
    pub zone: TimeZone,
    pub held: Option<i64>,
    /// [`Quiet::clock_change`].
    pub change: Option<(Date, i64)>,
}

pub fn now(db: &Connection, now: i64) -> rusqlite::Result<Now> {
    let quiet = get(db)?;
    let zone = crate::uptime::maintenance::site_zone(db)?;
    let held = quiet
        .period(now, &zone)
        .map(|(begins, ends)| held_between(db, begins, ends))
        .transpose()?;
    let change = quiet.clock_change(now, &zone);
    Ok(Now {
        quiet,
        zone,
        held,
        change,
    })
}

/// The words of the box on Settings, Alerts, and of the activity log.
pub mod words {
    use super::{Date, Quiet, clock};

    pub const HEADING: &str = "Quiet hours";
    pub const LEAD: &str = "In this time nothing is sent to your phone, email or chat. The bell and Activity, Alerts still get every alert.";
    pub const OFF: &str = "They are off: every alert is sent at any time.";
    /// Around the time they end.
    pub const END_BEFORE: &str = "At";
    pub const END_AFTER: &str =
        "one message says how many alerts were held back and what is still wrong.";
    pub const USE: &str = "Use quiet hours";
    pub const DAYS: &str = "Days they start on";
    pub const FROM: &str = "From";
    pub const UNTIL: &str = "Until";
    /// The two ends of the line, for a screen reader.
    pub const START_GRIP: &str = "Quiet hours start";
    pub const END_GRIP: &str = "Quiet hours end";
    pub const SAME: &str = "From and Until are the same. Choose two different times.";
    /// How long they last. The page's script fills `{h}` and `{m}`.
    pub const HOURS: &str = "{h} h";
    pub const HOURS_MINUTES: &str = "{h} h {m} min";
    pub const MINUTES: &str = "{m} min";
    pub const URGENT: &str = "Send urgent alerts anyway";
    pub const URGENT_HINT: &str = "Urgent: a host goes offline, or a drive is failing. If it is well again before quiet hours end, that is sent too. Bottleship itself stopping is always sent, by the host that watches it.";
    pub const SAVE: &str = "Save quiet hours";
    pub const NOT_MAINTENANCE: &str =
        "Checks keep running in quiet hours. To stop checking something while you work on it, use ";
    pub const MAINTENANCE_LINK: &str = "Maintenance times";
    pub const OWNER_ONLY: &str = "Only the Admin can change quiet hours.";
    pub const REFUSED: &str =
        "Quiet hours weren't saved. Choose at least one day, and two different times.";
    /// Beside an alert in Activity, Alerts.
    pub const HELD: &str = "Held back by quiet hours";
    /// On the maintenance times page.
    pub const FROM_MAINTENANCE: &str = "To keep checking but have nothing sent at night, use ";
    pub const LINK: &str = "Quiet hours";

    pub fn next_day(until: &str) -> String {
        format!("Until {until} is the next day.")
    }

    pub fn in_zone(zone: &str) -> String {
        format!("Times are in the site's time zone: {zone}.")
    }

    pub fn zone_hint(quiet: &Quiet, zone: &str) -> String {
        if quiet.end_minute <= quiet.start_minute {
            [next_day(&clock(quiet.end_minute)), in_zone(zone)].join(" ")
        } else {
            in_zone(zone)
        }
    }

    pub fn length(minutes: i64) -> String {
        let (h, m) = (minutes / 60, minutes % 60);
        let words = match (h, m) {
            (_, 0) => HOURS,
            (0, _) => MINUTES,
            _ => HOURS_MINUTES,
        };
        words
            .replace("{h}", &h.to_string())
            .replace("{m}", &m.to_string())
    }

    pub fn clock_change(day: Date, minutes: i64) -> String {
        format!(
            "The clocks change during the quiet time that starts on {day}, so that one lasts {}.",
            length(minutes)
        )
    }

    pub fn on_now(quiet: &Quiet) -> String {
        format!("On now, until {}.", clock(quiet.end_minute))
    }

    pub fn held(count: i64, quiet: &Quiet) -> String {
        let since = clock(quiet.start_minute);
        match count {
            0 => "Nothing was held back so far.".to_owned(),
            1 => format!("1 alert held back since {since}."),
            _ => format!("{count} alerts held back since {since}."),
        }
    }

    pub fn log(quiet: &Quiet) -> String {
        if !quiet.on {
            return "quiet hours: off".to_owned();
        }
        let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let days = if quiet.weekdays == 0b111_1111 {
            "every day".to_owned()
        } else {
            names
                .iter()
                .enumerate()
                .filter(|(bit, _)| quiet.has_day(*bit))
                .map(|(_, name)| *name)
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "quiet hours: {} to {}, {days}, urgent alerts {}",
            clock(quiet.start_minute),
            clock(quiet.end_minute),
            if quiet.urgent {
                "sent"
            } else {
                "held back too"
            }
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn at(text: &str) -> i64 {
        text.parse::<Timestamp>().unwrap().as_second()
    }

    fn night() -> Quiet {
        Quiet {
            on: true,
            ..Quiet::default()
        }
    }

    #[test]
    fn a_night_runs_past_midnight_from_the_days_chosen() {
        let utc = TimeZone::UTC;
        // 2026-12-23 is a Wednesday.
        let period = Some((at("2026-12-23T23:00:00Z"), at("2026-12-24T07:00:00Z")));
        for (when, on) in [
            ("2026-12-23T22:59:59Z", None),
            ("2026-12-23T23:00:00Z", period),
            ("2026-12-24T06:59:59Z", period),
            ("2026-12-24T07:00:00Z", None),
        ] {
            assert_eq!(night().period(at(when), &utc), on, "{when}");
        }
        let wednesdays = Quiet {
            weekdays: 1 << 2,
            ..night()
        };
        assert_eq!(wednesdays.period(at("2026-12-24T03:00:00Z"), &utc), period);
        assert_eq!(wednesdays.period(at("2026-12-24T23:30:00Z"), &utc), None);
        assert_eq!(wednesdays.period(at("2026-12-23T03:00:00Z"), &utc), None);
        let off = Quiet {
            on: false,
            ..night()
        };
        assert_eq!(off.period(at("2026-12-23T23:30:00Z"), &utc), None);
    }

    #[test]
    fn a_time_within_one_day_and_the_clocks_changing() {
        let nap = Quiet {
            start_minute: 13 * 60,
            end_minute: 14 * 60 + 30,
            ..night()
        };
        assert!(
            nap.period(at("2026-12-23T14:29:00Z"), &TimeZone::UTC)
                .is_some()
        );
        assert!(
            nap.period(at("2026-12-23T14:30:00Z"), &TimeZone::UTC)
                .is_none()
        );
        // The night the clocks go back is an hour longer.
        let zone = TimeZone::get("Europe/Amsterdam").unwrap();
        let (begins, ends) = night().period(at("2026-10-25T01:30:00Z"), &zone).unwrap();
        assert_eq!(ends - begins, 9 * 60 * 60);
    }

    #[test]
    fn a_night_the_clocks_change_is_told_ahead() {
        let zone = TimeZone::get("Europe/Amsterdam").unwrap();
        // The clocks go back early on Sunday 2026-10-25.
        let ahead = night().clock_change(at("2026-10-20T12:00:00Z"), &zone);
        assert_eq!(
            ahead.map(|(day, lasts)| (day.to_string(), lasts)),
            Some(("2026-10-24".to_owned(), 9 * 60))
        );
        assert_eq!(
            night().clock_change(at("2026-12-23T12:00:00Z"), &zone),
            None
        );
        assert_eq!(words::length(8 * 60), "8 h");
        assert_eq!(words::length(90), "1 h 30 min");
        assert_eq!(words::length(45), "45 min");
    }

    #[test]
    fn times_are_read_and_bad_ones_refused() {
        assert_eq!(minutes("23:05"), Some(23 * 60 + 5));
        assert_eq!(minutes("07:00:00"), Some(7 * 60));
        for bad in ["", "7", "24:00", "12:60", "-1:00", "a:b"] {
            assert_eq!(minutes(bad), None, "{bad}");
        }
        let same = Quiet {
            end_minute: 23 * 60,
            ..night()
        };
        let no_day = Quiet {
            weekdays: 0,
            ..night()
        };
        assert!(!same.is_valid() && !no_day.is_valid() && night().is_valid());
    }
}
