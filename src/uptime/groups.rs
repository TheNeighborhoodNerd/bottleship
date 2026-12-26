//! Groups and tags for status checks (#521, task 5). One group a check, any
//! number of tags. A group may sit inside another: a name is new only among
//! the groups beside it, and each parent keeps its own order. Tag colours are the theme's colour names, so every theme
//! draws them in its own colours; the tag's name is always shown as well.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension};

/// The most tags.
pub const MOST: i64 = 50;
/// The most groups: an import brings every level of its own.
pub const MOST_GROUPS: i64 = 200;
/// How many levels of groups there may be, one inside the next.
pub const MOST_DEPTH: usize = 10;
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
    /// The group this one sits inside.
    pub parent: Option<i64>,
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
    /// It would be more than [`MOST_DEPTH`] levels down.
    TooDeep,
    /// The group (or the one it should go inside) isn't there, or it would
    /// end up inside itself.
    NotThere,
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

/// Every group, each followed by the groups inside it, in their own order.
pub fn groups(db: &Connection) -> rusqlite::Result<Vec<Group>> {
    let all: Vec<Group> = db
        .prepare(
            "SELECT id, name, parent_id FROM check_groups
             ORDER BY position, name COLLATE NOCASE, id",
        )?
        .query_map([], |row| {
            Ok(Group {
                id: row.get(0)?,
                name: row.get(1)?,
                parent: row.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(in_tree_order(all))
}

/// Depth first. A group whose parent isn't there, or that hangs from itself,
/// is shown at the top rather than lost.
fn in_tree_order(mut all: Vec<Group>) -> Vec<Group> {
    let ids: HashSet<i64> = all.iter().map(|group| group.id).collect();
    for group in &mut all {
        group.parent = group.parent.filter(|parent| ids.contains(parent));
    }
    let mut ordered = Vec::with_capacity(all.len());
    let mut taken = HashSet::new();
    fn take(of: &Group, all: &[Group], taken: &mut HashSet<i64>, ordered: &mut Vec<Group>) {
        if !taken.insert(of.id) {
            return;
        }
        ordered.push(of.clone());
        for child in all.iter().filter(|group| group.parent == Some(of.id)) {
            take(child, all, taken, ordered);
        }
    }
    for top in all.iter().filter(|group| group.parent.is_none()) {
        take(top, &all, &mut taken, &mut ordered);
    }
    let lost: Vec<Group> = all
        .iter()
        .filter(|group| !taken.contains(&group.id))
        .cloned()
        .collect();
    for mut group in lost {
        if !taken.contains(&group.id) {
            group.parent = None;
            take(&group, &all, &mut taken, &mut ordered);
        }
    }
    ordered
}

/// A group and every group inside it, however deep.
pub fn and_inside(all: &[Group], id: i64) -> Vec<i64> {
    let mut found = vec![id];
    let mut next = 0;
    while let Some(&of) = found.get(next) {
        for group in all.iter().filter(|group| group.parent == Some(of)) {
            if !found.contains(&group.id) {
                found.push(group.id);
            }
        }
        next += 1;
    }
    found
}

/// The groups named and every group inside them: what a maintenance time or
/// anything else said of a group covers.
pub fn covered(db: &Connection, named: &[i64]) -> rusqlite::Result<Vec<i64>> {
    if named.is_empty() {
        return Ok(Vec::new());
    }
    let all = groups(db)?;
    let mut found: Vec<i64> = named.iter().flat_map(|id| and_inside(&all, *id)).collect();
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

/// How many groups a group sits in, itself counted: 1 at the top.
pub fn depth(all: &[Group], id: i64) -> usize {
    let mut depth = 0;
    let mut at = Some(id);
    while let Some(here) = at
        && depth <= MOST_DEPTH
    {
        depth += 1;
        at = all
            .iter()
            .find(|group| group.id == here)
            .and_then(|group| group.parent);
    }
    depth
}

/// The names from the top down to this group ("House / Cellar"), which tells
/// two groups of one name apart.
pub fn path(all: &[Group], id: i64) -> String {
    let mut names = Vec::new();
    let mut at = Some(id);
    while let Some(here) = at
        && names.len() <= MOST_DEPTH
        && let Some(group) = all.iter().find(|group| group.id == here)
    {
        names.push(group.name.as_str());
        at = group.parent;
    }
    names.reverse();
    names.join(" / ")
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

/// Whether another group beside these already has the name.
fn taken(
    db: &Connection,
    name: &str,
    parent: Option<i64>,
    but: Option<i64>,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM check_groups
          WHERE name = ?1 AND parent_id IS ?2 AND id IS NOT ?3)",
        (name, parent, but),
        |row| row.get(0),
    )
}

fn next_position(db: &Connection, parent: Option<i64>) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT IFNULL(MAX(position), -1) + 1 FROM check_groups WHERE parent_id IS ?1",
        [parent],
        |row| row.get(0),
    )
}

/// A new group, last among those beside it.
pub fn add_group(
    db: &Connection,
    name: &str,
    parent: Option<i64>,
) -> rusqlite::Result<Result<i64, Refused>> {
    let Some(name) = clean(name) else {
        return Ok(Err(Refused::NameMissing));
    };
    let all = groups(db)?;
    if all.len() as i64 >= MOST_GROUPS {
        return Ok(Err(Refused::TooMany));
    }
    if let Some(parent) = parent {
        if !all.iter().any(|group| group.id == parent) {
            return Ok(Err(Refused::NotThere));
        }
        if depth(&all, parent) >= MOST_DEPTH {
            return Ok(Err(Refused::TooDeep));
        }
    }
    if taken(db, &name, parent, None)? {
        return Ok(Err(Refused::Taken));
    }
    db.execute(
        "INSERT INTO check_groups (name, position, parent_id) VALUES (?1, ?2, ?3)",
        (&name, next_position(db, parent)?, parent),
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

/// The group at the end of these names, outermost first, making any that
/// aren't there (the Kuma import). A name too long or with control characters
/// is cut and cleaned. Stops at the deepest group it could make.
pub fn group_path(db: &Connection, names: &[&str]) -> rusqlite::Result<Option<i64>> {
    let mut parent = None;
    for name in names.iter().take(MOST_DEPTH) {
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(MOST_NAME_CHARS)
            .collect();
        let Some(name) = clean(&name) else {
            continue;
        };
        let there: Option<i64> = db
            .query_row(
                "SELECT id FROM check_groups WHERE name = ?1 AND parent_id IS ?2",
                (&name, parent),
                |row| row.get(0),
            )
            .optional()?;
        parent = match there {
            Some(id) => Some(id),
            None => match add_group(db, &name, parent)? {
                Ok(id) => Some(id),
                Err(_) => break,
            },
        };
    }
    Ok(parent)
}

/// A group's new name, which must be new among those beside it.
pub fn rename(db: &Connection, id: i64, name: &str) -> rusqlite::Result<Result<(), Refused>> {
    let Some(name) = clean(name) else {
        return Ok(Err(Refused::NameMissing));
    };
    let all = groups(db)?;
    let Some(group) = all.iter().find(|group| group.id == id) else {
        return Ok(Err(Refused::NotThere));
    };
    if taken(db, &name, group.parent, Some(id))? {
        return Ok(Err(Refused::Taken));
    }
    db.execute(
        "UPDATE check_groups SET name = ?2 WHERE id = ?1",
        (id, &name),
    )?;
    Ok(Ok(()))
}

/// Puts the groups inside `parent` in this order.
fn renumber(db: &Connection, order: &[i64]) -> rusqlite::Result<()> {
    for (position, id) in order.iter().enumerate() {
        db.execute(
            "UPDATE check_groups SET position = ?2 WHERE id = ?1",
            (id, position as i64),
        )?;
    }
    Ok(())
}

fn beside(all: &[Group], parent: Option<i64>) -> Vec<i64> {
    all.iter()
        .filter(|group| group.parent == parent)
        .map(|group| group.id)
        .collect()
}

/// One place earlier or later among the groups beside it. `false` when there
/// is no such group; at the end already, nothing changes.
pub fn step(db: &Connection, id: i64, up: bool) -> rusqlite::Result<bool> {
    let all = groups(db)?;
    let Some(group) = all.iter().find(|group| group.id == id) else {
        return Ok(false);
    };
    let mut order = beside(&all, group.parent);
    if let Some(at) = order.iter().position(|other| *other == id) {
        let to = if up {
            at.saturating_sub(1)
        } else {
            (at + 1).min(order.len() - 1)
        };
        order.swap(at, to);
    }
    renumber(db, &order)?;
    Ok(true)
}

/// Moves a group inside `parent` (none: to the top), before the group
/// `before` there, or last.
pub fn place(
    db: &Connection,
    id: i64,
    parent: Option<i64>,
    before: Option<i64>,
) -> rusqlite::Result<Result<(), Refused>> {
    let all = groups(db)?;
    let Some(group) = all.iter().find(|group| group.id == id) else {
        return Ok(Err(Refused::NotThere));
    };
    let inside = and_inside(&all, id);
    if let Some(parent) = parent {
        if inside.contains(&parent) || !all.iter().any(|group| group.id == parent) {
            return Ok(Err(Refused::NotThere));
        }
        // The moved group brings its own levels with it.
        let below = inside
            .iter()
            .map(|each| depth(&all, *each))
            .max()
            .unwrap_or(1);
        let levels = below.saturating_sub(depth(&all, id)) + 1;
        if depth(&all, parent) + levels > MOST_DEPTH {
            return Ok(Err(Refused::TooDeep));
        }
    }
    if taken(db, &group.name, parent, Some(id))? {
        return Ok(Err(Refused::Taken));
    }
    let mut order: Vec<i64> = beside(&all, parent)
        .into_iter()
        .filter(|other| *other != id)
        .collect();
    let at = before
        .and_then(|before| order.iter().position(|other| *other == before))
        .unwrap_or(order.len());
    order.insert(at, id);
    db.execute(
        "UPDATE check_groups SET parent_id = ?2 WHERE id = ?1",
        (id, parent),
    )?;
    renumber(db, &order)?;
    Ok(Ok(()))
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

/// Deletes a group. Its checks and the groups inside it move up to the group
/// it sat in, or out of any group. A group moving up to one of the same name
/// gets a number after its own. The deleted group's name, if it was there.
pub fn delete_group(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let all = groups(db)?;
    let Some(group) = all.iter().find(|group| group.id == id) else {
        return Ok(None);
    };
    // Foreign keys may be off on a connection; do not rely on them.
    match group.parent {
        Some(parent) => db.execute(
            "UPDATE check_group_members SET group_id = ?2 WHERE group_id = ?1",
            (id, parent),
        )?,
        None => db.execute("DELETE FROM check_group_members WHERE group_id = ?1", [id])?,
    };
    // Its number may be given to the next group made, which no maintenance
    // time chose.
    db.execute(
        "DELETE FROM check_maintenance_targets WHERE group_id = ?1",
        [id],
    )?;
    let order = beside(&all, group.parent);
    let children = beside(&all, Some(id));
    // Its own name is freed first, so a child may take it: under one no group
    // can have (a control character is refused). The groups inside then move
    // while it is still there. Deleting it under them would set their parent
    // to none for a moment, where their name may be taken.
    db.execute(
        "UPDATE check_groups SET name = ?2 WHERE id = ?1",
        (id, "\u{1}deleted"),
    )?;
    for child in &children {
        let Some(child) = all.iter().find(|group| group.id == *child) else {
            continue;
        };
        let mut name = child.name.clone();
        let mut number = 1;
        while taken(db, &name, group.parent, Some(child.id))? {
            number += 1;
            let after = format!(" {number}");
            let keep = MOST_NAME_CHARS - after.chars().count();
            name = child.name.chars().take(keep).chain(after.chars()).collect();
        }
        db.execute(
            "UPDATE check_groups SET name = ?2, parent_id = ?3 WHERE id = ?1",
            (child.id, &name, group.parent),
        )?;
    }
    db.execute("DELETE FROM check_groups WHERE id = ?1", [id])?;
    // They take its place in the order.
    let order: Vec<i64> = order
        .into_iter()
        .flat_map(|other| {
            if other == id {
                children.clone()
            } else {
                vec![other]
            }
        })
        .collect();
    renumber(db, &order)?;
    Ok(Some(group.name.clone()))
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

/// Puts a check in a group (none: out of any), keeping its tags. `false`,
/// and nothing changed, when the check or the group doesn't exist.
pub fn move_check(db: &Connection, address: &str, group: Option<i64>) -> rusqlite::Result<bool> {
    let tags: Vec<i64> = db
        .prepare("SELECT tag_id FROM check_tag_members WHERE address = ?1")?
        .query_map([address], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    assign(db, address, group, &tags)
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
        // Checked here as they are in the app.
        db.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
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
        assert!(add_group(&db, "Media", None).unwrap().is_ok());
        assert_eq!(add_group(&db, "media", None).unwrap(), Err(Refused::Taken));
        assert_eq!(
            add_group(&db, "  ", None).unwrap(),
            Err(Refused::NameMissing)
        );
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
        let group = add_group(&db, "Media", None).unwrap().unwrap();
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
        let group = add_group(&db, "Media", None).unwrap().unwrap();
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
        let group = add_group(&db, "Media", None).unwrap().unwrap();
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
    fn the_import_finds_or_makes_every_level_by_name() {
        let db = db();
        let cellar = group_path(&db, &["House", "Cellar"]).unwrap().unwrap();
        assert_eq!(group_path(&db, &["house", "cellar"]).unwrap(), Some(cellar));
        let other = group_path(&db, &["Shed", "Cellar"]).unwrap().unwrap();
        assert_ne!(cellar, other, "one name under two parents stays two");
        let all = groups(&db).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(path(&all, cellar), "House / Cellar");
        assert_eq!(path(&all, other), "Shed / Cellar");
        let long = group_path(&db, &[&"x".repeat(60)]).unwrap().unwrap();
        assert_eq!(
            path(&groups(&db).unwrap(), long).chars().count(),
            MOST_NAME_CHARS
        );
    }

    fn names(db: &Connection) -> Vec<String> {
        let all = groups(db).unwrap();
        all.iter().map(|group| path(&all, group.id)).collect()
    }

    #[test]
    fn groups_are_ordered_and_moved_among_those_beside_them() {
        let db = db();
        let one = add_group(&db, "One", None).unwrap().unwrap();
        let two = add_group(&db, "Two", None).unwrap().unwrap();
        let in_one = add_group(&db, "In", Some(one)).unwrap().unwrap();
        assert_eq!(names(&db), ["One", "One / In", "Two"]);
        assert!(step(&db, two, true).unwrap());
        assert_eq!(names(&db), ["Two", "One", "One / In"]);
        assert!(
            step(&db, two, true).unwrap(),
            "already first: nothing changes"
        );
        assert_eq!(names(&db), ["Two", "One", "One / In"]);
        assert_eq!(
            place(&db, one, Some(in_one), None).unwrap(),
            Err(Refused::NotThere)
        );
        assert_eq!(
            place(&db, one, Some(one), None).unwrap(),
            Err(Refused::NotThere)
        );
        assert_eq!(place(&db, one, None, Some(two)).unwrap(), Ok(()));
        assert_eq!(names(&db), ["One", "One / In", "Two"]);
        assert_eq!(place(&db, two, Some(one), Some(in_one)).unwrap(), Ok(()));
        assert_eq!(names(&db), ["One", "One / Two", "One / In"]);
        assert_eq!(rename(&db, two, "in").unwrap(), Err(Refused::Taken));
        assert_eq!(rename(&db, two, "Three").unwrap(), Ok(()));
        assert_eq!(covered(&db, &[one]).unwrap().len(), 3);
    }

    #[test]
    fn a_deleted_groups_checks_and_groups_move_up() {
        let db = db();
        let house = add_group(&db, "House", None).unwrap().unwrap();
        let floor = add_group(&db, "Floor", Some(house)).unwrap().unwrap();
        add_group(&db, "Cellar", Some(house)).unwrap().unwrap();
        let room = add_group(&db, "Cellar", Some(floor)).unwrap().unwrap();
        assert!(assign(&db, "https://a.lan/", Some(floor), &[]).unwrap());
        assert_eq!(delete_group(&db, floor).unwrap().as_deref(), Some("Floor"));
        assert_eq!(names(&db), ["House", "House / Cellar 2", "House / Cellar"]);
        let all = memberships(&db).unwrap();
        assert_eq!(all["https://a.lan/"].group, Some(house));
        assert!(groups(&db).unwrap().iter().any(|group| group.id == room));
    }

    /// A group inside may have the name of one at the top, or the deleted
    /// group's own.
    #[test]
    fn a_deleted_groups_names_never_stop_it() {
        let db = db();
        add_group(&db, "Media", None).unwrap().unwrap();
        let house = add_group(&db, "House", None).unwrap().unwrap();
        add_group(&db, "Media", Some(house)).unwrap().unwrap();
        assert!(delete_group(&db, house).unwrap().is_some());
        assert_eq!(names(&db), ["Media", "Media 2"]);
        let shed = add_group(&db, "Shed", None).unwrap().unwrap();
        let outer = add_group(&db, "Tools", Some(shed)).unwrap().unwrap();
        add_group(&db, "Tools", Some(outer)).unwrap().unwrap();
        add_group(&db, "Media", Some(outer)).unwrap().unwrap();
        assert!(delete_group(&db, outer).unwrap().is_some());
        assert_eq!(
            names(&db),
            ["Media", "Media 2", "Shed", "Shed / Tools", "Shed / Media"]
        );
    }

    #[test]
    fn there_are_only_so_many_levels() {
        let db = db();
        let mut at = None;
        for level in 0..MOST_DEPTH {
            at = Some(add_group(&db, &format!("L{level}"), at).unwrap().unwrap());
        }
        assert_eq!(add_group(&db, "deeper", at).unwrap(), Err(Refused::TooDeep));
        let loose = add_group(&db, "Loose", None).unwrap().unwrap();
        assert_eq!(place(&db, loose, at, None).unwrap(), Err(Refused::TooDeep));
    }
}
