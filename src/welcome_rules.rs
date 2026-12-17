//! What a person is shown before joining (Wizarr's "about" and "rules"
//! steps): a short text about the server, and rules to agree to with one tick
//! box. Written by an admin only, shown as plain text (never HTML), and
//! nothing else about the person is asked or kept: the agreement is the
//! account, the version of the rules, and when.

use rusqlite::{Connection, OptionalExtension};

pub const MAX_ABOUT: usize = 2000;
pub const MAX_RULES: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JoinRules {
    pub about: String,
    pub rules: String,
    pub version: i64,
}

impl JoinRules {
    /// Whether joining needs the tick box.
    pub fn needs_agreement(&self) -> bool {
        !self.rules.trim().is_empty()
    }
}

/// What the activity log calls these texts.
pub const LOG_SUBJECT: &str = "about text and rules";

pub fn get(db: &Connection) -> rusqlite::Result<JoinRules> {
    Ok(db
        .query_row(
            "SELECT about, rules, version FROM join_rules WHERE id = 1",
            [],
            |row| {
                Ok(JoinRules {
                    about: row.get(0)?,
                    rules: row.get(1)?,
                    version: row.get(2)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

/// Why the texts weren't saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    About,
    Rules,
}

impl Problem {
    pub const fn code(self) -> &'static str {
        match self {
            Self::About => "about",
            Self::Rules => "rules",
        }
    }
}

/// Line endings made plain; no other control letters.
fn clean(text: &str, max: usize) -> Option<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    (text.chars().count() <= max && !text.chars().any(|c| c.is_control() && c != '\n'))
        .then(|| text.to_string())
}

/// Saves both texts. The version goes up by one only when the rules change.
pub fn set(db: &Connection, about: &str, rules: &str) -> rusqlite::Result<Result<(), Problem>> {
    let Some(about) = clean(about, MAX_ABOUT) else {
        return Ok(Err(Problem::About));
    };
    let Some(rules) = clean(rules, MAX_RULES) else {
        return Ok(Err(Problem::Rules));
    };
    db.execute(
        "INSERT INTO join_rules (id, about, rules, version) VALUES (1, ?1, ?2, CASE WHEN ?2 <> '' THEN 1 ELSE 0 END)
         ON CONFLICT (id) DO UPDATE SET
            about = excluded.about,
            version = version + (rules <> excluded.rules),
            rules = excluded.rules",
        (&about, &rules),
    )?;
    Ok(Ok(()))
}

/// Keeps that a new member agreed. Called inside the transaction that makes
/// the account, so there is never an account without it when rules apply.
pub fn agree(db: &Connection, account_id: i64, version: i64, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO join_agreements (account_id, version, agreed_at)
         VALUES (?1, ?2, ?3)",
        (account_id, version, now),
    )?;
    Ok(())
}

/// When a member agreed, if they did: `(version, seconds)`.
pub fn agreement_of(db: &Connection, account_id: i64) -> rusqlite::Result<Option<(i64, i64)>> {
    db.query_row(
        "SELECT version, agreed_at FROM join_agreements WHERE account_id = ?1",
        [account_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// Whether a tick sent with a form counts: rules apply, and the person ticked
/// the version that is current now.
pub fn agreed_ok(rules: &JoinRules, ticked: Option<i64>) -> bool {
    !rules.needs_agreement() || ticked == Some(rules.version)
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

    #[test]
    fn nothing_is_asked_until_rules_are_written() {
        let db = db();
        let rules = get(&db).unwrap();
        assert_eq!(rules, JoinRules::default());
        assert!(!rules.needs_agreement());
        assert!(agreed_ok(&rules, None));
    }

    #[test]
    fn editing_about_keeps_the_version() {
        let db = db();
        set(&db, "first", "be kind").unwrap().unwrap();
        assert_eq!(get(&db).unwrap().version, 1);
        set(&db, "second", "be kind").unwrap().unwrap();
        let now = get(&db).unwrap();
        assert_eq!((now.about.as_str(), now.version), ("second", 1));
    }

    #[test]
    fn editing_rules_raises_it() {
        let db = db();
        set(&db, "", "be kind").unwrap().unwrap();
        set(&db, "", "be kind and quiet").unwrap().unwrap();
        assert_eq!(get(&db).unwrap().version, 2);
        set(&db, "", "be kind and quiet").unwrap().unwrap();
        assert_eq!(get(&db).unwrap().version, 2, "same text, same version");
    }

    #[test]
    fn too_long_or_odd_text_is_refused_and_changes_nothing() {
        let db = db();
        set(&db, "keep", "keep").unwrap().unwrap();
        assert_eq!(
            set(&db, &"x".repeat(MAX_ABOUT + 1), "r").unwrap(),
            Err(Problem::About)
        );
        assert_eq!(
            set(&db, "a", &"x".repeat(MAX_RULES + 1)).unwrap(),
            Err(Problem::Rules)
        );
        assert_eq!(set(&db, "a\u{0}b", "r").unwrap(), Err(Problem::About));
        assert_eq!(get(&db).unwrap().about, "keep");
    }

    #[test]
    fn only_the_current_version_counts_as_agreed() {
        let db = db();
        set(&db, "", "rules").unwrap().unwrap();
        let rules = get(&db).unwrap();
        assert!(!agreed_ok(&rules, None));
        assert!(!agreed_ok(&rules, Some(0)));
        assert!(agreed_ok(&rules, Some(1)));
    }

    #[test]
    fn nothing_else_is_stored() {
        let db = db();
        let columns = |table: &str| -> Vec<String> {
            db.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        assert_eq!(columns("join_rules"), ["id", "about", "rules", "version"]);
        assert_eq!(
            columns("join_agreements"),
            ["account_id", "version", "agreed_at"]
        );
    }
}
