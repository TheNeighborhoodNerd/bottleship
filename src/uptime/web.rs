//! Web page checks an admin types in (#521, task 1).
//!
//! Any web address, asked exactly as typed: `https://example.com/page?x=1`
//! asks that page, not the site's front page. The check engine keeps
//! history, alerts and timing by address, so a web check is one more
//! [`super::Target`] with `exact` set; nothing else about uptime changes.
//!
//! Decided by Claude, 2026-12-11, because #521's plan says so: checks stay
//! keyed by address (an address an app already has opens that check
//! instead), no passwords or custom headers yet (they would need sealed
//! storage), at most [`MOST`] of them. Every request still goes through
//! `fetch`, which refuses link-local addresses and Bottleship's own back
//! rooms when the name is resolved; the obvious literal ones are refused
//! here too, so the form can say so at once.

use std::net::IpAddr;

use rusqlite::Connection;

use crate::fetch::{self, AppAddress};

/// The most web checks.
pub const MOST: i64 = super::probes::MOST;
/// The longest address kept.
pub const MOST_ADDRESS: usize = 2000;
/// The longest name.
pub const MOST_NAME_CHARS: usize = super::probes::MOST_NAME_CHARS;

/// One saved web check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebCheck {
    pub id: i64,
    pub name: String,
    pub address: String,
}

/// Why a web check wasn't added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Not an `http://` or `https://` address Bottleship can ask.
    BadAddress,
    /// A place Bottleship never asks (a link-local address).
    NotAllowed,
    /// Already checked: the address that check is kept under.
    AlreadyChecked(String),
    /// No name, or one that is too long or has control characters.
    NameMissing,
    TooMany,
}

/// The address as it is kept: scheme and machine in lower case, nothing
/// else changed. `None` if it isn't a plain web address: no `ftp://`, no
/// name and password in it, no `#` part, no spaces or control characters.
pub fn normalise(address: &str) -> Option<String> {
    let address = address.trim();
    if address.is_empty()
        || address.len() > MOST_ADDRESS
        || !address.chars().all(|c| c.is_ascii_graphic())
        || address.contains('#')
    {
        return None;
    }
    let lower = address.to_ascii_lowercase();
    let (scheme, rest) = if lower.starts_with("https://") {
        ("https://", &address[8..])
    } else if lower.starts_with("http://") {
        ("http://", &address[7..])
    } else {
        return None;
    };
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(cut);
    let kept = format!("{scheme}{}{after}", authority.to_ascii_lowercase());
    // What the engine will actually ask: the part before any `?`.
    let head = kept.split_once('?').map_or(kept.as_str(), |(head, _)| head);
    AppAddress::parse_connection(head)?;
    Some(kept)
}

/// Whether the machine in a normalised address is a literal address Bottleship
/// never asks. Names are judged when they are resolved, at each request.
fn allowed(address: &str) -> bool {
    let head = address.split_once('?').map_or(address, |(head, _)| head);
    let Some(parsed) = AppAddress::parse_connection(head) else {
        return false;
    };
    let host = parsed.host.trim_matches(['[', ']']);
    match host.parse::<IpAddr>() {
        Ok(ip) => fetch::forbidden(ip, parsed.port, &[]).is_none(),
        Err(_) => true,
    }
}

/// Adds a web check. An address another check already holds (an app's
/// front page, a site, another web check) isn't added again.
pub fn add(
    db: &Connection,
    name: &str,
    address: &str,
    now: i64,
) -> rusqlite::Result<Result<i64, Refused>> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MOST_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Ok(Err(Refused::NameMissing));
    }
    let Some(address) = normalise(address) else {
        return Ok(Err(Refused::BadAddress));
    };
    if !allowed(&address) {
        return Ok(Err(Refused::NotAllowed));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM web_checks", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    // A bare address is the machine's front page, which apps are kept under.
    let front = if address.split_once("://").is_some_and(|(_, rest)| {
        !rest.contains('?') && matches!(rest.find('/').map(|at| &rest[at..]), None | Some("/"))
    }) {
        super::front_page(&address)
    } else {
        None
    };
    let key = super::same_check(&address);
    for target in super::targets(db, true)? {
        if super::same_check(&target.address) == key
            || front.as_deref() == Some(target.address.as_str())
        {
            return Ok(Err(Refused::AlreadyChecked(target.address)));
        }
    }
    db.execute(
        "INSERT INTO web_checks (name, address, made_at) VALUES (?1, ?2, ?3)",
        (name, &address, now),
    )?;
    let id = db.last_insert_rowid();
    // Added again after it was removed: checked again, under either address.
    super::removed::restore(db, &address)?;
    if let Some(front) = &front {
        super::removed::restore(db, front)?;
    }
    Ok(Ok(id))
}

/// Gives a web check another address and keeps everything about it: its
/// history, alert places, group, tags and maintenance times follow the
/// address (#521, review focus 3). `Ok(Ok(old))` is the address it had.
/// The same refusals as adding; the address of this very check is not
/// "already checked".
pub fn rename(
    db: &Connection,
    id: i64,
    new_address: &str,
) -> rusqlite::Result<Result<String, Refused>> {
    let Some(check) = list(db)?.into_iter().find(|check| check.id == id) else {
        return Ok(Err(Refused::BadAddress));
    };
    let Some(address) = normalise(new_address) else {
        return Ok(Err(Refused::BadAddress));
    };
    if !allowed(&address) {
        return Ok(Err(Refused::NotAllowed));
    }
    if address == check.address {
        return Ok(Ok(check.address));
    }
    let key = super::same_check(&address);
    for target in super::targets(db, true)? {
        if super::same_check(&target.address) == key && target.address != check.address {
            return Ok(Err(Refused::AlreadyChecked(target.address)));
        }
    }
    // The alert places point at the monitor row, so the move waits for the
    // end of the transaction before they are checked.
    db.execute_batch("SAVEPOINT rename_web_check; PRAGMA defer_foreign_keys = ON")?;
    let moved = move_everything(db, &check.address, &address);
    if moved.is_err() {
        db.execute_batch("ROLLBACK TO rename_web_check")?;
    }
    db.execute_batch("RELEASE rename_web_check")?;
    moved?;
    super::removed::restore(db, &address)?;
    Ok(Ok(check.address))
}

/// Points every table that holds a check's address at its new one. What a
/// check no longer asked left at the new address (its app is off every
/// dashboard, or it was put away) goes first: the address is a row's key.
fn move_everything(db: &Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    for table in [
        "monitor_alert_places",
        "check_badges",
        "check_group_members",
        "check_tag_members",
        "check_maintenance_targets",
        "uptime_checks",
        "uptime_days",
        "monitors",
    ] {
        db.execute(&format!("DELETE FROM {table} WHERE address = ?1"), [new])?;
    }
    for (table, column) in [
        ("web_checks", "address"),
        ("monitors", "address"),
        ("uptime_days", "address"),
        ("uptime_checks", "address"),
        ("monitor_alert_places", "address"),
        ("check_badges", "address"),
        ("check_group_members", "address"),
        ("check_tag_members", "address"),
        ("check_maintenance_targets", "address"),
    ] {
        db.execute(
            &format!("UPDATE {table} SET {column} = ?1 WHERE {column} = ?2"),
            (new, old),
        )?;
    }
    Ok(())
}

/// The most tests one admin may run in a minute.
pub const MOST_TESTS_A_MINUTE: usize = 10;

static TESTS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<i64, Vec<i64>>>> =
    std::sync::LazyLock::new(Default::default);

/// Whether `account` may run another test now (and counts it if so): at most
/// [`MOST_TESTS_A_MINUTE`] in any 60 seconds. Kept in memory: a restart
/// forgets, which only ever lets a few more through.
pub fn test_allowed(account: i64, now: i64) -> bool {
    let Ok(mut all) = TESTS.lock() else {
        return false;
    };
    let recent = all.entry(account).or_default();
    recent.retain(|at| *at > now - 60);
    if recent.len() >= MOST_TESTS_A_MINUTE {
        return false;
    }
    recent.push(now);
    true
}

/// One try of an address, saving nothing: up or not, and how long it took.
/// The same rules as a saved check (`fetch`'s), so a test can't reach
/// anywhere a check couldn't.
pub async fn try_out(address: &str) -> Result<(bool, Option<i64>), Refused> {
    let address = normalise(address).ok_or(Refused::BadAddress)?;
    if !allowed(&address) {
        return Err(Refused::NotAllowed);
    }
    let target = super::Target {
        address,
        name: String::new(),
        trusted: None,
        health: None,
        timing: super::timing::Timing::default(),
        exact: true,
        login: None,
    };
    Ok(super::check(&target).await)
}

/// How the activity log names a web check: its name and the address it asks.
pub fn log_entry(name: &str, address: &str) -> String {
    format!(
        "{name} ({})",
        normalise(address).as_deref().unwrap_or(address)
    )
}

/// Every web check, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<WebCheck>> {
    db.prepare("SELECT id, name, address FROM web_checks ORDER BY name COLLATE NOCASE, id")?
        .query_map([], |row| {
            Ok(WebCheck {
                id: row.get(0)?,
                name: row.get(1)?,
                address: row.get(2)?,
            })
        })?
        .collect()
}

/// Removes a check and its history (it isn't found by uptime any more, so
/// it would otherwise linger for 30 days). The check, if it was there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<WebCheck>> {
    let Some(check) = list(db)?.into_iter().find(|check| check.id == id) else {
        return Ok(None);
    };
    db.execute("DELETE FROM web_checks WHERE id = ?1", [id])?;
    for table in ["monitors", "uptime_days", "uptime_checks"] {
        db.execute(
            &format!("DELETE FROM {table} WHERE address = ?1"),
            [&check.address],
        )?;
    }
    Ok(Some(check))
}

/// Deletes the check shown at `address` with its history, and every web
/// check of that address however it is spelled: one left behind would keep
/// the address from being added again. The line for the activity log, when
/// there was anything to delete.
pub fn delete(db: &Connection, address: &str) -> rusqlite::Result<Option<String>> {
    let key = super::same_check(address);
    let mut own = None;
    for check in list(db)? {
        if super::same_check(&check.address) == key && remove(db, check.id)?.is_some() {
            super::removed::drop_history(db, &check.address)?;
            own = Some(log_entry(&check.name, &check.address));
        }
    }
    let row = super::removed::drop_history(db, address)?;
    Ok(own.or_else(|| row.map(|name| log_entry(&name, address))))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    #[test]
    fn a_page_with_a_query_is_kept_exactly_and_the_machine_is_lowercased() {
        assert_eq!(
            normalise("HTTPS://Example.COM/Page?x=1").as_deref(),
            Some("https://example.com/Page?x=1")
        );
        let db = db();
        let id = add(&db, "Page", "https://example.com/page?x=1", 1)
            .unwrap()
            .unwrap();
        let all = list(&db).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, id);
        assert_eq!(all[0].address, "https://example.com/page?x=1");
        // It is a target asked exactly, not reduced to its front page.
        let target = crate::uptime::targets(&db, false)
            .unwrap()
            .into_iter()
            .find(|target| target.address == "https://example.com/page?x=1")
            .unwrap();
        assert!(target.exact);
    }

    #[test]
    fn bad_addresses_and_link_local_ones_are_refused() {
        let db = db();
        for bad in [
            "ftp://example.com/file",
            "example.com",
            "https://user:pw@example.com/",
            "https://example.com/#top",
            "https://exa mple.com/",
            "https://example.com/a\nb",
            "",
        ] {
            assert_eq!(
                add(&db, "x", bad, 1).unwrap(),
                Err(Refused::BadAddress),
                "{bad:?}"
            );
        }
        for blocked in [
            "http://169.254.169.254/latest/meta-data",
            "http://[fe80::1]/",
        ] {
            assert_eq!(
                add(&db, "x", blocked, 1).unwrap(),
                Err(Refused::NotAllowed),
                "{blocked}"
            );
        }
        assert_eq!(
            add(&db, "  ", "https://example.com/", 1).unwrap(),
            Err(Refused::NameMissing)
        );
        assert!(list(&db).unwrap().is_empty());
    }

    #[test]
    fn a_new_address_keeps_history_alerts_group_and_tags() {
        let db = db();
        let id = add(&db, "Page", "https://example.com/old", 1)
            .unwrap()
            .unwrap();
        let old = "https://example.com/old";
        db.execute(
            "INSERT INTO monitors (address, name, seen_at) VALUES (?1, 'Page', 1)",
            [old],
        )
        .unwrap();
        db.execute(
            "INSERT INTO uptime_checks (address, at, up, ms) VALUES (?1, 5, 1, 3)",
            [old],
        )
        .unwrap();
        db.execute(
            "INSERT INTO uptime_days (address, day, checks, ups, total_ms) VALUES (?1, 1, 2, 2, 10)",
            [old],
        )
        .unwrap();
        let place = crate::alerts::add(
            &db,
            &crate::alerts::Destination::Email {
                to: "a@example.com".into(),
            },
            &[crate::events::EventKind::AppDown],
            1,
        )
        .unwrap();
        assert!(crate::alerts::monitors::set_places(&db, old, &[place]).unwrap());
        let group = crate::uptime::groups::add_group(&db, "Media", None)
            .unwrap()
            .unwrap();
        let tag = crate::uptime::groups::add_tag(&db, "web", "blue")
            .unwrap()
            .unwrap();
        assert!(crate::uptime::groups::assign(&db, old, Some(group), &[tag]).unwrap());

        let new = "https://example.com/new";
        assert_eq!(rename(&db, id, new).unwrap(), Ok(old.to_string()));
        let count = |table: &str, address: &str| -> i64 {
            db.query_row(
                &format!("SELECT count(*) FROM {table} WHERE address = ?1"),
                [address],
                |row| row.get(0),
            )
            .unwrap()
        };
        for table in [
            "web_checks",
            "monitors",
            "uptime_checks",
            "uptime_days",
            "monitor_alert_places",
            "check_group_members",
            "check_tag_members",
        ] {
            assert_eq!(count(table, new), 1, "{table} follows the new address");
            assert_eq!(count(table, old), 0, "{table} lets go of the old one");
        }
        // The same refusals as adding, and nothing moved.
        assert_eq!(
            rename(&db, id, "ftp://x").unwrap(),
            Err(Refused::BadAddress)
        );
        assert_eq!(
            rename(&db, id, "http://169.254.169.254/").unwrap(),
            Err(Refused::NotAllowed)
        );
        let other = add(&db, "Other", "https://example.com/other", 2)
            .unwrap()
            .unwrap();
        assert_eq!(
            rename(&db, other, new).unwrap(),
            Err(Refused::AlreadyChecked(new.into()))
        );
        // Its own address again is no change, not "already checked".
        assert_eq!(rename(&db, id, new).unwrap(), Ok(new.to_string()));
    }

    /// A row nothing asks any more (its app was deleted) is in the way of no
    /// new address.
    #[test]
    fn a_check_moves_onto_an_address_only_an_old_row_has() {
        let db = db();
        let id = add(&db, "Page", "https://example.com/old", 1)
            .unwrap()
            .unwrap();
        db.execute_batch(
            "INSERT INTO monitors (address, name, seen_at)
             VALUES ('https://example.com/old', 'Page', 1),
                    ('https://gone.example.com/x', 'Gone', 1);
             INSERT INTO uptime_days (address, day, checks, ups, total_ms)
             VALUES ('https://example.com/old', 1, 2, 2, 10),
                    ('https://gone.example.com/x', 1, 9, 9, 9);",
        )
        .unwrap();
        assert_eq!(
            rename(&db, id, "https://gone.example.com/x").unwrap(),
            Ok("https://example.com/old".to_string())
        );
        let moved: (String, i64) = db
            .query_row(
                "SELECT m.name, d.checks FROM monitors m JOIN uptime_days d ON d.address = m.address
                  WHERE m.address = 'https://gone.example.com/x'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(moved, ("Page".to_string(), 2));
    }

    #[test]
    fn an_address_an_app_already_has_says_so() {
        let db = db();
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at)
             VALUES ('Jelly', 'jellyfin', 'http://jellyfin:8096', 1)",
            [],
        )
        .unwrap();
        assert_eq!(
            add(&db, "Again", "http://jellyfin:8096/", 1).unwrap(),
            Err(Refused::AlreadyChecked("http://jellyfin:8096".into()))
        );
        // However it is spelled.
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at)
             VALUES ('Media', 'jellyfin', 'https://media.home', 1)",
            [],
        )
        .unwrap();
        assert_eq!(
            add(&db, "Media again", "https://media.home/", 1).unwrap(),
            Err(Refused::AlreadyChecked("https://media.home".into()))
        );
        // A page of the same app is its own check.
        assert!(
            add(&db, "Health", "http://jellyfin:8096/health", 1)
                .unwrap()
                .is_ok()
        );
        // The same web check twice.
        assert_eq!(
            add(&db, "Health 2", "http://jellyfin:8096/health", 1).unwrap(),
            Err(Refused::AlreadyChecked(
                "http://jellyfin:8096/health".into()
            ))
        );
    }

    #[test]
    fn removing_a_check_removes_its_history() {
        let db = db();
        let id = add(&db, "Page", "https://example.com/page", 1)
            .unwrap()
            .unwrap();
        for table in ["uptime_checks", "uptime_days", "monitors"] {
            let columns: Vec<String> = db
                .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert!(columns.contains(&"address".to_string()), "{table}");
        }
        db.execute(
            "INSERT INTO uptime_checks (address, at, up, ms) VALUES ('https://example.com/page', 5, 1, 30)",
            [],
        )
        .unwrap();
        let gone = remove(&db, id).unwrap().unwrap();
        assert_eq!(gone.address, "https://example.com/page");
        let left: i64 = db
            .query_row("SELECT count(*) FROM uptime_checks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
        assert!(remove(&db, id).unwrap().is_none());
    }

    #[test]
    fn the_eleventh_test_in_a_minute_is_refused_and_each_admin_has_their_own() {
        for number in 0..MOST_TESTS_A_MINUTE as i64 {
            assert!(test_allowed(9001, 1000 + number), "{number}");
        }
        assert!(!test_allowed(9001, 1020));
        assert!(test_allowed(9002, 1020));
        // A minute later it is allowed again.
        assert!(test_allowed(9001, 1100));
    }

    #[tokio::test]
    async fn a_test_refuses_what_a_check_would_and_saves_nothing() {
        assert_eq!(try_out("ftp://x").await, Err(Refused::BadAddress));
        assert_eq!(
            try_out("http://169.254.169.254/").await,
            Err(Refused::NotAllowed)
        );
    }

    #[test]
    fn there_is_a_most() {
        let db = db();
        for number in 0..MOST {
            add(
                &db,
                &format!("c{number}"),
                &format!("https://e.example/{number}"),
                1,
            )
            .unwrap()
            .unwrap();
        }
        assert_eq!(
            add(&db, "one more", "https://e.example/over", 1).unwrap(),
            Err(Refused::TooMany)
        );
    }

    /// A web check without settings of its own is up for any answer below 500,
    /// and the query goes to the page.
    #[tokio::test]
    async fn the_engine_asks_the_exact_page_and_counts_below_500_as_up() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (asked, got) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0; 2048];
            let read = stream.read(&mut buffer).await.unwrap();
            let line = String::from_utf8_lossy(&buffer[..read])
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let _ = asked.send(line);
            stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        });
        let target = crate::uptime::Target {
            address: format!("http://127.0.0.1:{port}/page?x=1"),
            name: "Page".into(),
            trusted: None,
            health: None,
            timing: Default::default(),
            exact: true,
            login: None,
        };
        let (up, ms) = crate::uptime::check(&target).await;
        assert!(up && ms.is_some());
        assert_eq!(got.await.unwrap(), "GET /page?x=1 HTTP/1.1");
    }
}
