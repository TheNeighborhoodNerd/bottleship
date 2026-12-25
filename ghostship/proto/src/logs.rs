//! Searching a container's log over a time window, answered in pages (C1,
//! spec 3.5).

use serde::{Deserialize, Serialize};

use crate::LogLine;

/// Ghostship answers [`LogsRangeRequest`] (allowed by `logs`).
pub const FEATURE_LOG_SEARCH: &str = "log_search";
/// Ghostship reads [`LogsRangeRequest::regex`] (C6 Task 8). Only sent to one that lists it: an
/// older one refuses a request with a field it doesn't know.
pub const FEATURE_LOG_REGEX: &str = "log_regex";
/// Ghostship reads [`LogsRangeRequest::bars`] and answers [`LogsPage::counts`] (C6 Task 7,
/// Dozzle's log volume chart).
pub const FEATURE_LOG_COUNTS: &str = "log_counts";
/// Hide the lines that match the search, and read only one of the two streams.
pub const FEATURE_LOG_FILTERS: &str = "log_filters";

/// `LogsRangeRequest::stream`: both streams.
pub const STREAM_BOTH: u8 = 0;
/// Only the normal output (stdout).
pub const STREAM_OUT: u8 = 1;
/// Only the error output (stderr).
pub const STREAM_ERR: u8 = 2;
/// The most bars asked for (Dozzle: 10 to 240; 120 keeps the last page small).
pub const MAX_BARS: u32 = 120;
/// The only bar widths, in seconds, so bars fall on round clock times (Dozzle's list).
pub const BAR_WIDTHS_S: [i64; 18] = [
    1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400,
];
/// The most log lines read for one search.
pub const MAX_LOG_SCAN: u32 = 20_000;
/// The most log bytes read for one search.
pub const MAX_LOG_SCAN_BYTES: usize = 16 * 1024 * 1024;
/// The most pages in one answer.
pub const MAX_LOG_PAGES: u32 = 64;
/// The longest search text.
pub const MAX_CONTAINS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogsRangeRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
    pub since_ns: i64,
    pub until_ns: i64,
    /// Plain text, as typed: Ghostship applies smart case (all lower case
    /// ignores case; any capital letter matches case exactly).
    pub contains: String,
    /// The most matching lines wanted (newest kept).
    pub most: u32,
    /// `contains` is a regular expression (smart case too; at most 1 MiB compiled). Left out
    /// of the message when false, so older Ghostships still read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub regex: bool,
    /// How many bars of matching lines over the window to count (0: none). Only sent to a
    /// Ghostship with [`FEATURE_LOG_COUNTS`]; left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bars: u32,
    /// Keep the lines that do NOT match `contains` (nothing is hidden when `contains` is
    /// empty). Only sent to a Ghostship with [`FEATURE_LOG_FILTERS`]; left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invert: bool,
    /// [`STREAM_BOTH`], [`STREAM_OUT`] or [`STREAM_ERR`]. Only sent to a Ghostship with
    /// [`FEATURE_LOG_FILTERS`]; left out when both.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub stream: u8,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Matching lines counted per bar: bar `i` starts at `start_ns + i * width_s` seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogCounts {
    pub start_ns: i64,
    pub width_s: i64,
    /// `[lines, errors]` per bar.
    pub bars: Vec<[u32; 2]>,
}

/// Counts `points` (time, is an error) into about `bars` bars of a width from
/// [`BAR_WIDTHS_S`], from `since_ns` (or the oldest point when 0) to `until_ns`.
pub fn count_bars(
    points: &[(i64, bool)],
    since_ns: i64,
    until_ns: i64,
    bars: u32,
) -> Option<LogCounts> {
    const NS: i64 = 1_000_000_000;
    let oldest = points.iter().map(|(at, _)| *at).min()?;
    let from = if since_ns > 0 { since_ns } else { oldest };
    let to = until_ns.max(from.saturating_add(NS));
    let span_s = (to - from).div_euclid(NS).max(1);
    let want = i64::from(bars.clamp(10, MAX_BARS));
    // Both sides are positive here; `div_ceil` is unstable on signed integers.
    let ceil = |a: i64, b: i64| (a + b - 1) / b;
    let width_s = BAR_WIDTHS_S
        .into_iter()
        .find(|width| ceil(span_s, *width) <= want)
        .unwrap_or_else(|| ceil(span_s, want).max(86_400));
    let start_s = from
        .div_euclid(NS)
        .div_euclid(width_s)
        .saturating_mul(width_s);
    let count = (to.div_euclid(NS) - start_s)
        .div_euclid(width_s)
        .saturating_add(1);
    let count = usize::try_from(count.clamp(1, i64::from(MAX_BARS) + 1)).unwrap_or(1);
    let mut out = vec![[0u32; 2]; count];
    for (at, error) in points {
        let index = (at.div_euclid(NS) - start_s).div_euclid(width_s);
        if let Some(bar) = usize::try_from(index).ok().and_then(|i| out.get_mut(i)) {
            bar[0] = bar[0].saturating_add(1);
            if *error {
                bar[1] = bar[1].saturating_add(1);
            }
        }
    }
    Some(LogCounts {
        start_ns: start_s.saturating_mul(NS),
        width_s,
        bars: out,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogsPage {
    pub id: u64,
    pub page: u32,
    pub last: bool,
    /// Lines read, matched or not.
    pub scanned: u32,
    /// Something was left out (more than `most` matched, or a limit was met).
    pub cut: bool,
    /// The time of the oldest line read, on the last page only: how far back
    /// the search reached.
    #[serde(default)]
    pub oldest_ns: Option<i64>,
    pub lines: Vec<LogLine>,
    /// On the last page, when [`LogsRangeRequest::bars`] asked for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<LogCounts>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn page_without_oldest_still_parses() {
        let page: LogsPage = serde_json::from_str(
            r#"{"id":1,"page":0,"last":true,"scanned":3,"cut":false,"lines":[]}"#,
        )
        .unwrap();
        assert_eq!(page.oldest_ns, None);
    }

    #[test]
    fn bars_fall_on_round_times() {
        const NS: i64 = 1_000_000_000;
        // An hour from 10:00:07, asked for 60 bars: one-minute bars from 10:00:00.
        let since = (36_000 + 7) * NS;
        let until = since + 3600 * NS;
        let points = [
            (since, false),
            (since + 61 * NS, true),
            (since + 62 * NS, false),
        ];
        let counts = count_bars(&points, since, until, 60).unwrap();
        assert_eq!(counts.width_s, 60);
        assert_eq!(counts.start_ns, 36_000 * NS);
        assert_eq!(counts.bars[0], [1, 0]);
        assert_eq!(counts.bars[1], [2, 1]);
        assert!(counts.bars.len() <= MAX_BARS as usize + 1);
        assert_eq!(count_bars(&[], since, until, 60), None);
        // Everything kept: from the oldest line.
        let counts = count_bars(&points, 0, until, 60).unwrap();
        assert_eq!(counts.start_ns, 36_000 * NS);
    }

    #[test]
    fn new_fields_stay_out_when_unused() {
        let asked = LogsRangeRequest {
            id: 1,
            at: 0,
            container: "web".into(),
            since_ns: 0,
            until_ns: 1,
            contains: String::new(),
            most: 5,
            regex: false,
            bars: 0,
            invert: false,
            stream: STREAM_BOTH,
        };
        let json = serde_json::to_string(&asked).unwrap();
        assert!(
            !json.contains("regex")
                && !json.contains("bars")
                && !json.contains("invert")
                && !json.contains("stream"),
            "{json}"
        );
    }

    #[test]
    fn request_refuses_unknown_fields() {
        assert!(serde_json::from_str::<LogsRangeRequest>(
            r#"{"id":1,"at":0,"container":"web","since_ns":0,"until_ns":1,"contains":"","most":5,"nope":true}"#
        )
        .is_err());
    }
}
