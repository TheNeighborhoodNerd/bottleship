//! How far back a machine's graphs go: an hour, six hours, a day or a week.
//! The longer ones are thinned, so a week of readings every few seconds is
//! a few hundred points on a page and not sixty thousand.

/// A time range for the graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    /// The last minute, a second apart, read live and never stored (a
    /// host's charts, only for a Ghostship that offers it).
    Live,
    Hour,
    SixHours,
    /// Twelve hours (a host's charts).
    HalfDay,
    Day,
    Week,
    /// Thirty days, drawn from the hourly figures (a host's charts).
    Month,
    /// Ninety days, drawn from the daily summaries only.
    Quarter,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::Hour, Range::SixHours, Range::Day, Range::Week];

    /// Those, and the daily-summary one (a machine's own Usage tab).
    pub const WITH_QUARTER: [Range; 5] = [
        Range::Hour,
        Range::SixHours,
        Range::Day,
        Range::Week,
        Range::Quarter,
    ];

    /// A host's charts.
    pub const HOST: [Range; 5] = [
        Range::Hour,
        Range::HalfDay,
        Range::Day,
        Range::Week,
        Range::Month,
    ];

    /// The word in a page address.
    pub fn key(self) -> &'static str {
        match self {
            Range::Live => "live",
            Range::Hour => "hour",
            Range::SixHours => "six",
            Range::HalfDay => "half",
            Range::Day => "day",
            Range::Week => "week",
            Range::Month => "month",
            Range::Quarter => "quarter",
        }
    }

    /// From the address's `range`; anything not understood is a day.
    pub fn from_key(key: &str) -> Self {
        Self::WITH_QUARTER
            .into_iter()
            .chain(Self::HOST)
            .chain([Range::Live])
            .find(|range| range.key() == key)
            .unwrap_or(Range::Day)
    }

    /// How many seconds back it goes.
    pub fn seconds(self) -> i64 {
        match self {
            Range::Live => 60,
            Range::Hour => 3600,
            Range::SixHours => 6 * 3600,
            Range::HalfDay => 12 * 3600,
            Range::Day => 24 * 3600,
            Range::Week => 7 * 24 * 3600,
            Range::Month => 30 * 24 * 3600,
            Range::Quarter => 90 * 24 * 3600,
        }
    }

    /// The length of the slices the readings are thinned to one each of
    /// (seconds); an hour is kept whole.
    pub fn bucket(self) -> i64 {
        match self {
            Range::Live | Range::Hour => 1,
            Range::SixHours => 60,
            Range::HalfDay => 120,
            Range::Day => 180,
            Range::Week => 900,
            Range::Month => 3600,
            Range::Quarter => 86_400,
        }
    }
}

/// A stretch of time the viewer picked (a from and a to), instead of one of
/// the ready-made ranges. It only reaches into the readings kept whole, so
/// never further back than a week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Custom {
    pub since: i64,
    pub until: i64,
}

impl Custom {
    /// The shortest stretch worth drawing (seconds).
    pub const LEAST: i64 = 300;
    /// The longest, and how far back it may start (seconds).
    pub const MOST: i64 = 7 * 24 * 3600;

    /// From the address's `from` and `to`: each is a count of seconds (what
    /// dragging on a graph sends) or a date and time as a date box writes it
    /// (`2026-12-11T20:30`, read in `zone`). Anything odd, too short, too
    /// long, in the future or older than a week is not a window at all.
    pub fn from_query(from: &str, to: &str, zone: &jiff::tz::TimeZone, now: i64) -> Option<Self> {
        let since = moment(from, zone)?;
        let until = moment(to, zone)?.min(now);
        let fits = until - since >= Self::LEAST
            && until - since <= Self::MOST
            && since >= now - Self::MOST;
        fits.then_some(Self { since, until })
    }

    /// How far apart the readings drawn are kept, by how long the stretch is.
    pub fn bucket(self) -> i64 {
        match self.until - self.since {
            0..=3600 => Range::Hour.bucket(),
            3601..=21_600 => Range::SixHours.bucket(),
            21_601..=86_400 => Range::Day.bucket(),
            _ => Range::Week.bucket(),
        }
    }
}

fn moment(text: &str, zone: &jiff::tz::TimeZone) -> Option<i64> {
    let text = text.trim();
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) && text.len() <= 11 {
        return text.parse().ok();
    }
    let local: jiff::civil::DateTime = text.parse().ok()?;
    local
        .to_zoned_datetime(zone.clone())
        .ok()
        .map(|zoned| zoned.timestamp().as_second())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod custom_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn seconds_and_date_boxes_both_make_a_window() {
        let utc = jiff::tz::TimeZone::UTC;
        let by_seconds = Custom::from_query("1799990000", "1799995000", &utc, NOW).unwrap();
        assert_eq!(
            (by_seconds.since, by_seconds.until),
            (1_799_990_000, 1_799_995_000)
        );
        let by_boxes = Custom::from_query("2027-01-15T07:00", "2027-01-15T08:00", &utc, NOW);
        assert_eq!(by_boxes.map(|c| c.until - c.since), Some(3600));
    }

    #[test]
    fn a_date_box_is_read_in_the_zone_given() {
        let la = jiff::tz::TimeZone::get("America/Los_Angeles").unwrap();
        let utc = jiff::tz::TimeZone::UTC;
        let a =
            Custom::from_query("2027-01-15T07:00", "2027-01-15T08:00", &la, NOW + 86_400).unwrap();
        let b = Custom::from_query("2027-01-15T07:00", "2027-01-15T08:00", &utc, NOW + 86_400);
        assert_eq!(a.since - b.unwrap().since, 8 * 3600);
    }

    #[test]
    fn odd_windows_are_no_window() {
        let utc = jiff::tz::TimeZone::UTC;
        for (from, to) in [
            ("", ""),
            ("nonsense", "1799995000"),
            ("1799995000", "1799990000"),
            ("1799990000", "1799990100"),
            ("1700000000", "1799990000"),
            ("1799000000", "1799990000"),
            ("99999999999999", "1"),
        ] {
            assert_eq!(Custom::from_query(from, to, &utc, NOW), None, "{from} {to}");
        }
    }

    #[test]
    fn the_end_never_reaches_past_now() {
        let utc = jiff::tz::TimeZone::UTC;
        let window = Custom::from_query("1799990000", "1900000000", &utc, NOW).unwrap();
        assert_eq!(window.until, NOW);
    }

    #[test]
    fn longer_stretches_are_thinned_more() {
        let utc = jiff::tz::TimeZone::UTC;
        let bucket = |seconds: i64| {
            Custom::from_query(
                &(NOW - 1 - seconds).to_string(),
                &(NOW - 1).to_string(),
                &utc,
                NOW,
            )
            .unwrap()
            .bucket()
        };
        assert!(bucket(1800) < bucket(4 * 3600));
        assert!(bucket(4 * 3600) < bucket(20 * 3600));
        assert!(bucket(20 * 3600) < bucket(3 * 86_400));
    }
}
