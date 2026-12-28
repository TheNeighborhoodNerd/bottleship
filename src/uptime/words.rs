//! Plain text and small queries the check pages use that are not words a
//! visitor reads: what the admin log says, and a few existence checks. They
//! live here, not in `web/pages`, where every quoted word must be a `Text`.

use rusqlite::Connection;

/// What the admin log records when a check is paused.
pub fn paused_entry(name: &str) -> String {
    format!("{name}: paused")
}

/// What the admin log records when a maintenance time is added or removed.
pub fn maintenance_entry(name: &str) -> String {
    format!("maintenance: {name}")
}

/// What the admin log records when a check's group and tags change.
pub fn organised_entry(address: &str) -> String {
    format!("{address}: group and tags changed")
}

/// What the admin log records when a group or a tag is deleted.
pub fn group_entry(name: &str) -> String {
    format!("group {name}")
}

pub fn tag_entry(name: &str) -> String {
    format!("tag {name}")
}

/// The time zone's name for a hint, `UTC` when it has none.
pub const UTC: &str = "UTC";

/// Between two names in a list.
pub const LIST_JOIN: &str = ", ";
/// Between the counts in a group's heading.
pub const COUNT_JOIN: &str = " · ";

/// The classes of a tag chip: its look, and its colour when it is a known one.
pub fn tag_classes(colour: &str) -> String {
    format!("monitor-tag tag-{colour}")
}

/// There is a check with this address.
pub fn check_exists(db: &Connection, address: &str) -> bool {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM monitors WHERE address = ?1)",
        [address],
        |row| row.get(0),
    )
    .unwrap_or(false)
}

/// There is a group with this id.
pub fn group_exists(db: &Connection, id: i64) -> bool {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM check_groups WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )
    .unwrap_or(false)
}

/// Forgets where this check's alerts were going.
pub fn forget_alert_places(db: &Connection, address: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM monitor_alert_places WHERE address = ?1",
        [address],
    )
    .map(|_| ())
}

/// One past incident: which check and for how long.
pub fn incident_line(name: &str, duration: Option<&str>) -> String {
    match duration {
        Some(duration) => format!("{name}: down for {duration}"),
        None => format!("{name}: still down"),
    }
}

/// The headline over a dashboard in Default: its apps that are down by name, or
/// how many are up. Only for apps that have been checked.
pub fn day_headline(up: usize, down: &[&str], unchecked: usize) -> String {
    match (down, up) {
        ([], 1) if unchecked == 0 => "The app here is up".to_string(),
        ([], _) if unchecked == 0 => format!("All {up} apps here are up"),
        // Not "8 of 15": the rest aren't down, they are said underneath.
        ([], 1) => "1 app is up".to_string(),
        ([], _) => format!("{up} apps are up"),
        ([one], _) => format!("{one} is down"),
        ([one, two], _) => format!("{one} and {two} are down"),
        (more, _) => format!("{} apps are down", more.len()),
    }
}

/// The line under it: each app that was down in the last 24 hours and for
/// how long in all, the longest first.
pub fn day_line(down: &[(String, i64)]) -> String {
    const NAMED: usize = 3;
    if down.is_empty() {
        return "No outages seen in the last 24 hours.".to_string();
    }
    let mut said: Vec<String> = down
        .iter()
        .take(NAMED)
        .map(|(name, seconds)| format!("{name} for {}", super::duration_words(*seconds)))
        .collect();
    if down.len() > NAMED {
        said.push(format!("{} more", down.len() - NAMED));
    }
    format!("Down in the last 24 hours: {}.", said.join(", "))
}

/// Apps that no check has reached yet.
pub fn day_unchecked(count: usize) -> String {
    match count {
        1 => "1 app has not been checked yet.".to_string(),
        _ => format!("{count} apps have not been checked yet."),
    }
}
