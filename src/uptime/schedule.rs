//! Cron schedules for heartbeats (Status, 0.0.5): "0 2 * * *" in a time zone,
//! instead of "every so many hours". The schedule and the clock-change
//! rules are the `croner` library's (MIT): it follows the Open Cron Pattern
//! Specification and Vixie cron. A time that a clock change skips runs once,
//! right after the gap, for a job at a fixed time ("30 2 * * *"), and a job
//! made of steps or lists ("*/15 * * * *") just goes on at its next step. A
//! time that happens twice runs once, at its first time, for a job at a
//! fixed time, and at each of its times for a stepped one.
//!
//! Times are whole seconds since 1970 and zones are named, as everywhere else.

use croner::Cron;
use croner::parser::{CronParser, Seconds};

/// The longest schedule text kept.
pub const MOST_CHARS: usize = 100;
/// The longest zone name kept (the longest IANA name is 32).
pub const MOST_ZONE_CHARS: usize = 64;

/// A schedule's text, if it reads as five fields: minute, hour, day of the
/// month, month, day of the week ("0 2 * * *", "*/15 9-17 * * 1-5", "@daily").
fn parse(pattern: &str) -> Option<Cron> {
    let pattern = pattern.trim();
    if pattern.is_empty()
        || pattern.chars().count() > MOST_CHARS
        || pattern.chars().any(char::is_control)
    {
        return None;
    }
    CronParser::builder()
        .seconds(Seconds::Disallowed)
        .build()
        .parse(pattern)
        .ok()
}

/// Whether Bottleship knows a zone by this name.
pub fn zone_known(name: &str) -> bool {
    name.len() <= MOST_ZONE_CHARS && jiff::tz::TimeZone::get(name).is_ok()
}

/// The first time after `after` (seconds since 1970) that the schedule runs
/// in the zone, in seconds since 1970. `None` for a schedule or zone that is
/// not understood, or one that never runs again (the 30th of February).
pub fn next_after(pattern: &str, zone: &str, after: i64) -> Option<i64> {
    if !zone_known(zone) {
        return None;
    }
    let cron = parse(pattern)?;
    let zone = jiff::tz::TimeZone::get(zone).ok()?;
    let start = jiff::Timestamp::from_second(after)
        .ok()?
        .to_zoned_datetime(zone);
    let next = cron.find_next_occurrence(&start, false).ok()?;
    Some(next.timestamp().as_second())
}

/// Whether a schedule and a zone can be kept: understood, and it runs again.
pub fn usable(pattern: &str, zone: &str, now: i64) -> bool {
    next_after(pattern, zone, now).is_some()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Seconds since 1970 for a civil time in a zone.
    fn at(civil: &str, zone: &str) -> i64 {
        civil
            .parse::<jiff::civil::DateTime>()
            .unwrap()
            .in_tz(zone)
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn local(seconds: i64, zone: &str) -> String {
        jiff::Timestamp::from_second(seconds)
            .unwrap()
            .to_zoned_datetime(jiff::tz::TimeZone::get(zone).unwrap())
            .strftime("%Y-%m-%d %H:%M")
            .to_string()
    }

    #[test]
    fn a_daily_job_runs_at_its_time_in_its_zone() {
        let london = "Europe/London";
        let after = at("2026-06-10T12:00:00", london);
        let next = next_after("30 2 * * *", london, after).unwrap();
        assert_eq!(local(next, london), "2026-06-11 02:30");
        // The same text in another zone is another moment.
        let tokyo = next_after("30 2 * * *", "Asia/Tokyo", after).unwrap();
        assert_ne!(tokyo, next);
        assert_eq!(local(tokyo, "Asia/Tokyo"), "2026-06-11 02:30");
    }

    #[test]
    fn a_time_the_clocks_skip_runs_once_right_after_the_gap() {
        // Europe/London, 2026-03-29: 01:00 jumps to 02:00; 01:30 doesn't exist.
        let zone = "Europe/London";
        let after = at("2026-03-28T12:00:00", zone);
        let next = next_after("30 1 * * *", zone, after).unwrap();
        assert_eq!(local(next, zone), "2026-03-29 02:00");
        // It runs that one time, not twice, and the next day as usual.
        let then = next_after("30 1 * * *", zone, next).unwrap();
        assert_eq!(local(then, zone), "2026-03-30 01:30");
    }

    #[test]
    fn a_time_that_happens_twice_runs_once() {
        // Europe/London, 2026-10-25: 02:00 goes back to 01:00; 01:30 twice.
        let zone = "Europe/London";
        let after = at("2026-10-24T12:00:00", zone);
        let first = next_after("30 1 * * *", zone, after).unwrap();
        assert_eq!(local(first, zone), "2026-10-25 01:30");
        let second = next_after("30 1 * * *", zone, first).unwrap();
        assert_eq!(local(second, zone), "2026-10-26 01:30");
        // A stepped job keeps its steps through both passes.
        let step = next_after("*/30 * * * *", zone, first).unwrap();
        assert_eq!(step - first, 1800);
        assert_eq!(local(step, zone), "2026-10-25 01:00");
    }

    #[test]
    fn a_schedule_that_never_comes_or_is_nonsense_is_not_usable() {
        let now = at("2026-06-10T12:00:00", "UTC");
        assert!(usable("0 2 * * *", "UTC", now));
        assert!(!usable("0 2 30 2 *", "UTC", now));
        assert!(!usable("not a schedule", "UTC", now));
        assert!(!usable("", "UTC", now));
        assert!(!usable("0 2 * * *", "Mars/Olympus", now));
        assert!(!usable(&"* ".repeat(60), "UTC", now));
        // Seconds are not part of it.
        assert!(!usable("0 0 2 * * *", "UTC", now));
    }
}
