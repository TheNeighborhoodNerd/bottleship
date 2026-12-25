//! The words of Network, Analytics ([`super::usage`]).

use super::usage::Span;

pub const RANGES: &str = "Time shown";
pub const DEVICE: &str = "Device";
pub const ALL_DEVICES: &str = "All devices";
pub const SHOW: &str = "Show";
pub const DOWNLOADED: &str = "Downloaded";
pub const UPLOADED: &str = "Uploaded";
pub const BUSIEST_HOUR: &str = "Busiest hour";
pub const BIGGEST_DEVICE: &str = "Biggest device";
pub const BIGGEST_APP: &str = "Biggest app";
pub const OVER_TIME: &str = "Traffic over time";
pub const DEVICES: &str = "Biggest devices";
pub const APPS: &str = "Biggest apps";
pub const HOURS: &str = "Busiest hours";
pub const APP: &str = "App";
pub const SHARE: &str = "Share";
pub const DOWN: &str = "Down";
pub const UP: &str = "Up";
pub const TOTAL: &str = "Total";
pub const REST: &str = "Everything else";
pub const QUIET: &str = "Quiet";
pub const NOTHING: &str = "None";
pub const NO_READING: &str = "no reading";
pub const NOTE: &str = "Estimates, worked out from a reading every five minutes. Devices include traffic between your own devices. Routers, switches and access points are left out, because what goes through them is already counted. Apps are containers on hosts with Ghostship, so their traffic is part of the host's own.";
pub const OFF: &str = "Network history is off.";
pub const OFF_HOW: &str = "Analytics adds up the traffic Bottleship has written down. Choose how many days to keep under ";
pub const SETTINGS: &str = "Network settings";
pub const NONE_YET: &str = "No traffic written down yet.";
pub const NONE_YET_HOW: &str =
    "It fills in as your router or controller reports each device's traffic. Not every one does.";
pub const NO_APPS: &str = "No container reported any traffic in this time.";

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

pub fn weekday(day: usize) -> &'static str {
    WEEKDAYS.get(day).copied().unwrap_or_default()
}

pub fn range(span: Span) -> &'static str {
    match span {
        Span::Day => "Last 24 hours",
        Span::Week => "Last 7 days",
        Span::Month => "Last 30 days",
    }
}

/// `21:00`.
pub fn time(hour: i8, minute: i8) -> String {
    format!("{hour:02}:{minute:02}")
}

pub fn day_time(day: usize, hour: i8, minute: i8) -> String {
    format!("{} {}", weekday(day), time(hour, minute))
}

/// The change since the same length of time before, as its mark and words.
pub fn change(now: i64, before: i64, span: Span) -> Option<String> {
    if before <= 0 {
        return None;
    }
    let percent = (i128::from(now) - i128::from(before)) * 100 / i128::from(before);
    let than = match span {
        Span::Day => "the 24 hours before",
        Span::Week => "the 7 days before",
        Span::Month => "the 30 days before",
    };
    Some(match percent {
        0 => format!("The same as {than}"),
        1.. => format!("\u{25b2} {percent}% more than {than}"),
        _ => format!("\u{25bc} {}% less than {than}", -percent),
    })
}

pub fn in_that_hour(size: &str, day: &str) -> String {
    format!("{size}, on {day}")
}

pub fn share(part: i64, whole: i64) -> String {
    let percent = i128::from(part) * 100 / i128::from(whole.max(1));
    format!("{percent}% of all traffic")
}

pub fn others(count: usize) -> String {
    format!("Others ({count})")
}

pub fn on_host(host: &str) -> String {
    format!("on {host}")
}

/// A bar's tooltip: `Sat 18:00 to 00:00`, then a line for each part.
pub fn bar(from: &str, until: &str) -> String {
    format!("{from} to {until}")
}

pub fn part(name: &str, size: &str) -> String {
    format!("{name}: {size}")
}

pub fn an_hour(size: &str) -> String {
    format!("{size} an hour")
}

pub fn busy(size: &str) -> String {
    format!("Busy, {size} an hour")
}

/// What the graph says to someone who can't see it.
pub fn graph(span: Span, total: &str) -> String {
    format!(
        "{OVER_TIME}, {}: {total} in all",
        range(span).to_lowercase()
    )
}

pub fn hours(busiest: &str) -> String {
    format!("{HOURS}: {busiest} is the busiest")
}

pub fn kept(days: i64) -> String {
    let word = if days == 1 { "day" } else { "days" };
    format!("Network history is kept for {days} {word}, so the time before that is empty.")
}

/// The drawings' own units.
pub const GRAPH_BOX: &str = "0 0 1000 208";
pub const KEY_BOX: &str = "0 0 10 10";
pub const SHARE_BOX: &str = "0 0 100 8";

/// A link's speed: "1 Gbit", "2.5 Gbit", "100 Mbit".
fn link_speed(megabits: u32) -> String {
    match megabits {
        slow @ 0..=999 => format!("{slow} Mbit"),
        fast if fast % 1000 == 0 => format!("{} Gbit", fast / 1000),
        fast => format!("{:.1} Gbit", f64::from(fast) / 1000.0),
    }
}

/// "Port 5 of core (media-box) dropped from 1 Gbit to 100 Mbit." (0.0.6):
/// the whole message.
pub fn link_slowed(switch: &str, port: &str, there: Option<&str>, from: u32, to: u32) -> String {
    // Room for the rest of the message, however long the names are.
    let short = |name: &str| name.chars().take(40).collect::<String>();
    let there = there.map_or(String::new(), |there| format!(" ({})", short(there)));
    format!(
        "Port {} of {}{there} dropped from {} to {}.",
        short(port),
        short(switch),
        link_speed(from),
        link_speed(to)
    )
}

/// "12 ports of core run slower than they did."
pub fn links_slowed(switch: &str, ports: usize) -> String {
    format!("{ports} ports of {switch} run slower than they did.")
}
