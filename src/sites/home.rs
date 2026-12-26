//! The admin's own Home becomes a page (#464, 2026-12-03: "Your own
//! Home" becomes an ordinary HTML page, and an own Home uploaded before moves over
//! as a page).
//!
//! Until 0.0.2 an admin could upload one HTML file or a zip on Settings ->
//! Homepage as "Your own Home", shown sandboxed at `/`. Every page can hold
//! HTML now, and Home picks a page for each kind of person, so at its next
//! start Bottleship moves each site's own Home over: a page called "Home",
//! shown full screen, with every kept version (the files stay where they
//! are in the store), the outside sites it was allowed, and every Home
//! choice that named it pointing at the page instead. The admins are told.
//! The old tables (`home_versions`, `home_files`, `home_live`) are left
//! empty.

use rusqlite::{Connection, OptionalExtension};

use super::Sites;
use crate::auth::AuthError;
use crate::hub_site::HubSiteId;

/// The Home settings that hold a choice, with who each is for, lowest
/// rank first (see `crate::auth::settings::HOME_KEYS`).
const AUDIENCE_KEYS: [&str; 5] = [
    "home_visitors",
    "home_users",
    "home_power_users",
    "home_super_users",
    "home_admins",
];

/// What the moved page is called.
const TITLE: &str = "Home";

/// The page's web address, or the first of these free on that site.
const SLUGS: [&str; 2] = ["home", "own-home"];

/// The moved page, for the notice and the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub page: i64,
    pub slug: String,
}

impl Sites {
    /// Moves every site's own Home over as a page (see the module notes).
    /// Safe to run at every start: once moved there is nothing left to
    /// move. A Home choice that named an own Home with nothing live goes
    /// back to the default (it already showed the default).
    pub async fn move_own_homes_to_pages(&self, now: i64) -> Result<Vec<Moved>, AuthError> {
        self.run(move |db| {
            let hubs: Vec<HubSiteId> = db
                .prepare(
                    "SELECT hub_site_id FROM home_live WHERE version_id IS NOT NULL
                     ORDER BY hub_site_id",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut moved = Vec::new();
            for hub in hubs {
                moved.push(move_one(db, hub, now)?);
            }
            // Anything still naming an own Home: back to the default.
            db.prepare(
                "UPDATE hub_site_settings
                 SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
                 WHERE value = 'custom' AND key IN
                   ('home_visitors', 'home_users', 'home_power_users',
                    'home_super_users', 'home_admins')",
            )?
            .execute([])?;
            if !moved.is_empty() {
                tell_admins(db, &moved, now)?;
            }
            Ok(moved)
        })
        .await
    }
}

fn move_one(db: &Connection, hub: HubSiteId, now: i64) -> rusqlite::Result<Moved> {
    // Who had the own Home: the page is open to the lowest of them, so
    // nobody who saw it loses it and nobody who didn't gains it.
    let mut lowest = None;
    for (index, key) in AUDIENCE_KEYS.iter().enumerate() {
        let value: Option<String> = db
            .query_row(
                "SELECT value FROM hub_site_settings WHERE hub_site_id = ?1 AND key = ?2",
                rusqlite::params![hub, key],
                |row| row.get(0),
            )
            .optional()?;
        if value.as_deref() == Some("custom") {
            lowest = Some(index);
            break;
        }
    }
    let (visibility, min_rank) = match lowest {
        Some(0) => ("everyone", "user"),
        Some(1) => ("signed_in", "user"),
        Some(2) => ("signed_in", "power_user"),
        Some(3) => ("signed_in", "super_user"),
        _ => ("admins", "user"),
    };
    let slug = free_slug(db, hub)?;
    let position: i64 = db.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM pages WHERE hub_site_id = ?1",
        [hub],
        |row| row.get(0),
    )?;
    db.prepare(
        "INSERT INTO pages (hub_site_id, title, slug, body, layout, position, draft,
                            visibility, min_rank, created_at, updated_at, html, framed)
         VALUES (?1, ?2, ?3, '', 'plain', ?4, 0, ?5, ?6, ?7, ?7, 1, 0)",
    )?
    .execute(rusqlite::params![
        hub, TITLE, slug, position, visibility, min_rank, now
    ])?;
    let page = db.last_insert_rowid();

    let versions: Vec<i64> = db
        .prepare("SELECT id FROM home_versions WHERE hub_site_id = ?1 ORDER BY number")?
        .query_map([hub], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let live: Option<i64> = db
        .query_row(
            "SELECT version_id FROM home_live WHERE hub_site_id = ?1",
            [hub],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    for old in versions {
        db.prepare(
            "INSERT INTO page_versions (page_id, number, uploaded_at, uploaded_by, file_name,
                                        file_count, total_bytes, secret)
             SELECT ?1, number, uploaded_at, uploaded_by, file_name, file_count, total_bytes,
                    lower(hex(randomblob(16)))
             FROM home_versions WHERE id = ?2",
        )?
        .execute([page, old])?;
        let new = db.last_insert_rowid();
        db.prepare(
            "INSERT INTO page_files (version_id, path, hash)
             SELECT ?1, path, hash FROM home_files WHERE version_id = ?2",
        )?
        .execute([new, old])?;
        if live == Some(old) {
            db.prepare("INSERT INTO page_live (page_id, version_id) VALUES (?1, ?2)")?
                .execute([page, new])?;
        }
    }

    // Every Home choice that named the own Home now names the page.
    db.prepare(
        "UPDATE hub_site_settings SET value = ?1
         WHERE hub_site_id = ?2 AND value = 'custom' AND key IN
           ('home_visitors', 'home_users', 'home_power_users',
            'home_super_users', 'home_admins')",
    )?
    .execute(rusqlite::params![format!("page:{page}"), hub])?;

    // The old rows go; the files stay in the store, named by the page now.
    db.prepare("DELETE FROM home_versions WHERE hub_site_id = ?1")?
        .execute([hub])?;
    Ok(Moved { page, slug })
}

fn free_slug(db: &Connection, hub: HubSiteId) -> rusqlite::Result<String> {
    let taken = |slug: &str| -> rusqlite::Result<bool> {
        db.query_row(
            "SELECT EXISTS (SELECT 1 FROM pages WHERE hub_site_id = ?1 AND slug = ?2)",
            rusqlite::params![hub, slug],
            |row| row.get(0),
        )
    };
    for slug in SLUGS {
        if !taken(slug)? {
            return Ok(slug.to_string());
        }
    }
    let mut number = 2;
    loop {
        let slug = format!("own-home-{number}");
        if !taken(&slug)? {
            return Ok(slug);
        }
        number += 1;
    }
}

fn tell_admins(db: &Connection, moved: &[Moved], now: i64) -> rusqlite::Result<()> {
    let addresses: Vec<String> = moved
        .iter()
        .map(|moved| format!("/p/{}", moved.slug))
        .collect();
    let body = format!(
        "Every page can show your own HTML now, so your own Home moved over as an ordinary page called \"Home\" ({}), shown full screen. Its versions and the sites it may load files from came along, and Settings > Landing and homepage now picks that page wherever it picked your own Home. Edit it in Pages like any other page.",
        addresses.join(", ")
    );
    let admins: Vec<i64> = db
        .prepare("SELECT id FROM accounts WHERE role = 'admin'")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for admin in admins {
        crate::notifications::add(
            db,
            admin,
            "own_home_moved",
            "Your own Home is now a page",
            &body,
            now,
        )?;
    }
    Ok(())
}
