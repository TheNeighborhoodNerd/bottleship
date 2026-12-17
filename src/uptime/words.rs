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
