//! The words the shared pieces say. Section words stay in each section's
//! own words file; these are the ones every section shares.

/// A tab or choice with a count, for screen readers and the title text.
pub fn with_count(label: &str, count: usize) -> String {
    format!("{label} {count}")
}

/// The mark on a link that leaves this section, read as words.
pub const OUT_MARK: &str = "\u{2197}";
pub const OUT_SAYS: &str = "(opens another section)";

// The shape of each state, so it is never told by colour alone.
pub const SHAPE_GOOD: &str = "\u{25cf}";
pub const SHAPE_WARNING: &str = "\u{25b2}";
pub const SHAPE_PROBLEM: &str = "\u{25a0}";
pub const SHAPE_STOPPED: &str = "\u{25cb}";
pub const SHAPE_UNKNOWN: &str = "\u{25cc}";
pub const SHAPE_PAUSED: &str = "\u{2016}";

// Levels said next to a bar's number.
pub const LEVEL_WARNING: &str = "warning";
pub const LEVEL_CRITICAL: &str = "critical";

/// A number with its level in words: "71 % (warning)".
pub fn with_level(value: &str, level: Option<super::chips::Level>) -> String {
    match level {
        None => value.to_string(),
        Some(super::chips::Level::Warning) => format!("{value} ({LEVEL_WARNING})"),
        Some(super::chips::Level::Critical) => format!("{value} ({LEVEL_CRITICAL})"),
    }
}

/// What a host's Ghostship must do before a part can show anything.
pub fn allow_in_ghostship(word: &str) -> String {
    if ghostship_proto::CODE_ONLY_WORDS.contains(&word) {
        return crate::machines::system_words::how_to_allow(word);
    }
    format!(
        "This host doesn't allow it yet. On that host, add \"{word}\" to GHOSTSHIP_ALLOW and restart Ghostship."
    )
}
pub const UPDATE_GHOSTSHIP: &str =
    "This Ghostship is older than this page. Update Ghostship on that host to see it.";
pub const PAIR_FIRST: &str = "Pair a host first: nothing has reported yet.";

/// Bytes in words, 1024 to a step: "340 KB", "1.2 GB".
pub fn bytes(value: f64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = value.max(0.0);
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", units[unit])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// A time tick: how long before the end of the chart ("-6 h", "now").
pub fn tick(before: i64) -> String {
    match before {
        ..=0 => "now".to_string(),
        1..=59 => format!("-{before} s"),
        // Half minutes, so a short chart's ticks stay apart ("-2.5 min").
        60..=599 => {
            let halves = (before + 15) / 30;
            if halves % 2 == 0 {
                format!("-{} min", halves / 2)
            } else {
                format!("-{}.5 min", halves / 2)
            }
        }
        3_600 => "-1 h".to_string(),
        600..=5_399 => format!("-{} min", (before + 30) / 60),
        5_400..=172_799 => format!("-{} h", (before + 1_800) / 3_600),
        _ => format!("-{} d", (before + 43_200) / 86_400),
    }
}

/// A time tick on an axis longer than a day: whole days ("-1 d").
pub fn tick_days(before: i64) -> String {
    format!("-{} d", ((before + 43_200) / 86_400).max(1))
}

pub const CHART_WAITING: &str = "Not enough readings yet for a chart.";

/// One line of a chart's summary.
pub fn chart_line(label: &str, average: &str, low: bool, extreme: &str) -> String {
    let word = if low { "lowest" } else { "highest" };
    format!("{label}: average {average}, {word} {extreme}")
}

/// A chart's summary: its title, then each line.
pub fn chart_summary(title: &str, lines: &[String]) -> String {
    if lines.is_empty() {
        format!("{title}: {CHART_WAITING}")
    } else {
        format!("{title}. {}", lines.join("; "))
    }
}

pub const SORT_UP: &str = "↑";
pub const SORT_DOWN: &str = "↓";
pub const SEARCH: &str = "Search";
pub const COLUMNS: &str = "Columns";
pub const PAGES: &str = "Pages";
pub const PREVIOUS: &str = "Previous";
pub const NEXT: &str = "Next";
pub const PER_PAGE: &str = "Rows a page";

/// The choice that shows every row.
pub const ALL_ROWS: &str = "All";

pub fn size_label(size: usize) -> &'static str {
    match size {
        10 => "10",
        25 => "25",
        50 => "50",
        100 => "100",
        crate::web::user_table::ALL => ALL_ROWS,
        _ => "",
    }
}

/// "Showing 26–50 of 212".
pub fn showing(first: usize, last: usize, total: usize) -> String {
    format!("Showing {first}–{last} of {total}")
}

/// "12 in all".
pub fn in_all(total: usize) -> String {
    format!("{total} in all")
}
