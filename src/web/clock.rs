//! Showing a moment in time as a date.
//!
//! Bottleship stores times as whole seconds since 1970 (UTC). Screens show them in
//! the time zone an admin chose in Settings (UTC until then), as
//! `2026-11-11 13:04 EST`: year first, so the order is never in doubt
//! between countries, and with the zone said out loud. Summer and winter
//! time come from the time zone list bundled into Bottleship (jiff's copy of the
//! IANA database), so they don't depend on the server's own files.

use jiff::Timestamp;
use jiff::fmt::strtime;
use jiff::tz::TimeZone;

/// A moment, ready to put on a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment {
    /// For people, in the chosen zone: `2026-11-11 13:04 EST`.
    pub shown: String,
    /// For machines, in the `datetime` attribute of a `<time>` tag, always
    /// UTC: `2026-11-11T18:04:00Z`.
    pub machine: String,
}

impl Moment {
    /// `seconds` in UTC, shown in UTC.
    pub fn from_epoch(seconds: i64) -> Self {
        Self::in_zone(seconds, &TimeZone::UTC)
    }

    /// `seconds` is whole seconds since 1970 (UTC). Times before 1970 show as
    /// 1970-01-01, which no real login can have.
    pub fn in_zone(seconds: i64, zone: &TimeZone) -> Self {
        let moment = Timestamp::from_second(seconds.max(0)).unwrap_or(Timestamp::UNIX_EPOCH);
        let machine = strtime::format("%Y-%m-%dT%H:%M:%SZ", moment).unwrap_or_default();
        let shown = strtime::format("%Y-%m-%d %H:%M %Z", &moment.to_zoned_datetime(zone.clone()))
            .or_else(|_| strtime::format("%Y-%m-%d %H:%M UTC", moment))
            .unwrap_or_default();
        Self { shown, machine }
    }
}

/// The day of `seconds` in the site's time zone (`2026-11-20`), for the
/// headings of calendar widgets (step 30).
pub fn day(seconds: i64, zone: &TimeZone) -> String {
    let moment = Timestamp::from_second(seconds.max(0)).unwrap_or(Timestamp::UNIX_EPOCH);
    strtime::format("%Y-%m-%d", &moment.to_zoned_datetime(zone.clone())).unwrap_or_default()
}

/// The time of day of `seconds` (`18:04`), for lists under a day's heading.
pub fn time_of_day(seconds: i64, zone: &TimeZone) -> String {
    written(seconds, zone, "%H:%M")
}

/// When something was, for a short line: the time alone (`18:04`) when it
/// was today, else the day too (`2026-11-20 18:04 EST`).
pub fn short(seconds: i64, now: i64, zone: &TimeZone) -> String {
    if day(seconds, zone) == day(now, zone) {
        time_of_day(seconds, zone)
    } else {
        Moment::in_zone(seconds, zone).shown
    }
}

/// The weekday of `seconds` (`Tuesday`), and its date (`22 December`, with
/// the year when it isn't `now`'s).
pub fn day_words(seconds: i64, now: i64, zone: &TimeZone) -> (String, String) {
    let date = if written(seconds, zone, "%Y") == written(now, zone, "%Y") {
        "%-d %B"
    } else {
        "%-d %B %Y"
    };
    (written(seconds, zone, "%A"), written(seconds, zone, date))
}

fn written(seconds: i64, zone: &TimeZone, format: &str) -> String {
    let moment = Timestamp::from_second(seconds.max(0)).unwrap_or(Timestamp::UNIX_EPOCH);
    strtime::format(format, &moment.to_zoned_datetime(zone.clone())).unwrap_or_default()
}

/// Reads a date and time typed, or picked in a browser's date box, in the
/// site's time zone: `2026-11-20T18:00` or `2026-11-20 18:00`. `None` for
/// anything else.
pub fn parse_local(text: &str, zone: &TimeZone) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() || text.len() > 25 {
        return None;
    }
    let civil: jiff::civil::DateTime = text.parse().ok()?;
    let zoned = civil.to_zoned_datetime(zone.clone()).ok()?;
    Some(zoned.timestamp().as_second())
}

/// `seconds` as a browser's date box wants it (`2026-11-20T18:00`), in the
/// site's time zone.
pub fn input_value(seconds: i64, zone: &TimeZone) -> String {
    let moment = Timestamp::from_second(seconds.max(0)).unwrap_or(Timestamp::UNIX_EPOCH);
    strtime::format("%Y-%m-%dT%H:%M", &moment.to_zoned_datetime(zone.clone())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_short_line_says_only_the_time_of_today() {
        let hour = 60 * 60;
        // 01:00 and 23:00 of one day in UTC; five hours behind, two days.
        let (early, late) = (hour, 23 * hour);
        assert_eq!(short(early, late, &TimeZone::UTC), "01:00");
        assert_eq!(
            short(early, late + 2 * hour, &TimeZone::UTC),
            "1970-01-01 01:00 UTC"
        );
        let west = TimeZone::fixed(jiff::tz::offset(-5));
        assert_eq!(short(late, late, &west), "18:00");
        assert!(short(early, late, &west).contains(' '));
    }

    #[test]
    fn the_start_of_1970() {
        let moment = Moment::from_epoch(0);
        assert_eq!(moment.shown, "1970-01-01 00:00 UTC");
        assert_eq!(moment.machine, "1970-01-01T00:00:00Z");
    }

    #[test]
    fn a_known_moment() {
        // 2026-11-11 18:04:09 UTC.
        let moment = Moment::from_epoch(1_794_420_249);
        assert_eq!(moment.shown, "2026-11-11 18:04 UTC");
        assert_eq!(moment.machine, "2026-11-11T18:04:09Z");
    }

    #[test]
    fn leap_days_are_counted() {
        // 2024-02-29 12:00:00 and 2000-02-29 00:00:00 (2000 was a leap year;
        // 1900 would not have been).
        assert_eq!(
            Moment::from_epoch(1_709_208_000).shown,
            "2024-02-29 12:00 UTC"
        );
        assert_eq!(
            Moment::from_epoch(951_782_400).shown,
            "2000-02-29 00:00 UTC"
        );
        assert_eq!(
            Moment::from_epoch(951_868_800).shown,
            "2000-03-01 00:00 UTC"
        );
    }

    #[test]
    fn year_ends_roll_over() {
        assert_eq!(
            Moment::from_epoch(1_798_761_599).shown,
            "2026-12-31 23:59 UTC"
        );
        assert_eq!(
            Moment::from_epoch(1_798_761_600).shown,
            "2027-01-01 00:00 UTC"
        );
    }

    #[test]
    fn a_chosen_zone_with_summer_time() {
        let new_york = jiff::tz::db().get("America/New_York").unwrap();
        // 2026-11-11 18:04 UTC is winter in New York (5 hours behind)...
        assert_eq!(
            Moment::in_zone(1_794_420_249, &new_york).shown,
            "2026-11-11 13:04 EST"
        );
        // ...and 2026-07-01 12:00 UTC is summer (4 hours behind).
        assert_eq!(
            Moment::in_zone(1_782_907_200, &new_york).shown,
            "2026-07-01 08:00 EDT"
        );
        // The machine-readable time stays UTC.
        assert_eq!(
            Moment::in_zone(1_794_420_249, &new_york).machine,
            "2026-11-11T18:04:09Z"
        );
    }

    #[test]
    fn a_days_heading_has_the_year_only_when_it_is_another() {
        let utc = TimeZone::UTC;
        // 2026-11-11 18:04 UTC and the first second of 2027.
        let (at, later) = (1_794_420_249, 1_798_761_600);
        assert_eq!(time_of_day(at, &utc), "18:04");
        let words = |now| day_words(at, now, &utc);
        assert_eq!(words(at), ("Wednesday".into(), "11 November".into()));
        assert_eq!(words(later).1, "11 November 2026");
    }

    #[test]
    fn times_before_1970_show_as_the_start() {
        assert_eq!(Moment::from_epoch(-5).shown, "1970-01-01 00:00 UTC");
    }

    #[test]
    fn typed_dates_are_read_in_the_sites_zone() {
        let berlin = jiff::tz::TimeZone::get("Europe/Berlin").unwrap();
        // Winter: Berlin is one hour ahead of UTC.
        let utc = parse_local("2026-11-20T18:00", &TimeZone::UTC).unwrap();
        assert_eq!(parse_local("2026-11-20 18:00", &berlin), Some(utc - 3600));
        assert_eq!(parse_local(" 2026-11-20T18:00 ", &TimeZone::UTC), Some(utc));
        assert_eq!(input_value(utc, &TimeZone::UTC), "2026-11-20T18:00");
        for bad in ["", "soon", "2026-13-40T10:00", "20 November"] {
            assert_eq!(parse_local(bad, &TimeZone::UTC), None, "{bad}");
        }
    }
}
