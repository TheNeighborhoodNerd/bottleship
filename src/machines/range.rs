//! How far back a machine's graphs go: an hour, six hours, a day or a week.
//! The longer ones are thinned, so a week of readings every few seconds is
//! a few hundred points on a page and not sixty thousand.

/// A time range for the graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Hour,
    SixHours,
    Day,
    Week,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::Hour, Range::SixHours, Range::Day, Range::Week];

    /// The word in a page address.
    pub fn key(self) -> &'static str {
        match self {
            Range::Hour => "hour",
            Range::SixHours => "six",
            Range::Day => "day",
            Range::Week => "week",
        }
    }

    /// From the address's `range`; anything not understood is a day.
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|range| range.key() == key)
            .unwrap_or(Range::Day)
    }

    /// How many seconds back it goes.
    pub fn seconds(self) -> i64 {
        match self {
            Range::Hour => 3600,
            Range::SixHours => 6 * 3600,
            Range::Day => 24 * 3600,
            Range::Week => 7 * 24 * 3600,
        }
    }

    /// The length of the slices the readings are thinned to one each of
    /// (seconds); an hour is kept whole.
    pub fn bucket(self) -> i64 {
        match self {
            Range::Hour => 1,
            Range::SixHours => 60,
            Range::Day => 180,
            Range::Week => 900,
        }
    }
}
