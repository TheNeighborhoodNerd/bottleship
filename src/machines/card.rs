//! The "Pair a host" card on Overview (stage 3): shown while no machine
//! is paired, until an admin chooses "Not now". Then it stays away for that
//! admin for good: no nagging. Settings → Host settings shows it regardless.

use rusqlite::{Connection, OptionalExtension};

/// Whether this admin put the card away.
pub fn hidden(db: &Connection, account_id: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT 1 FROM ghostship_card_hidden WHERE account_id = ?1",
        [account_id],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
}

/// Puts the card away for this admin (again is harmless).
pub fn hide(db: &Connection, account_id: i64, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO ghostship_card_hidden (account_id, at) VALUES (?1, ?2)
         ON CONFLICT (account_id) DO NOTHING",
        (account_id, now),
    )?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn hidden_for_that_admin_only_and_for_good() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for name in ["sam", "lee"] {
            db.execute(
                "INSERT INTO accounts (username, username_key, password_hash, role, created_at) VALUES (?1, ?1, 'x', 'admin', 0)",
                [name],
            )
            .unwrap();
        }
        let id = |name: &str| -> i64 {
            db.query_row(
                "SELECT id FROM accounts WHERE username = ?1",
                [name],
                |row| row.get(0),
            )
            .unwrap()
        };
        let (sam, lee) = (id("sam"), id("lee"));
        assert!(!hidden(&db, sam).unwrap());
        hide(&db, sam, 5).unwrap();
        hide(&db, sam, 6).unwrap();
        assert!(hidden(&db, sam).unwrap());
        assert!(!hidden(&db, lee).unwrap());
    }
}
