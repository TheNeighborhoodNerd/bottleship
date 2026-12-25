//! What the Graphs page says about graphs from Prometheus and Grafana
//! (0.0.6).

use crate::integrations::queries::Shown;
use crate::machines::range::Range;
use crate::machines::words::range_label;

pub const LEAD: &str = "Draw anything your Prometheus or Grafana keeps.";
pub const CHIPS: &str = "Saved graphs";
pub const OWN: &str = "Bottleship's readings";
pub const NEW: &str = "+ New graph";
pub const FROM: &str = "From";
pub const WHAT: &str = "What to draw";
pub const TIME: &str = "Time";
pub const SHOWN_AS: &str = "Shown as";
pub const DRAW: &str = "Draw";
pub const NOT_SURE: &str = "Not sure what to type?";
pub const PICK: &str = "Pick from the names it has";
pub const NONE: &str = "Connect your Prometheus or Grafana first";
pub const NONE_HOW: &str = "Add it as an app. Prometheus usually needs no key; for Grafana, make a service account with the role Viewer and use its token.";
pub const NONE_LINK: &str = "Open Settings, Apps";
pub const NOTHING: &str = "Nothing in this time";
pub const NOTHING_HOW: &str =
    "It answered, but without any numbers. Try a longer time, or check the names in the query.";
pub const NO_PROMETHEUS: &str = "This Grafana has no Prometheus to ask. Pick one of its panels.";
pub const NO_PANEL: &str = "That panel is gone, or it has nothing that can be drawn as lines.";
pub const QUERY_BAD: &str = "Type what to draw, up to 2,000 characters.";
pub const LINES: &str = "Lines";
pub const COL_NAME: &str = "Name";
pub const COL_NOW: &str = "Now";
pub const COL_AVERAGE: &str = "Average";
pub const COL_LOWEST: &str = "Lowest";
pub const COL_HIGHEST: &str = "Highest";
pub const KEEP: &str = "Keep it";
pub const NAME: &str = "Name";
pub const SAVE: &str = "Save this graph";
pub const DASHBOARD: &str = "Dashboard";
pub const PUT: &str = "Put it on a dashboard";
pub const PUT_HINT: &str = "Putting it on a dashboard saves it too. The new item is for admins only until you change that.";
pub const REMOVE: &str = "Remove this graph";
pub const PICK_TITLE: &str = "Pick what to draw";
pub const PICK_FIND: &str = "Search the names";
pub const PICK_SEARCH: &str = "Search";
pub const PICK_BOARDS: &str = "Grafana dashboards";
pub const PICK_NAMES: &str = "Names";
pub const PICK_PANELS: &str = "Panels";
pub const PICK_ABOUT: &str = "What it is";
pub const PICK_NONE: &str = "Nothing here has that name.";
pub const PICK_BACK: &str = "All dashboards and names";
pub const SAVED: &str = "Saved.";
pub const PUT_DONE: &str = "Saved, and on the dashboard for admins only.";
pub const PUT_OPEN: &str = "Open the dashboard";
pub const REMOVED: &str = "Removed.";
pub const REFUSED: &str =
    "Not saved: it needs a name of up to 60 characters and something to draw.";

/// Said after a graph that now shows something else was saved.
pub fn narrowed(items: usize) -> String {
    let what = if items == 1 {
        "1 dashboard item that shows it is".to_string()
    } else {
        format!("{items} dashboard items that show it are")
    };
    format!(
        "It now draws something else, so {what} for admins only again. Open the item's settings to change who sees it."
    )
}

pub fn shown(shown: Shown) -> &'static str {
    match shown {
        Shown::Number => "Number",
        Shown::Percent => "Percent",
        Shown::Share => "Percent (from 0 to 1)",
        Shown::Bytes => "Bytes",
        Shown::Speed => "Bytes a second",
        Shown::Seconds => "Time (from seconds)",
        Shown::Millis => "Milliseconds",
        Shown::Celsius => "Degrees Celsius",
        Shown::Watts => "Watts",
    }
}

/// "Last 24 hours".
pub fn last(range: Range) -> String {
    if range == Range::Hour {
        "Last hour".to_string()
    } else {
        format!("Last {}", range_label(range))
    }
}

pub fn most_lines(shown: usize, found: usize) -> String {
    format!("Showing the {shown} highest of {found} lines.")
}

pub fn most_names(shown: usize, found: usize) -> String {
    format!("Showing {shown} of {found}. Search to find the others.")
}

pub fn app_said(name: &str, said: &str) -> String {
    format!("{name} says: {said}")
}
