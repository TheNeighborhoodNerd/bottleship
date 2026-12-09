//! The words of a widget's history page (step 49b), kept here like
//! Ghostship's (`machines::words`).

use super::shown;

pub const TITLE: &str = "History";
pub const LINK: &str = "History";
pub const INTRO: &str = "The numbers this widget's app reports, such as how many items or the total of a speed, over time. Every reading is kept 7 days, then a daily summary 90 days. Only admins see this page.";
pub const EMPTY: &str = "Nothing kept yet. Numbers are kept for widgets whose app reports a count or a total; they appear here a few minutes after the widget is first read. Widgets that show only words have no history.";
pub const DAY_HEADING: &str = "The last 24 hours";
pub const DAYS_HEADING: &str = "The last 90 days (daily averages)";
pub const FULL: &str = "Bottleship keeps at most 200 numbers across all tiles, and that limit is reached, so new numbers aren't kept, on this tile or any other. Numbers a widget no longer reports go after 7 days, and a removed widget takes its numbers with it.";
pub const NOT_ENOUGH: &str = "Not enough readings for a graph yet.";
pub const BACK: &str = "Back to the dashboard";

/// What a number is called on the page: its name, and which read of the
/// app's file it comes from when that isn't the first.
pub fn number_name(read: i64, name: &str) -> String {
    let name = if name == "count" { "How many" } else { name };
    if read == 0 {
        name.to_string()
    } else {
        format!("{name} (read {})", read + 1)
    }
}

/// The words under a graph, which are also its accessible name.
pub fn summary(title: &str, latest: f64, low: f64, high: f64) -> String {
    format!(
        "{title}: latest {}, lowest {}, highest {}",
        shown(latest),
        shown(low),
        shown(high)
    )
}

/// The page's title, for one tile.
pub fn title_for(tile: &str) -> String {
    format!("{TITLE}: {tile}")
}

/// When a graph starts and ends.
pub fn span(from: &str, to: &str) -> String {
    format!("From {from} to {to}")
}
