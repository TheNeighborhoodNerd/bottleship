//! Checks that are off, or no longer shown, although they were made once.
//!
//! - An admin deleted one that something else still points at (a dashboard
//!   app, a website, a connection): the thing stays, and its address is noted
//!   so that the next round doesn't make the check again.
//! - An app lost its last dashboard tile and nothing else shows it: it isn't
//!   watched, and comes back with a tile.
//! - A row that is a second copy of a check (the same address spelled another
//!   way, or the address a click opens beside the one its app is checked at).
//!
//! Only an admin's Delete takes history away. Everything else is left out of
//! the lists and keeps its history until [`super::tidy`] takes a check that
//! isn't found. A note goes when the check is turned on again, and when
//! nothing points at the address and nothing is kept for it, so the list
//! can't grow for ever.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::{front_page, same_check};
use crate::boards::apps::check_address;

/// A check that is off and can be turned on again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub address: String,
    pub name: String,
}

struct App {
    name: String,
    address: String,
    ping_address: String,
    off_boards: bool,
}

impl App {
    fn keys(&self) -> Vec<String> {
        check_address(&self.address, &self.ping_address)
            .into_iter()
            .chain(front_page(&self.address))
            .map(|address| same_check(&address))
            .collect()
    }
}

/// An app's addresses, as [`same_check`] spells them.
pub struct AppAt {
    pub name: String,
    /// Where it is checked.
    pub checked: String,
    /// The whole address a click opens, its path included, without a `#…`
    /// part (an import leaves that out of its addresses too).
    pub clicked: Option<String>,
}

/// Every app's addresses, for an import to tell what is already here.
pub fn app_addresses(db: &Connection) -> rusqlite::Result<Vec<AppAt>> {
    Ok(apps(db)?
        .into_iter()
        .filter_map(|app| {
            let checked = check_address(&app.address, &app.ping_address)?;
            Some(AppAt {
                checked: same_check(&checked),
                clicked: front_page(&app.address)
                    .map(|_| same_check(app.address.split('#').next().unwrap_or(&app.address))),
                name: app.name,
            })
        })
        .collect())
}

fn apps(db: &Connection) -> rusqlite::Result<Vec<App>> {
    db.prepare(
        "SELECT name, address, ping_address, off_boards_since IS NOT NULL
           FROM board_apps ORDER BY name COLLATE NOCASE, id",
    )?
    .query_map([], |row| {
        Ok(App {
            name: row.get(0)?,
            address: row.get(1)?,
            ping_address: row.get(2)?,
            off_boards: row.get(3)?,
        })
    })?
    .collect()
}

/// The checks of apps that nothing shows any more: not a tile, a subdomain, a
/// link in the menu, a connection, a website, a check of the owner's own, a
/// group on Status or the public status page.
fn off_boards(db: &Connection) -> rusqlite::Result<Vec<Removed>> {
    let apps = apps(db)?;
    if !apps.iter().any(|app| app.off_boards) {
        return Ok(Vec::new());
    }
    let elsewhere: Vec<String> = db
        .prepare(
            "SELECT address FROM tiles WHERE kind = 'app'
             UNION ALL SELECT address FROM app_connections
             UNION ALL SELECT 'https://' || address FROM sites
             UNION ALL SELECT 'https://' || address FROM apps
             UNION ALL SELECT url FROM sidebar_items WHERE url IS NOT NULL
             UNION ALL SELECT address FROM web_checks
             UNION ALL SELECT address FROM check_group_members
             UNION ALL SELECT address FROM monitors WHERE on_status = 1",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let shown: HashSet<String> = elsewhere
        .iter()
        .flat_map(|address| [Some(address.clone()), front_page(address)])
        .flatten()
        .map(|address| same_check(&address))
        .chain(
            apps.iter()
                .filter(|app| !app.off_boards)
                .flat_map(App::keys),
        )
        .collect();
    Ok(apps
        .into_iter()
        .filter(|app| app.off_boards && !app.keys().iter().any(|key| shown.contains(key)))
        .filter_map(|app| {
            check_address(&app.address, &app.ping_address).map(|address| Removed {
                address,
                name: app.name,
            })
        })
        .collect())
}

/// The addresses that are not to be checked, each as [`same_check`] spells it.
pub fn off(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut found: HashSet<String> = db
        .prepare("SELECT address FROM removed_checks")?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|address| address.map(|address| same_check(&address)))
        .collect::<rusqlite::Result<_>>()?;
    found.extend(
        off_boards(db)?
            .into_iter()
            .map(|app| same_check(&app.address)),
    );
    Ok(found)
}

/// The rows of the check table that no list shows.
pub fn hidden(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    let off = off(db)?;
    let checked: HashSet<String> = super::targets(db, true)?
        .into_iter()
        .map(|target| target.address)
        .collect();
    let twins: HashSet<String> = checked.iter().map(|address| same_check(address)).collect();
    let clicked: HashSet<String> = apps(db)?
        .iter()
        .filter(|app| !app.ping_address.is_empty())
        .filter_map(|app| front_page(&app.address))
        .map(|address| same_check(&address))
        .collect();
    let rows: Vec<(String, bool)> = db
        .prepare("SELECT address, put_away FROM monitors")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter(|(row, put_away)| {
            let key = same_check(row);
            off.contains(&key)
                || (!checked.contains(row)
                    && (*put_away || twins.contains(&key) || clicked.contains(&key)))
        })
        .map(|(row, _)| row)
        .collect())
}

/// Each row that is a second copy of a check that is asked, with the address
/// of the one kept, and whether the two are spellings of one address (not the
/// address a click opens beside the one the app is checked at). Spellings come
/// first.
fn copies(db: &Connection) -> rusqlite::Result<Vec<(String, String, bool)>> {
    let checked = super::kept_addresses(db)?;
    // The address a click opens, to the check of the same app.
    let mut clicked: HashMap<String, String> = HashMap::new();
    for app in apps(db)?.iter().filter(|app| !app.ping_address.is_empty()) {
        if let Some(click) = front_page(&app.address)
            && let Some(address) = check_address(&app.address, &app.ping_address)
            && let Some(kept) = checked.get(&same_check(&address))
        {
            clicked
                .entry(same_check(&click))
                .or_insert_with(|| kept.clone());
        }
    }
    let rows: Vec<String> = db
        .prepare("SELECT address FROM monitors")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = Vec::new();
    for row in rows {
        let key = same_check(&row);
        if checked.get(&key) == Some(&row) {
            continue;
        }
        if let Some(to) = checked.get(&key) {
            found.push((row, to.clone(), true));
        } else if let Some(to) = clicked.get(&key) {
            found.push((row, to.clone(), false));
        }
    }
    found.sort_by_key(|(_, _, spelling)| !*spelling);
    Ok(found)
}

/// Where two rows have become one check, what an admin set on the hidden one
/// goes to the one kept, as far as that one has nothing of its own: its place
/// on the status page, alert places, group, tags, badge, maintenance times,
/// and how often it is asked. Two spellings of one address also share what
/// judges the answer: codes, upside down, time limit, health page and proxy.
/// The address a click opens is often another server, so there those stay
/// where they are. What was handed over is taken off the hidden row, so this
/// happens once. Its history stays with it until [`super::tidy`].
///
/// A pause is not handed over: someone may have paused the second copy to be
/// rid of it, and a check that keeps running is the safer mistake.
pub fn hand_over(db: &Connection) -> rusqlite::Result<()> {
    for (from, to, spelling) in copies(db)? {
        if name_of(db, &to)?.is_none() {
            continue;
        }
        let both = params![to, from];
        db.execute(
            "UPDATE monitors SET
                 on_status = MAX(on_status, (SELECT on_status FROM monitors WHERE address = ?2))
              WHERE address = ?1",
            both,
        )?;
        if spelling {
            db.execute(
                "UPDATE monitors SET
                     (every_minutes, retries, upside_down, accepted, timeout_seconds,
                      resend_every) =
                     (SELECT every_minutes, retries, upside_down, accepted, timeout_seconds,
                             resend_every
                        FROM monitors WHERE address = ?2)
                  WHERE address = ?1 AND every_minutes = 1 AND retries = 1 AND upside_down = 0
                    AND accepted = '' AND timeout_seconds = 0 AND resend_every = 0",
                both,
            )?;
            db.execute(
                "UPDATE monitors SET (path, expect, json_path, json_value) =
                     (SELECT path, expect, json_path, json_value FROM monitors
                       WHERE address = ?2)
                  WHERE address = ?1 AND path IS NULL AND expect IS NULL AND json_path = ''",
                both,
            )?;
            db.execute(
                "UPDATE monitors SET proxy = (SELECT proxy FROM monitors WHERE address = ?2)
                  WHERE address = ?1 AND proxy = ''",
                both,
            )?;
        } else {
            db.execute(
                "UPDATE monitors SET (every_minutes, retries, resend_every) =
                     (SELECT every_minutes, retries, resend_every FROM monitors
                       WHERE address = ?2)
                  WHERE address = ?1 AND every_minutes = 1 AND retries = 1
                    AND resend_every = 0",
                both,
            )?;
        }
        // Who is told: all of the hidden row's choice, or none of it.
        let chose: bool = db.query_row(
            "SELECT alerts_only = 1
                 OR EXISTS (SELECT 1 FROM monitor_alert_places WHERE address = ?1)
               FROM monitors WHERE address = ?1",
            [&to],
            |row| row.get(0),
        )?;
        if !chose {
            db.execute(
                "UPDATE monitors SET alerts_only =
                     (SELECT alerts_only FROM monitors WHERE address = ?2)
                  WHERE address = ?1",
                both,
            )?;
            db.execute(
                "UPDATE monitor_alert_places SET address = ?1 WHERE address = ?2",
                both,
            )?;
        }
        for table in ["check_group_members", "check_tag_members", "check_badges"] {
            db.execute(
                &format!("UPDATE OR IGNORE {table} SET address = ?1 WHERE address = ?2"),
                both,
            )?;
        }
        db.execute(
            "UPDATE check_maintenance_targets SET address = ?1 WHERE address = ?2",
            both,
        )?;
        for table in [
            "monitor_alert_places",
            "check_group_members",
            "check_tag_members",
        ] {
            db.execute(&format!("DELETE FROM {table} WHERE address = ?1"), [&from])?;
        }
        db.execute(
            "UPDATE monitors SET on_status = 0, alerts_only = 0, every_minutes = 1,
                 retries = 1, resend_every = 0
              WHERE address = ?1",
            [&from],
        )?;
        if spelling {
            db.execute(
                "UPDATE monitors SET upside_down = 0, accepted = '', timeout_seconds = 0,
                     path = NULL, expect = NULL, json_path = '', json_value = '', proxy = ''
                  WHERE address = ?1",
                [&from],
            )?;
        }
    }
    Ok(())
}

/// Every address something points at, as [`same_check`] spells it.
pub(super) fn pointed_at(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    Ok(super::every_target(db, true, true, super::web::list(db)?)?
        .into_iter()
        .map(|target| same_check(&target.address))
        .collect())
}

/// The admin's own web page checks whose address an app, a website or a
/// connection has too, by [`same_check`] spelling: deleting that check takes
/// them along.
pub fn shared_web_checks(db: &Connection) -> rusqlite::Result<HashMap<String, Vec<String>>> {
    let checks = super::web::list(db)?;
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    if checks.is_empty() {
        return Ok(found);
    }
    let others: HashSet<String> = super::every_target(db, true, true, Vec::new())?
        .into_iter()
        .map(|target| same_check(&target.address))
        .collect();
    for check in checks {
        let key = same_check(&check.address);
        if others.contains(&key) {
            found.entry(key).or_default().push(check.name);
        }
    }
    Ok(found)
}

/// The turned-off checks that can be turned on again, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<Removed>> {
    let noted: Vec<Removed> = db
        .prepare("SELECT address, name FROM removed_checks")?
        .query_map([], |row| {
            Ok(Removed {
                address: row.get(0)?,
                name: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = off_boards(db)?;
    if !noted.is_empty() {
        let pointed_at = pointed_at(db)?;
        found.extend(
            noted
                .into_iter()
                .filter(|removed| pointed_at.contains(&same_check(&removed.address))),
        );
    }
    found.sort_by_key(|removed| (removed.name.to_lowercase(), same_check(&removed.address)));
    found.dedup_by_key(|removed| same_check(&removed.address));
    Ok(found)
}

/// Takes a check's row away, with its history, alert places and labels. Its
/// name, if it was there.
pub fn drop_history(db: &Connection, address: &str) -> rusqlite::Result<Option<String>> {
    let name = name_of(db, address)?;
    for table in ["monitors", "uptime_days", "uptime_checks"] {
        db.execute(
            &format!("DELETE FROM {table} WHERE address = ?1"),
            [address],
        )?;
    }
    super::words::forget_alert_places(db, address)?;
    super::groups::forget(db, address)?;
    Ok(name)
}

pub fn name_of(db: &Connection, address: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT name FROM monitors WHERE address = ?1",
        [address],
        |row| row.get(0),
    )
    .optional()
}

fn insert(db: &Connection, address: &str, name: &str, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO removed_checks (address, name, removed_at)
         VALUES (?1, ?2, ?3)",
        params![address, name, now],
    )?;
    Ok(())
}

/// After an admin deleted checks, each an address and its name: notes those
/// something still points at, and takes their lights off the dashboards. All
/// of them in one go, as looking up what points where reads everything. How
/// many were noted.
pub fn note(db: &Connection, deleted: &[(String, String)], now: i64) -> rusqlite::Result<usize> {
    if deleted.is_empty() {
        return Ok(0);
    }
    let pointed_at = pointed_at(db)?;
    let mut noted = 0;
    for (address, name) in deleted {
        if pointed_at.contains(&same_check(address)) {
            insert(db, address, name, now)?;
            noted += 1;
        }
    }
    lights(db, now)?;
    Ok(noted)
}

/// Whether the check at `address`, once deleted, is offered again under
/// "Removed checks". A public service that only a connection points at is
/// not: Bottleship no longer checks those by itself.
pub fn offered_again(db: &Connection, address: &str) -> rusqlite::Result<bool> {
    if !super::public_service(address) {
        return Ok(true);
    }
    let key = same_check(address);
    Ok(super::every_target(db, true, false, super::web::list(db)?)?
        .iter()
        .any(|target| same_check(&target.address) == key))
}

/// After the app a check came from was deleted: unless something else points
/// there, the check leaves the lists at once and its history waits. Nothing
/// is noted, so a new app at the address is checked as any other.
pub fn put_away(db: &Connection, address: &str, now: i64) -> rusqlite::Result<()> {
    let key = same_check(address);
    if pointed_at(db)?.contains(&key) {
        return Ok(());
    }
    let rows: Vec<String> = db
        .prepare("SELECT address FROM monitors")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for row in rows.iter().filter(|row| same_check(row) == key) {
        db.execute(
            "UPDATE monitors SET put_away = 1, up = NULL, misses = 0 WHERE address = ?1",
            [row],
        )?;
    }
    lights(db, now)
}

fn lights(db: &Connection, now: i64) -> rusqlite::Result<()> {
    super::tile_lights(db, now)?;
    crate::boards::apps::lights(db, now)
}

/// Turns the check at `address` on again, however it was turned off, so the
/// next round asks it. `false` when it wasn't off.
pub fn restore(db: &Connection, address: &str) -> rusqlite::Result<bool> {
    let key = same_check(address);
    let noted: Vec<String> = db
        .prepare("SELECT address FROM removed_checks")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = false;
    for spelled in noted.into_iter().filter(|noted| same_check(noted) == key) {
        db.execute("DELETE FROM removed_checks WHERE address = ?1", [spelled])?;
        found = true;
    }
    let apps: Vec<(i64, String, String)> = db
        .prepare(
            "SELECT id, address, ping_address FROM board_apps
              WHERE off_boards_since IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, app, ping) in apps {
        if check_address(&app, &ping).is_some_and(|checked| same_check(&checked) == key) {
            db.execute(
                "UPDATE board_apps SET off_boards_since = NULL WHERE id = ?1",
                [id],
            )?;
            found = true;
        }
    }
    Ok(found)
}

/// Drops the notes whose address nothing points at any more and nothing is
/// kept for.
pub fn tidy(db: &Connection) -> rusqlite::Result<()> {
    let noted: Vec<String> = db
        .prepare(
            "SELECT address FROM removed_checks
              WHERE address NOT IN (SELECT address FROM monitors)",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if noted.is_empty() {
        return Ok(());
    }
    let pointed_at = pointed_at(db)?;
    for address in noted {
        if !pointed_at.contains(&same_check(&address)) {
            db.execute("DELETE FROM removed_checks WHERE address = ?1", [address])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const FRONT: &str = "http://jellyfin.home:8096";

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "INSERT INTO board_apps (id, name, address, created_at)
             VALUES (1, 'Jellyfin', 'http://jellyfin.home:8096', 1);",
        )
        .unwrap();
        db
    }

    fn tile(db: &Connection) {
        db.execute_batch(
            "INSERT OR IGNORE INTO dashboards (id, name, position, created_at)
             VALUES (90, 'Board', 90, 1);
             INSERT INTO tiles (id, dashboard_id, kind, title, board_app_id)
             VALUES (90, 90, 'app', 'Jellyfin', 1);",
        )
        .unwrap();
    }

    fn checked(db: &Connection) -> Vec<String> {
        crate::uptime::targets(db, true)
            .unwrap()
            .into_iter()
            .map(|target| target.address)
            .collect()
    }

    fn listed(db: &Connection) -> usize {
        crate::uptime::monitors(db, 20).unwrap().len()
    }

    fn round(db: &Connection, at: i64) -> Vec<crate::uptime::Target> {
        let targets = crate::uptime::targets(db, true).unwrap();
        for target in &targets {
            crate::uptime::record(db, &[(target.clone(), true, Some(5))], at).unwrap();
        }
        targets
    }

    #[test]
    fn a_deleted_app_check_stays_away_until_turned_on_again() {
        let db = db();
        let targets = round(&db, 10);
        let name = drop_history(&db, FRONT).unwrap().unwrap();
        assert_eq!(note(&db, &[(FRONT.into(), name)], 20).unwrap(), 1);
        assert!(checked(&db).is_empty());
        // A round that was running while it was removed doesn't bring it back.
        crate::uptime::record(&db, &[(targets[0].clone(), true, Some(5))], 30).unwrap();
        assert_eq!(listed(&db), 0);
        assert_eq!(list(&db).unwrap()[0].name, "Jellyfin");
        assert!(restore(&db, FRONT).unwrap());
        assert_eq!(checked(&db), [FRONT]);
    }

    #[test]
    fn an_app_off_every_dashboard_is_not_watched_and_keeps_its_history() {
        let db = db();
        // Never on a dashboard: watched.
        assert_eq!(checked(&db), [FRONT]);
        tile(&db);
        round(&db, 10);
        db.execute("DELETE FROM tiles", []).unwrap();
        assert!(checked(&db).is_empty());
        assert_eq!(listed(&db), 0);
        assert_eq!(list(&db).unwrap()[0].address, FRONT);
        let kept: i64 = db
            .query_row("SELECT count(*) FROM uptime_checks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 1);
        // A tile pointed elsewhere counts as taken off too.
        db.execute_batch(
            "INSERT INTO board_apps (id, name, address, created_at)
             VALUES (2, 'Other', 'http://other.home:80', 1);",
        )
        .unwrap();
        tile(&db);
        db.execute("UPDATE tiles SET board_app_id = 2", []).unwrap();
        assert_eq!(list(&db).unwrap()[0].address, FRONT);
        db.execute("DELETE FROM tiles", []).unwrap();
        db.execute("DELETE FROM board_apps WHERE id = 2", [])
            .unwrap();
        // Back with a tile, history and all.
        tile(&db);
        assert_eq!(checked(&db), [FRONT]);
        assert_eq!(listed(&db), 1);
    }

    #[test]
    fn an_app_shown_somewhere_else_stays_watched() {
        let db = db();
        tile(&db);
        db.execute_batch(
            "INSERT INTO web_checks (name, address, made_at)
             VALUES ('Films', 'http://jellyfin.home:8096', 1);
             DELETE FROM tiles;",
        )
        .unwrap();
        assert_eq!(checked(&db), [FRONT]);
        assert!(list(&db).unwrap().is_empty());
    }

    #[test]
    fn a_deleted_apps_check_is_put_away_without_a_note() {
        let db = db();
        round(&db, 10);
        db.execute("DELETE FROM board_apps", []).unwrap();
        put_away(&db, FRONT, 20).unwrap();
        assert_eq!(listed(&db), 0);
        assert!(list(&db).unwrap().is_empty());
        assert!(off(&db).unwrap().is_empty());
        // A new app there, however it was added: checked, history and all.
        db.execute(
            "INSERT INTO board_apps (name, address, created_at)
             VALUES ('Films', 'http://jellyfin.home:8096', 2)",
            [],
        )
        .unwrap();
        assert_eq!(checked(&db), [FRONT]);
        assert_eq!(listed(&db), 1);
    }

    #[test]
    fn nothing_is_noted_for_an_address_nothing_points_at() {
        let db = db();
        let gone = ("http://gone.home:80".to_string(), "Gone".to_string());
        assert_eq!(note(&db, &[gone], 1).unwrap(), 0);
        put_away(&db, "http://gone.home:80", 1).unwrap();
        assert!(off(&db).unwrap().is_empty());
        note(&db, &[(FRONT.into(), "Jellyfin".into())], 1).unwrap();
        db.execute("DELETE FROM board_apps", []).unwrap();
        tidy(&db).unwrap();
        assert!(off(&db).unwrap().is_empty());
    }

    #[test]
    fn one_check_however_the_address_is_spelled() {
        let db = db();
        db.execute_batch(
            "UPDATE board_apps SET address = 'https://media.example.org';
             INSERT INTO web_checks (name, address, made_at)
             VALUES ('Media', 'https://Media.example.org/', 1);
             INSERT INTO monitors (address, name, seen_at)
             VALUES ('https://media.example.org', 'Media', 1);",
        )
        .unwrap();
        assert_eq!(checked(&db), ["https://media.example.org:443"]);
        // The other spelling's old row is left out of the lists, not erased.
        round(&db, 10);
        assert_eq!(listed(&db), 1);
    }

    #[test]
    fn two_rows_becoming_one_check_hand_over_what_was_set() {
        let db = db();
        // As 0.0.6 kept it: a connection without the port, on the status page
        // and in a group, and an app at the same address with it.
        db.execute_batch(
            "UPDATE board_apps SET address = 'https://media.example.org';
             INSERT INTO app_connections (name, kind, address, created_at)
             VALUES ('Media', 'jellyfin', 'https://media.example.org', 1);
             INSERT INTO monitors (address, name, seen_at, on_status, every_minutes, skip)
             VALUES ('https://media.example.org', 'Media', 1, 1, 5, 1),
                    ('https://media.example.org:443', 'Jellyfin', 1, 0, 1, 0);
             INSERT INTO check_groups (id, name) VALUES (1, 'Home');
             INSERT INTO check_group_members (address, group_id)
             VALUES ('https://media.example.org', 1);",
        )
        .unwrap();
        let targets = crate::uptime::targets(&db, true).unwrap();
        crate::uptime::still_seen(&db, &targets, 10).unwrap();
        let kept: (i64, i64, i64) = db
            .query_row(
                "SELECT on_status, every_minutes,
                        (SELECT count(*) FROM check_group_members m WHERE m.address = c.address)
                   FROM monitors c WHERE address = 'https://media.example.org:443'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(kept, (1, 5, 1));
        // The second copy's pause stays with it.
        let paused: i64 = db
            .query_row(
                "SELECT skip FROM monitors WHERE address = 'https://media.example.org:443'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(paused, 0);
        assert_eq!(crate::uptime::on_status_count(&db).unwrap(), 1);
        // Once: taking it off the status page stays done.
        db.execute("UPDATE monitors SET on_status = 0", []).unwrap();
        crate::uptime::still_seen(&db, &targets, 20).unwrap();
        assert_eq!(crate::uptime::on_status_count(&db).unwrap(), 0);
    }

    /// An app's address to check is kept under another spelling of it, and
    /// the app's light and its tile's still follow the check.
    #[test]
    fn a_light_follows_its_check_however_the_address_is_spelled() {
        for (typed, other) in [
            ("http://jellyfin.home:8096/", "http://jellyfin.home:8096"),
            ("https://media.home", "https://media.home:443"),
        ] {
            let db = db();
            db.execute("UPDATE board_apps SET ping_address = ?1", [typed])
                .unwrap();
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('Media', 'jellyfin', ?1, 1)",
                [other],
            )
            .unwrap();
            tile(&db);
            assert_eq!(round(&db, 10).len(), 1, "{typed}");
            crate::uptime::tile_lights(&db, 10).unwrap();
            crate::boards::apps::lights(&db, 10).unwrap();
            let lit: (Option<i64>, Option<i64>) = db
                .query_row(
                    "SELECT (SELECT up FROM board_apps WHERE id = 1),
                            (SELECT up FROM tiles WHERE id = 90)",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(lit, (Some(1), Some(1)), "{typed}");
        }
    }

    #[test]
    fn the_address_a_click_opens_keeps_what_judges_its_answer() {
        let db = db();
        db.execute_batch(
            "UPDATE board_apps SET ping_address = 'http://192.168.1.30:8096';
             INSERT INTO monitors (address, name, seen_at, on_status, every_minutes, accepted, path)
             VALUES ('http://jellyfin.home:8096', 'Jellyfin', 1, 1, 5, '401', '/status'),
                    ('http://192.168.1.30:8096', 'Jellyfin', 1, 0, 1, '', NULL);",
        )
        .unwrap();
        let targets = crate::uptime::targets(&db, true).unwrap();
        crate::uptime::still_seen(&db, &targets, 10).unwrap();
        let row = |address: &str| -> (i64, i64, String, Option<String>) {
            db.query_row(
                "SELECT on_status, every_minutes, accepted, path FROM monitors WHERE address = ?1",
                [address],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap()
        };
        assert_eq!(row("http://192.168.1.30:8096"), (1, 5, String::new(), None));
        assert_eq!(
            row("http://jellyfin.home:8096"),
            (0, 1, "401".to_string(), Some("/status".to_string()))
        );
    }

    #[test]
    fn an_app_on_the_public_status_page_stays_watched() {
        let db = db();
        tile(&db);
        round(&db, 10);
        db.execute("UPDATE monitors SET on_status = 1", []).unwrap();
        db.execute("DELETE FROM tiles", []).unwrap();
        assert_eq!(checked(&db), [FRONT]);
        db.execute("UPDATE monitors SET on_status = 0", []).unwrap();
        assert!(checked(&db).is_empty());
    }

    #[test]
    fn a_public_service_check_deleted_during_a_round_stays_deleted() {
        let db = db();
        db.execute_batch(
            "DELETE FROM board_apps;
             INSERT INTO app_connections (name, kind, address, created_at)
             VALUES ('Releases', 'github', 'https://api.github.com', 1);
             INSERT INTO monitors (address, name, seen_at)
             VALUES ('https://api.github.com', 'Releases', 1);",
        )
        .unwrap();
        let targets = crate::uptime::targets(&db, true).unwrap();
        assert!(!offered_again(&db, "https://api.github.com").unwrap());
        drop_history(&db, "https://api.github.com").unwrap();
        crate::uptime::record(&db, &[(targets[0].clone(), true, Some(5))], 30).unwrap();
        let rows: i64 = db
            .query_row("SELECT count(*) FROM monitors", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn a_public_service_is_not_watched_unless_it_already_is() {
        let db = db();
        db.execute_batch(
            "DELETE FROM board_apps;
             INSERT INTO app_connections (name, kind, address, created_at)
             VALUES ('Releases', 'github', 'https://api.github.com', 1);",
        )
        .unwrap();
        assert!(checked(&db).is_empty());
        db.execute(
            "INSERT INTO monitors (address, name, seen_at)
             VALUES ('https://api.github.com', 'Releases', 1)",
            [],
        )
        .unwrap();
        assert_eq!(checked(&db), ["https://api.github.com"]);
    }
}
