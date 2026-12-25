//! The map as at a past time (0.0.6): what each device was connected
//! through then, beside the events and rates in [`super::history`], and the
//! moments an admin saved with a name.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, params};

use super::Listed;

/// The most moments kept.
pub const MOST_MOMENTS: i64 = 50;
/// The longest name of one.
pub const MOST_NAME: usize = 60;

pub const SHOW_AS_WAS: &str = "Show the map as it was";
pub const SHOW: &str = "Show";
pub const SAVED: &str = "Saved moments";
pub const PICK: &str = "Pick one";
pub const SAVE_THIS: &str = "Save this moment";
pub const NAME: &str = "Name";
pub const SAVE: &str = "Save";
pub const REMOVE: &str = "Remove this moment";
pub const BACK: &str = "Back to now";
pub const CHANGE: &str = "Change";
pub const HOW: &str = "Saved moments go when the network history of that day does.";
// Said by the script; `{}` is filled in there.
pub const LATER_ONE: &str = "{} was not here yet";
pub const LATER_MANY: &str = "{} devices were not here yet";
pub const MOVED_ONE: &str = "{} was connected through {}";
pub const MOVED_MANY: &str = "{} devices were connected elsewhere";
pub const LINKS_NOT_KEPT: &str =
    "Connections weren't recorded yet then, so the lines are drawn as they are now";
pub const AS_NOW: &str = "The same devices and connections as now";
pub const TOO_OLD: &str = "The network history doesn't go back that far.";
pub const NOTICE_SAVED: &str = "Moment saved.";
pub const NOTICE_REMOVED: &str = "Moment removed.";
pub const NOTICE_REFUSED: &str = "The moment wasn't saved: it needs a name of up to 60 characters and a time the network history covers, and up to 50 are kept.";

pub fn kept_for(days: i64) -> String {
    if days == 1 {
        "History is kept for 1 day.".to_string()
    } else {
        format!("History is kept for {days} days.")
    }
}

pub fn saved_log(name: &str) -> String {
    format!("Saved the network map's moment \"{name}\"")
}

pub fn removed_log(name: &str) -> String {
    format!("Removed the network map's moment \"{name}\"")
}

/// Writes what changed since the last look. A device whose connection isn't
/// known just now changes nothing: not knowing isn't having moved.
pub fn record(
    db: &Connection,
    now: i64,
    devices: &[Listed],
    fresh: impl Fn(&Listed) -> bool,
) -> rusqlite::Result<()> {
    let last = links_at(db, now)?;
    for device in devices.iter().filter(|device| fresh(device)) {
        if let Some(parent) = &device.uplink
            && last.get(&device.mac) != Some(parent)
        {
            db.execute(
                "INSERT OR REPLACE INTO network_uplinks (at, mac, parent) VALUES (?1, ?2, ?3)",
                params![now, device.mac, parent],
            )?;
        }
    }
    Ok(())
}

/// Drops what is older than `cut`, but keeps how things stood then.
pub fn tidy(db: &Connection, cut: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM network_uplinks AS old WHERE old.at < ?1 AND EXISTS
            (SELECT 1 FROM network_uplinks AS newer
              WHERE newer.mac = old.mac AND newer.at > old.at AND newer.at <= ?1)",
        [cut],
    )?;
    db.execute("DELETE FROM network_moments WHERE at < ?1", [cut])?;
    Ok(())
}

pub fn forget_all(db: &Connection) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_uplinks", [])?;
    db.execute("DELETE FROM network_moments", [])?;
    Ok(())
}

pub fn forget_device(db: &Connection, mac: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM network_uplinks WHERE mac = ?1 OR parent = ?1",
        [mac],
    )?;
    Ok(())
}

/// Each device's connection at a moment, as far as it was known by then.
fn links_at(db: &Connection, at: i64) -> rusqlite::Result<HashMap<String, String>> {
    // With MAX, SQLite takes the other columns from that same row.
    let mut ask =
        db.prepare("SELECT mac, parent, MAX(at) FROM network_uplinks WHERE at <= ?1 GROUP BY mac")?;
    ask.query_map([at], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// How the map at a moment differs from the one now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Differs {
    /// Devices first seen after it.
    pub later: Vec<String>,
    /// Devices connected through something else then, and through what.
    pub moved: BTreeMap<String, String>,
    /// Connections were being recorded by then.
    pub links_kept: bool,
}

pub fn differs(db: &Connection, at: i64) -> rusqlite::Result<Differs> {
    let mut ask = db.prepare("SELECT mac FROM network_devices WHERE first_seen > ?1")?;
    let later = ask
        .query_map([at], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let (then, latest) = (links_at(db, at)?, links_at(db, i64::MAX)?);
    Ok(Differs {
        later,
        links_kept: !then.is_empty(),
        moved: then
            .into_iter()
            .filter(|(mac, parent)| latest.get(mac) != Some(parent))
            .collect(),
    })
}

/// A moment an admin saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment {
    pub id: i64,
    pub at: i64,
    pub name: String,
}

/// The saved moments, newest first.
pub fn moments(db: &Connection) -> rusqlite::Result<Vec<Moment>> {
    let mut ask =
        db.prepare("SELECT id, at, name FROM network_moments ORDER BY at DESC, id DESC")?;
    ask.query_map([], |row| {
        Ok(Moment {
            id: row.get(0)?,
            at: row.get(1)?,
            name: row.get(2)?,
        })
    })?
    .collect()
}

/// Saves a moment; the name as kept, or `None` when it is refused.
pub fn save(db: &Connection, now: i64, at: i64, name: &str) -> rusqlite::Result<Option<String>> {
    let name: String = name
        .chars()
        .filter(|&c| !c.is_control() && !crate::integrations::devices::invisible(c))
        .collect();
    let name = name.trim();
    let days = super::history::days(db)?;
    let kept: i64 = db.query_row("SELECT COUNT(*) FROM network_moments", [], |row| row.get(0))?;
    if name.is_empty()
        || name.chars().count() > MOST_NAME
        || days == 0
        || at > now
        || at < now - days * 86_400
        || kept >= MOST_MOMENTS
    {
        return Ok(None);
    }
    db.execute(
        "INSERT INTO network_moments (at, name) VALUES (?1, ?2)",
        params![at, name],
    )?;
    Ok(Some(name.to_string()))
}

/// Removes one; its name if it was there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    db.query_row(
        "DELETE FROM network_moments WHERE id = ?1 RETURNING name",
        [id],
        |row| row.get(0),
    )
    .optional()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const DAY: i64 = 86_400;
    const PRINTER: &str = "02:00:00:00:00:01";
    const TV: &str = "02:00:00:00:00:02";
    const NEW: &str = "02:00:00:00:00:03";

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        crate::db::migrate(&mut db).unwrap();
        super::super::history::set_days(&db, 30).unwrap();
        db
    }

    fn link(db: &Connection, at: i64, mac: &str, parent: &str) {
        db.execute(
            "INSERT INTO network_uplinks (at, mac, parent) VALUES (?1, ?2, ?3)",
            params![at, mac, parent],
        )
        .unwrap();
    }

    #[test]
    fn the_past_says_what_was_elsewhere_and_not_here_yet() {
        let db = db();
        for (mac, first) in [(PRINTER, 100), (TV, 100), (NEW, 900)] {
            db.execute(
                "INSERT INTO network_devices (mac, first_seen, last_seen) VALUES (?1, ?2, 950)",
                params![mac, first],
            )
            .unwrap();
        }
        link(&db, 200, PRINTER, "switch-a");
        link(&db, 200, TV, "switch-a");
        link(&db, 600, PRINTER, "switch-b");
        let then = differs(&db, 500).unwrap();
        assert_eq!(then.later, vec![NEW]);
        assert!(then.links_kept);
        assert_eq!(then.moved.len(), 1);
        assert_eq!(then.moved[PRINTER], "switch-a");
        assert!(differs(&db, 700).unwrap().moved.is_empty());
        // Before anything was recorded it says so, not that nothing moved.
        assert!(!differs(&db, 150).unwrap().links_kept);
    }

    #[test]
    fn tidying_keeps_how_things_stood() {
        let db = db();
        link(&db, 100, PRINTER, "switch-a");
        link(&db, 200, PRINTER, "switch-b");
        link(&db, 400, PRINTER, "switch-c");
        tidy(&db, 300).unwrap();
        assert_eq!(links_at(&db, 300).unwrap()[PRINTER], "switch-b");
        assert_eq!(links_at(&db, 500).unwrap()[PRINTER], "switch-c");
        assert!(links_at(&db, 150).unwrap().is_empty());
    }

    #[test]
    fn a_moment_needs_a_name_and_a_time_that_is_kept() {
        let db = db();
        let now = 100 * DAY;
        assert_eq!(save(&db, now, now - DAY, "  ").unwrap(), None);
        assert_eq!(save(&db, now, now + 1, "Later").unwrap(), None);
        assert_eq!(save(&db, now, now - 31 * DAY, "Old").unwrap(), None);
        assert_eq!(
            save(&db, now, now - DAY, " Before the switch ").unwrap(),
            Some("Before the switch".to_string())
        );
        let one = moments(&db).unwrap().remove(0);
        assert_eq!(one.at, now - DAY);
        assert!(remove(&db, one.id).unwrap().is_some());
        assert_eq!(remove(&db, one.id).unwrap(), None);
    }
}
