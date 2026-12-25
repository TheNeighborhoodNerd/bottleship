//! How one person likes the network map drawn (#591). The drawing itself is
//! in `static/network-graph.js`.

use rusqlite::{Connection, OptionalExtension};

use crate::auth::AccountId;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Tree,
    Rings,
}

impl Layout {
    pub fn word(self) -> &'static str {
        match self {
            Self::Tree => "tree",
            Self::Rings => "rings",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Tree, Self::Rings]
            .into_iter()
            .find(|layout| layout.word() == word)
    }
}

/// What this account chose; the tree when it never did.
pub fn load(db: &Connection, account: AccountId) -> rusqlite::Result<Layout> {
    let saved = db
        .query_row(
            "SELECT layout FROM account_map_layout WHERE account_id = ?1",
            [account.get()],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(saved
        .and_then(|word| Layout::from_word(&word))
        .unwrap_or_default())
}

pub fn save(db: &Connection, account: AccountId, layout: Layout) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO account_map_layout (account_id, layout) VALUES (?1, ?2)
         ON CONFLICT (account_id) DO UPDATE SET layout = excluded.layout",
        (account.get(), layout.word()),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn each_account_keeps_its_own_layout() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE accounts (id INTEGER PRIMARY KEY);")
            .unwrap();
        db.execute_batch(include_str!("../../migrations/0236_account_map_layout.sql"))
            .unwrap();
        db.execute_batch("INSERT INTO accounts (id) VALUES (1), (2);")
            .unwrap();
        let (one, two) = (AccountId::new(1), AccountId::new(2));
        assert_eq!(load(&db, one).unwrap(), Layout::Tree);
        save(&db, one, Layout::Rings).unwrap();
        assert_eq!(load(&db, one).unwrap(), Layout::Rings);
        assert_eq!(load(&db, two).unwrap(), Layout::Tree);
        save(&db, one, Layout::Tree).unwrap();
        assert_eq!(load(&db, one).unwrap(), Layout::Tree);
        assert_eq!(Layout::from_word("circle"), None);
    }
}
