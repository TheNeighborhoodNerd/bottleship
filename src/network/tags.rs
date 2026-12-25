//! Tags on network devices, made like the tags of status checks
//! ([`crate::uptime::groups`]): a name and one of the theme's colour names.
//! A device may have any number. Only admin pages read them.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension};

use crate::uptime::groups::{COLOURS, MOST, MOST_NAME_CHARS, Refused, Tag};

/// The tags some device has, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<Tag>> {
    db.prepare(
        "SELECT id, name, color FROM network_tags
          WHERE id IN (SELECT tag_id FROM network_tag_members)
          ORDER BY name COLLATE NOCASE, id",
    )?
    .query_map([], |row| {
        Ok(Tag {
            id: row.get(0)?,
            name: row.get(1)?,
            colour: row.get(2)?,
        })
    })?
    .collect()
}

/// Every device's tags.
pub fn memberships(db: &Connection) -> rusqlite::Result<HashMap<String, Vec<i64>>> {
    let mut all: HashMap<String, Vec<i64>> = HashMap::new();
    let mut statement = db.prepare("SELECT mac, tag_id FROM network_tag_members")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    for row in rows {
        let (mac, tag): (String, i64) = row?;
        all.entry(mac).or_default().push(tag);
    }
    Ok(all)
}

/// Sets a device's tags: the ones ticked, and a new one when its name is
/// given (a name already there is that tag). Refused, the device keeps what
/// it had only if the caller drops its transaction.
pub fn set(
    db: &Connection,
    mac: &str,
    ticked: &[i64],
    new_name: &str,
    colour: &str,
) -> rusqlite::Result<Result<(), Refused>> {
    db.execute("DELETE FROM network_tag_members WHERE mac = ?1", [mac])?;
    for tag in ticked {
        db.execute(
            "INSERT OR IGNORE INTO network_tag_members (mac, tag_id)
             SELECT ?1, id FROM network_tags WHERE id = ?2",
            (mac, tag),
        )?;
    }
    drop_unused(db)?;
    let name = new_name.trim();
    if name.is_empty() {
        return Ok(Ok(()));
    }
    if name.chars().count() > MOST_NAME_CHARS
        || name
            .chars()
            .any(|c| c.is_control() || crate::integrations::devices::invisible(c))
    {
        return Ok(Err(Refused::NameMissing));
    }
    let there: Option<i64> = db
        .query_row(
            "SELECT id FROM network_tags WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .optional()?;
    let id = if let Some(id) = there {
        id
    } else {
        if !COLOURS.contains(&colour) {
            return Ok(Err(Refused::BadColour));
        }
        let count: i64 = db.query_row("SELECT count(*) FROM network_tags", [], |row| row.get(0))?;
        if count >= MOST {
            return Ok(Err(Refused::TooMany));
        }
        db.execute(
            "INSERT INTO network_tags (name, color) VALUES (?1, ?2)",
            (name, colour),
        )?;
        db.last_insert_rowid()
    };
    db.execute(
        "INSERT OR IGNORE INTO network_tag_members (mac, tag_id) VALUES (?1, ?2)",
        (mac, id),
    )?;
    Ok(Ok(()))
}

/// Removes the tags no device has.
pub fn drop_unused(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM network_tags WHERE id NOT IN (SELECT tag_id FROM network_tag_members)",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const A: &str = "02:00:00:00:00:01";

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        db.execute(
            "INSERT INTO network_devices (mac, known, first_seen, last_seen) VALUES (?1, 0, 1, 1)",
            [A],
        )
        .unwrap();
        db
    }

    #[test]
    fn a_device_takes_several_tags_and_unused_ones_go() {
        let db = db();
        set(&db, A, &[], "Attic", "teal").unwrap().unwrap();
        let attic = list(&db).unwrap()[0].id;
        set(&db, A, &[attic, 999], "backup", "red")
            .unwrap()
            .unwrap();
        // A name already there is that tag, whatever colour is picked.
        set(&db, A, &[attic], "ATTIC", "red").unwrap().unwrap();
        let tags = list(&db).unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].colour, "teal");
        assert_eq!(memberships(&db).unwrap()[A], [attic]);
        assert_eq!(
            set(&db, A, &[], "new", "plaid").unwrap(),
            Err(Refused::BadColour)
        );
        crate::network::forget(&db, A).unwrap();
        assert!(list(&db).unwrap().is_empty());
    }
}
