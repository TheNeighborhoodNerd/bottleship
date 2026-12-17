//! Where people land after signing in (Organizr's default tab). A person may
//! choose a dashboard or an app; an admin may choose one for a group. The
//! order is the person's own choice, then their groups' by group name A to
//! Z, then Home. This module keeps the choices; the web layer checks that a
//! choice may be opened *now* by the person before using it (a choice they
//! can't open is skipped, never refused), and only uses it where sign-in or
//! joining has no `next` address.

use rusqlite::{Connection, OptionalExtension};

/// What a start page opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Dashboard(i64),
    App(i64),
}

impl Target {
    fn parts(self) -> (&'static str, i64) {
        match self {
            Self::Dashboard(id) => ("dashboard", id),
            Self::App(id) => ("app", id),
        }
    }

    fn from_parts(kind: &str, id: i64) -> Option<Self> {
        match kind {
            "dashboard" => Some(Self::Dashboard(id)),
            "app" => Some(Self::App(id)),
            _ => None,
        }
    }

    /// The word a form sends: `dashboard:3`, `app:2`. `home` is no target.
    pub fn word(self) -> String {
        let (kind, id) = self.parts();
        format!("{kind}:{id}")
    }

    /// Reads [`Self::word`] back; `None` for anything else (including
    /// `home`), never guessing.
    pub fn from_word(word: &str) -> Option<Self> {
        let (kind, id) = word.split_once(':')?;
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Self::from_parts(kind, id.parse().ok()?)
    }
}

/// Who a choice belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Group(i64),
    Account(i64),
}

impl Owner {
    fn parts(self) -> (&'static str, i64) {
        match self {
            Self::Group(id) => ("group", id),
            Self::Account(id) => ("account", id),
        }
    }
}

/// The choice of one owner, if there is one.
pub fn get(db: &Connection, owner: Owner) -> rusqlite::Result<Option<Target>> {
    let (kind_of_owner, id) = owner.parts();
    Ok(db
        .query_row(
            "SELECT kind, target FROM start_pages WHERE owner = ?1 AND owner_id = ?2",
            (kind_of_owner, id),
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?
        .and_then(|(kind, target)| Target::from_parts(&kind, target)))
}

/// Whether the dashboard or app is there, so a form can't point at nothing.
pub fn exists(db: &Connection, target: Target) -> rusqlite::Result<bool> {
    let (sql, id) = match target {
        Target::Dashboard(id) => ("SELECT EXISTS (SELECT 1 FROM dashboards WHERE id = ?1)", id),
        Target::App(id) => ("SELECT EXISTS (SELECT 1 FROM apps WHERE id = ?1)", id),
    };
    db.query_row(sql, [id], |row| row.get(0))
}

/// The group's name, for the activity log.
pub fn group_name(db: &Connection, group: i64) -> rusqlite::Result<Option<String>> {
    rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT name FROM groups WHERE id = ?1",
        [group],
        |row| row.get(0),
    ))
}

/// Sets a choice, or with `None` goes back to Home. Gives `false`, changing
/// nothing, if the owner or the target isn't there.
pub fn set(db: &Connection, owner: Owner, target: Option<Target>) -> rusqlite::Result<bool> {
    let (kind_of_owner, id) = owner.parts();
    let owner_there: bool = match owner {
        Owner::Group(id) => db.query_row(
            "SELECT EXISTS (SELECT 1 FROM groups WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )?,
        Owner::Account(id) => db.query_row(
            "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )?,
    };
    if !owner_there {
        return Ok(false);
    }
    let Some(target) = target else {
        db.execute(
            "DELETE FROM start_pages WHERE owner = ?1 AND owner_id = ?2",
            (kind_of_owner, id),
        )?;
        return Ok(true);
    };
    if !exists(db, target)? {
        return Ok(false);
    }
    let (kind, target) = target.parts();
    db.execute(
        "INSERT INTO start_pages (owner, owner_id, kind, target) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (owner, owner_id) DO UPDATE
            SET kind = excluded.kind, target = excluded.target",
        (kind_of_owner, id, kind, target),
    )?;
    Ok(true)
}

/// The choices that count for this person, in the order to try them: their
/// own, then each of their groups' by group name A to Z. (Nothing here says
/// they may open them; the caller checks that.)
pub fn order_for(db: &Connection, account_id: i64) -> rusqlite::Result<Vec<Target>> {
    let rows: Vec<(String, i64)> = db
        .prepare(
            "SELECT kind, target FROM (
                 SELECT kind, target, 0 AS rank, '' AS name_key
                   FROM start_pages WHERE owner = 'account' AND owner_id = ?1
                 UNION ALL
                 SELECT s.kind, s.target, 1, g.name_key
                   FROM start_pages s
                   JOIN groups g ON g.id = s.owner_id
                   JOIN group_members m ON m.group_id = g.id
                  WHERE s.owner = 'group' AND m.account_id = ?1)
              ORDER BY rank, name_key",
        )?
        .query_map([account_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(kind, target)| Target::from_parts(&kind, target))
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut connection).unwrap();
        connection
    }

    fn account(db: &Connection, name: &str) -> i64 {
        db.execute(
            "INSERT INTO accounts (username, username_key, password_hash, role, created_at)
             VALUES (?1, lower(?1), 'x', 'member', 0)",
            [name],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    fn group(db: &Connection, name: &str, members: &[i64]) -> i64 {
        db.execute(
            "INSERT INTO groups (name, name_key, created_at) VALUES (?1, lower(?1), 0)",
            [name],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        for member in members {
            db.execute(
                "INSERT INTO group_members (group_id, account_id) VALUES (?1, ?2)",
                (id, member),
            )
            .unwrap();
        }
        id
    }

    fn dashboard(db: &Connection, name: &str) -> i64 {
        db.execute(
            "INSERT INTO dashboards (name, created_at) VALUES (?1, 0)",
            [name],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    #[test]
    fn words_round_trip_and_nothing_else_is_read() {
        assert_eq!(Target::from_word("dashboard:3"), Some(Target::Dashboard(3)));
        assert_eq!(Target::from_word("app:2"), Some(Target::App(2)));
        for bad in [
            "home", "", "app:", "app:-1", "app: 1", "site:1", "app:1x", ":1",
        ] {
            assert_eq!(Target::from_word(bad), None, "{bad}");
        }
        assert_eq!(
            Target::from_word(&Target::App(9).word()),
            Some(Target::App(9))
        );
    }

    #[test]
    fn no_choice_means_nothing_to_try() {
        let db = db();
        let robin = account(&db, "Robin");
        assert!(order_for(&db, robin).unwrap().is_empty());
    }

    #[test]
    fn own_first_then_groups_by_name() {
        let db = db();
        let robin = account(&db, "Robin");
        let (a, b, c) = (
            dashboard(&db, "a"),
            dashboard(&db, "b"),
            dashboard(&db, "c"),
        );
        let zebras = group(&db, "Zebras", &[robin]);
        let apes = group(&db, "Apes", &[robin]);
        let other = group(&db, "Aardvarks", &[]);
        assert!(set(&db, Owner::Group(zebras), Some(Target::Dashboard(a))).unwrap());
        assert!(set(&db, Owner::Group(apes), Some(Target::Dashboard(b))).unwrap());
        assert!(set(&db, Owner::Group(other), Some(Target::Dashboard(c))).unwrap());
        assert_eq!(
            order_for(&db, robin).unwrap(),
            [Target::Dashboard(b), Target::Dashboard(a)],
            "groups by name, and only their own groups"
        );
        assert!(set(&db, Owner::Account(robin), Some(Target::Dashboard(c))).unwrap());
        assert_eq!(order_for(&db, robin).unwrap()[0], Target::Dashboard(c));
        assert!(set(&db, Owner::Account(robin), None).unwrap());
        assert_eq!(order_for(&db, robin).unwrap()[0], Target::Dashboard(b));
    }

    #[test]
    fn a_choice_cannot_point_at_nothing() {
        let db = db();
        let robin = account(&db, "Robin");
        assert!(!set(&db, Owner::Account(robin), Some(Target::Dashboard(99))).unwrap());
        assert!(!set(&db, Owner::Account(robin), Some(Target::App(99))).unwrap());
        assert!(!set(&db, Owner::Account(999), None).unwrap());
        assert!(!set(&db, Owner::Group(999), None).unwrap());
    }

    #[test]
    fn deleting_what_a_choice_names_clears_it() {
        let db = db();
        let robin = account(&db, "Robin");
        let board = dashboard(&db, "board");
        let team = group(&db, "Team", &[robin]);
        set(&db, Owner::Account(robin), Some(Target::Dashboard(board))).unwrap();
        set(&db, Owner::Group(team), Some(Target::Dashboard(board))).unwrap();
        db.execute("DELETE FROM dashboards WHERE id = ?1", [board])
            .unwrap();
        assert_eq!(get(&db, Owner::Account(robin)).unwrap(), None);
        assert_eq!(get(&db, Owner::Group(team)).unwrap(), None);

        let board = dashboard(&db, "again");
        set(&db, Owner::Group(team), Some(Target::Dashboard(board))).unwrap();
        db.execute("DELETE FROM groups WHERE id = ?1", [team])
            .unwrap();
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM start_pages", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0, "a deleted group takes its choice with it");

        set(&db, Owner::Account(robin), Some(Target::Dashboard(board))).unwrap();
        db.execute("DELETE FROM accounts WHERE id = ?1", [robin])
            .unwrap();
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM start_pages", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0, "a deleted account takes its choice with it");
    }
}
