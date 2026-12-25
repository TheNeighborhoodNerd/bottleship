//! Groups and tags for status checks (#521, task 5). One group a check, any
//! number of tags. Tag colours are the theme's colour names, so every theme
//! draws them in its own colours; the tag's name is always shown as well.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension};

/// The most groups, and the most tags.
pub const MOST: i64 = 50;
/// The longest name.
pub const MOST_NAME_CHARS: usize = 40;
/// The colours a tag may have: the theme's app colour names.
pub const COLOURS: [&str; 11] = [
    "violet", "sky", "orange", "pink", "amber", "green", "blue", "red", "teal", "indigo", "lime",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    pub colour: String,
}

/// Why a group or tag wasn't made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NameMissing,
    Taken,
    TooMany,
    BadColour,
}

/// What one check belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Membership {
    pub group: Option<i64>,
    pub tags: Vec<i64>,
}

fn clean(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()
        && name.chars().count() <= MOST_NAME_CHARS
        && !name.chars().any(char::is_control))
    .then(|| name.to_string())
}

pub fn groups(db: &Connection) -> rusqlite::Result<Vec<Group>> {
    db.prepare("SELECT id, name FROM check_groups ORDER BY position, name COLLATE NOCASE, id")?
        .query_map([], |row| {
            Ok(Group {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?
        .collect()
}

pub fn tags(db: &Connection) -> rusqlite::Result<Vec<Tag>> {
    db.prepare("SELECT id, name, color FROM check_tags ORDER BY name COLLATE NOCASE, id")?
        .query_map([], |row| {
            Ok(Tag {
                id: row.get(0)?,
                name: row.get(1)?,
                colour: row.get(2)?,
            })
        })?
        .collect()
}

pub fn add_group(db: &Connection, name: &str) -> rusqlite::Result<Result<i64, Refused>> {
    let Some(name) = clean(name) else {
        return Ok(Err(Refused::NameMissing));
    };
    let count: i64 = db.query_row("SELECT count(*) FROM check_groups", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM check_groups WHERE name = ?1)",
        [&name],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Refused::Taken));
    }
    db.execute(
        "INSERT INTO check_groups (name, position) VALUES (?1, ?2)",
        (&name, count),
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

/// The group with this name, made when there isn't one (the Kuma import).
pub fn group_named(db: &Connection, name: &str) -> rusqlite::Result<Option<i64>> {
    let Some(name) = clean(name) else {
        return Ok(None);
    };
    if let Some(id) = db
        .query_row(
            "SELECT id FROM check_groups WHERE name = ?1",
            [&name],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(Some(id));
    }
    Ok(add_group(db, &name)?.ok())
}

pub fn add_tag(
    db: &Connection,
    name: &str,
    colour: &str,
) -> rusqlite::Result<Result<i64, Refused>> {
    let Some(name) = clean(name) else {
        return Ok(Err(Refused::NameMissing));
    };
    if !COLOURS.contains(&colour) {
        return Ok(Err(Refused::BadColour));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM check_tags", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM check_tags WHERE name = ?1)",
        [&name],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Refused::Taken));
    }
    db.execute(
        "INSERT INTO check_tags (name, color) VALUES (?1, ?2)",
        (&name, colour),
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

/// Deletes a group; its checks stay, ungrouped. The group's name, if it was there.
pub fn delete_group(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let name: Option<String> = db
        .query_row("SELECT name FROM check_groups WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    if name.is_some() {
        // Foreign keys may be off on a connection; do not rely on them.
        db.execute("DELETE FROM check_group_members WHERE group_id = ?1", [id])?;
        db.execute("DELETE FROM check_groups WHERE id = ?1", [id])?;
    }
    Ok(name)
}

pub fn delete_tag(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let name: Option<String> = db
        .query_row("SELECT name FROM check_tags WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    if name.is_some() {
        db.execute("DELETE FROM check_tag_members WHERE tag_id = ?1", [id])?;
        db.execute("DELETE FROM check_tags WHERE id = ?1", [id])?;
    }
    Ok(name)
}

/// Sets a check's group (none: ungrouped) and tags. `false`, and nothing
/// changed, when the check, the group or a tag doesn't exist.
pub fn assign(
    db: &Connection,
    address: &str,
    group: Option<i64>,
    tags: &[i64],
) -> rusqlite::Result<bool> {
    let exists = |sql: &str, id: &dyn rusqlite::ToSql| -> rusqlite::Result<bool> {
        db.query_row(sql, [id], |row| row.get(0))
    };
    if !exists(
        "SELECT EXISTS (SELECT 1 FROM monitors WHERE address = ?1)",
        &address,
    )? {
        return Ok(false);
    }
    if let Some(group) = group
        && !exists(
            "SELECT EXISTS (SELECT 1 FROM check_groups WHERE id = ?1)",
            &group,
        )?
    {
        return Ok(false);
    }
    for tag in tags {
        if !exists(
            "SELECT EXISTS (SELECT 1 FROM check_tags WHERE id = ?1)",
            tag,
        )? {
            return Ok(false);
        }
    }
    db.execute(
        "DELETE FROM check_group_members WHERE address = ?1",
        [address],
    )?;
    db.execute(
        "DELETE FROM check_tag_members WHERE address = ?1",
        [address],
    )?;
    if let Some(group) = group {
        db.execute(
            "INSERT INTO check_group_members (address, group_id) VALUES (?1, ?2)",
            (address, group),
        )?;
    }
    for tag in tags {
        db.execute(
            "INSERT OR IGNORE INTO check_tag_members (address, tag_id) VALUES (?1, ?2)",
            (address, tag),
        )?;
    }
    Ok(true)
}

/// Sets a heartbeat's tags (it has no group). The caller has seen that the
/// heartbeat exists; `false`, and nothing changed, when a tag doesn't.
pub fn assign_tags(db: &Connection, address: &str, tags: &[i64]) -> rusqlite::Result<bool> {
    for tag in tags {
        let there: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM check_tags WHERE id = ?1)",
            [tag],
            |row| row.get(0),
        )?;
        if !there {
            return Ok(false);
        }
    }
    db.execute(
        "DELETE FROM check_tag_members WHERE address = ?1",
        [address],
    )?;
    for tag in tags {
        db.execute(
            "INSERT OR IGNORE INTO check_tag_members (address, tag_id) VALUES (?1, ?2)",
            (address, tag),
        )?;
    }
    Ok(true)
}

/// Lets go of a deleted check.
pub fn forget(db: &Connection, address: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM check_group_members WHERE address = ?1",
        [address],
    )?;
    db.execute(
        "DELETE FROM check_tag_members WHERE address = ?1",
        [address],
    )?;
    Ok(())
}

/// What every check belongs to.
pub fn memberships(db: &Connection) -> rusqlite::Result<HashMap<String, Membership>> {
    let mut all: HashMap<String, Membership> = HashMap::new();
    let rows: Vec<(String, i64)> = db
        .prepare("SELECT address, group_id FROM check_group_members")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (address, group) in rows {
        all.entry(address).or_default().group = Some(group);
    }
    let rows: Vec<(String, i64)> = db
        .prepare("SELECT address, tag_id FROM check_tag_members ORDER BY tag_id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (address, tag) in rows {
        all.entry(address).or_default().tags.push(tag);
    }
    Ok(all)
}

/// Whether a group is down: any check in it that isn't paused is down.
/// `states` is each member's light (`Some(false)`: down; `None`: paused or
/// not known yet).
pub fn is_down(states: &[Option<bool>]) -> bool {
    states.contains(&Some(false))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO monitors (address, name, seen_at) VALUES ('https://a.lan/', 'A', 0), ('https://b.lan/', 'B', 0)",
            [],
        )
        .unwrap();
        db
    }

    #[test]
    fn names_are_plain_and_not_repeated() {
        let db = db();
        assert!(add_group(&db, "Media").unwrap().is_ok());
        assert_eq!(add_group(&db, "media").unwrap(), Err(Refused::Taken));
        assert_eq!(add_group(&db, "  ").unwrap(), Err(Refused::NameMissing));
        assert_eq!(
            add_tag(&db, "web", "plaid").unwrap(),
            Err(Refused::BadColour)
        );
        assert!(add_tag(&db, "web", "teal").unwrap().is_ok());
    }

    #[test]
    fn a_group_is_down_if_any_check_in_it_is() {
        assert!(is_down(&[Some(true), Some(false), None]));
        assert!(!is_down(&[Some(true), None]));
        assert!(!is_down(&[]));
    }

    #[test]
    fn deleting_a_group_keeps_its_checks_and_tags() {
        let db = db();
        let group = add_group(&db, "Media").unwrap().unwrap();
        let tag = add_tag(&db, "web", "teal").unwrap().unwrap();
        assert!(assign(&db, "https://a.lan/", Some(group), &[tag]).unwrap());
        assert_eq!(delete_group(&db, group).unwrap().as_deref(), Some("Media"));
        let all = memberships(&db).unwrap();
        assert_eq!(all["https://a.lan/"].group, None);
        assert_eq!(all["https://a.lan/"].tags, vec![tag]);
        let kept: i64 = db
            .query_row("SELECT count(*) FROM monitors", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 2);
    }

    #[test]
    fn assigning_something_that_is_not_there_changes_nothing() {
        let db = db();
        let group = add_group(&db, "Media").unwrap().unwrap();
        assert!(assign(&db, "https://a.lan/", Some(group), &[]).unwrap());
        assert!(!assign(&db, "https://a.lan/", Some(999), &[]).unwrap());
        assert!(!assign(&db, "https://a.lan/", None, &[999]).unwrap());
        assert!(!assign(&db, "https://nope.lan/", None, &[]).unwrap());
        assert_eq!(
            memberships(&db).unwrap()["https://a.lan/"].group,
            Some(group)
        );
    }

    #[test]
    fn a_checks_group_and_tags_follow_its_address_not_its_name() {
        let db = db();
        let group = add_group(&db, "Media").unwrap().unwrap();
        assert!(assign(&db, "https://a.lan/", Some(group), &[]).unwrap());
        db.execute(
            "UPDATE monitors SET name = 'Renamed' WHERE address = 'https://a.lan/'",
            [],
        )
        .unwrap();
        assert_eq!(
            memberships(&db).unwrap()["https://a.lan/"].group,
            Some(group)
        );
    }

    #[test]
    fn the_import_finds_or_makes_a_group_by_name() {
        let db = db();
        let one = group_named(&db, "Media").unwrap().unwrap();
        assert_eq!(group_named(&db, "media").unwrap(), Some(one));
    }
}
