//! Telling the Admin what a Co-Admin did (the rank rule, 2026-11-16,
//! issue #14). One place for it (#138): a handler that forgets to tell is
//! how alerts went missing before.

use rusqlite::{Connection, OptionalExtension};

use super::AccountId;

/// The account's username if it is a Co-Admin (an admin, not the owner):
/// their changes are told to the Admin.
pub fn co_admin_name(db: &Connection, account: AccountId) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT username FROM accounts WHERE id = ?1 AND role = 'admin' AND owner = 0",
        [account.get()],
        |row| row.get(0),
    )
    .optional()
}

/// Whether the account is the Admin (the owner), not a Co-Admin. Co-Admins
/// run Bottleship, its sites and its users, but not the Admin's own accounts
/// outside it: Cloudflare, mail, backups with every secret (2026-11-22,
/// #177, #192, #193). An account that is gone, or isn't an admin, is not.
pub fn is_owner(db: &Connection, account: AccountId) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT owner FROM accounts WHERE id = ?1 AND role = 'admin'",
            [account.get()],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        == Some(1))
}

/// When `account` is a Co-Admin, records a "a Co-Admin did something" alert
/// for the Admin, its words written by `say` from the Co-Admin's username.
/// Gives that username when it did. Call it in the same transaction as the
/// change, so the alert is kept exactly when the change is.
pub fn tell_admin(
    db: &Connection,
    account: AccountId,
    at: i64,
    say: impl FnOnce(&str) -> String,
) -> rusqlite::Result<Option<String>> {
    let Some(co_admin) = co_admin_name(db, account)? else {
        return Ok(None);
    };
    crate::events::record(
        db,
        crate::events::EventKind::CoAdminAction,
        &say(&co_admin),
        at,
    )?;
    Ok(Some(co_admin))
}

/// What a Co-Admin did, in the words the Admin's alert uses (#212).
pub mod said {
    /// A change to an app connection.
    #[derive(Debug, Clone, Copy)]
    pub enum Connection {
        Added,
        Changed,
        Removed,
    }

    /// An app asked to do something from a board.
    pub fn app_action(co_admin: &str, what: &str) -> String {
        format!("{co_admin} asked an app to do something: {what}")
    }

    pub fn connection(co_admin: &str, change: Connection, name: &str) -> String {
        let done = match change {
            Connection::Added => "added",
            Connection::Changed => "changed",
            Connection::Removed => "removed",
        };
        format!("{co_admin} {done} the app connection {name}")
    }

    pub fn metrics_token(co_admin: &str, made: bool, name: &str) -> String {
        let done = if made { "made" } else { "removed" };
        format!("{co_admin} {done} the metrics token {name}")
    }

    pub fn git_publishing(co_admin: &str, on: bool, what: &str) -> String {
        if on {
            format!("{co_admin} set up publishing from Git: {what}")
        } else {
            format!("{co_admin} stopped publishing from Git: {what}")
        }
    }

    /// What a Co-Admin did with the proxy's settings.
    #[derive(Debug, Clone, Copy)]
    pub enum CaddyUpdate {
        Sent,
        WriteOnly,
        /// Caddy said no and the old file could not be put back.
        LeftWritten,
    }

    pub fn caddy_update(co_admin: &str, what: CaddyUpdate) -> String {
        match what {
            CaddyUpdate::Sent => format!("{co_admin} sent the settings to Caddy"),
            CaddyUpdate::WriteOnly => format!("{co_admin} wrote the Caddy settings for a restart"),
            CaddyUpdate::LeftWritten => format!(
                "{co_admin} tried to send settings to Caddy; Caddy said no and the old file could not be put back"
            ),
        }
    }

    pub fn uptime_import(co_admin: &str, apps: usize, checks: usize) -> String {
        let apps = if apps == 1 {
            "1 app".to_string()
        } else {
            format!("{apps} apps")
        };
        let checks = if checks == 1 {
            "1 TCP, DNS or ping check".to_string()
        } else {
            format!("{checks} TCP, DNS or ping checks")
        };
        format!("{co_admin} imported checks from Uptime Kuma: {apps} and {checks}")
    }

    pub fn backup_schedule(co_admin: &str, when: &str) -> String {
        format!("{co_admin} set scheduled backups to {when}")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn only_a_co_admins_change_tells_the_admin() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, owner, created_at) VALUES
               (1, 'Sam', 'sam', 'x', 'admin', 1, 1),
               (2, 'Robin', 'robin', 'x', 'admin', 0, 1),
               (3, 'Kim', 'kim', 'x', 'member', 0, 1);",
        )
        .unwrap();
        let told = |db: &Connection| -> Vec<String> {
            db.prepare("SELECT subject FROM event_outbox WHERE kind = 'co_admin_action'")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        for account in [1, 3] {
            let said = tell_admin(&db, AccountId::new(account), 5, |_| String::new()).unwrap();
            assert_eq!(said, None, "account {account} is not a Co-Admin");
        }
        assert!(told(&db).is_empty());
        let said = tell_admin(&db, AccountId::new(2), 5, |who| {
            format!("{who} did a thing")
        })
        .unwrap();
        assert_eq!(said.as_deref(), Some("Robin"));
        assert_eq!(told(&db), ["Robin did a thing"]);
    }
}
