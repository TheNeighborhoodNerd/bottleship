//! Apps shared by every board (step s64, 64c, f159), like Homarr's apps
//! (dissection section 5): a name, a description, an icon, the address a
//! click opens and the address the status check asks. An app item on any
//! board points at one, so changing the app changes it everywhere.
//!
//! The status is uptime monitoring's ([`crate::uptime`]): any answer below 500
//! is up, which is Homarr's rule too. Here are the pieces the boards need:
//! which address to check, and keeping step 9's app tiles and their app in
//! step until the Apps page (later in 64c) edits apps on their own.

use crate::hub_site::HubSiteId;
use rusqlite::{Connection, OptionalExtension, params};

/// The address the status check asks for an app: its ping address when it
/// has one, else its machine's front page (as for step 9's app tiles).
pub fn check_address(address: &str, ping_address: &str) -> Option<String> {
    if !ping_address.is_empty() {
        return crate::fetch::AppAddress::parse_connection(ping_address)
            .map(|_| ping_address.to_string());
    }
    crate::uptime::front_page(address)
}

/// The first app of `site` whose check is at `address`.
pub fn checked_at(
    db: &Connection,
    site: HubSiteId,
    address: &str,
) -> rusqlite::Result<Option<i64>> {
    let apps: Vec<(i64, String, String)> = db
        .prepare(
            "SELECT id, address, ping_address FROM board_apps
              WHERE hub_site_id = ?1 ORDER BY id",
        )?
        .query_map([site], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let key = crate::uptime::same_check(address);
    Ok(apps
        .into_iter()
        .find(|(_, app, ping)| {
            check_address(app, ping)
                .is_some_and(|checked| crate::uptime::same_check(&checked) == key)
        })
        .map(|(id, ..)| id))
}

/// Makes or updates the app behind an app tile from the tile's title,
/// address and icon. Call after step 9's admin form adds or saves an app
/// tile, or sets its icon. Other kinds are left alone.
pub fn sync_from_tile(db: &Connection, tile: i64) -> rusqlite::Result<()> {
    // Kind, title, address, icon and app of the tile.
    type TileRow = (String, String, String, Option<String>, Option<i64>, String);
    let row: Option<TileRow> = db
        .query_row(
            "SELECT kind, title, address, icon, board_app_id, body FROM tiles WHERE id = ?1",
            [tile],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()?;
    let Some((kind, title, address, icon, app, description)) = row else {
        return Ok(());
    };
    if kind != "app" {
        return Ok(());
    }
    let name = app_name(&title, &address);
    match app {
        Some(app) => {
            // The tile's one-line description (#528) is kept only when it
            // has one: an empty body never wipes what the Apps page wrote.
            // A tile with no icon of its own shows the app's, so saving it
            // leaves that one alone.
            db.execute(
                "UPDATE board_apps SET name = ?1, address = ?2, icon = COALESCE(?3, icon),
                     description = CASE WHEN ?5 = '' THEN description ELSE ?5 END
                 WHERE id = ?4",
                params![name, address, icon, app, description],
            )?;
            // The other items showing it keep their copies the same (#380).
            db.execute(
                "UPDATE tiles SET title = ?1, address = ?2 WHERE board_app_id = ?3 AND id != ?4",
                params![name, address, app, tile],
            )?;
        }
        None => {
            // On the site of the tile's board (step 48b).
            let added = db.execute(
                "INSERT INTO board_apps (name, address, icon, description, created_at, hub_site_id)
                 SELECT ?1, ?2, ?3, ?5, CAST(strftime('%s', 'now') AS INTEGER), d.hub_site_id
                   FROM tiles t JOIN dashboards d ON d.id = t.dashboard_id WHERE t.id = ?4",
                params![name, address, icon, tile, description],
            )?;
            if added != 1 {
                // The tile (or its board) is gone: there's no app to link.
                return Ok(());
            }
            db.execute(
                "UPDATE tiles SET board_app_id = ?1 WHERE id = ?2",
                params![db.last_insert_rowid(), tile],
            )?;
            // A new app is checked, whatever was removed at its address before.
            if let Some(checked) = check_address(&address, "") {
                crate::uptime::removed::restore(db, &checked)?;
            }
            // Its light at once, not at the next minute (#289).
            crate::uptime::check_soon();
        }
    }
    Ok(())
}

/// The app behind a tile has an icon of its own.
pub fn tile_app_has_icon(db: &Connection, tile: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM tiles t JOIN board_apps b ON b.id = t.board_app_id
          WHERE t.id = ?1 AND b.icon IS NOT NULL)",
        [tile],
        |row| row.get(0),
    )
}

/// "No icon" was chosen on a tile: its app loses the icon too, and none is
/// looked for by itself again.
pub fn clear_icon(db: &Connection, tile: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE board_apps SET icon = NULL, letter_chosen = 1
          WHERE id = (SELECT board_app_id FROM tiles WHERE id = ?1 AND kind = 'app')",
        [tile],
    )?;
    Ok(())
}

/// Migration 0074: every step 9 app tile gets an app. Tiles with the same
/// title and address (the same app put on two dashboards) share one.
pub(crate) fn convert_app_tiles(db: &Connection) -> rusqlite::Result<()> {
    // Each tile with the site of its board: apps are kept per site (step 48b).
    type OldTile = (i64, String, String, Option<String>, i64);
    let tiles: Vec<OldTile> = db
        .prepare(
            "SELECT t.id, t.title, t.address, t.icon, d.hub_site_id
             FROM tiles t JOIN dashboards d ON d.id = t.dashboard_id
             WHERE t.kind = 'app' ORDER BY t.id",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (tile, title, address, icon, site) in tiles {
        let name = app_name(&title, &address);
        let existing: Option<i64> = db
            .query_row(
                "SELECT id FROM board_apps WHERE name = ?1 AND address = ?2 AND hub_site_id = ?3",
                params![name, address, site],
                |row| row.get(0),
            )
            .optional()?;
        let app = match existing {
            Some(app) => app,
            None => {
                db.execute(
                    "INSERT INTO board_apps (name, address, icon, created_at, hub_site_id)
                     VALUES (?1, ?2, ?3, CAST(strftime('%s', 'now') AS INTEGER), ?4)",
                    params![name, address, icon, site],
                )?;
                db.last_insert_rowid()
            }
        };
        db.execute(
            "UPDATE tiles SET board_app_id = ?1 WHERE id = ?2",
            params![app, tile],
        )?;
    }
    Ok(())
}

/// An app's name: the tile's title, or its address's machine when the
/// title is empty, cut to the 64 characters an app name may have.
pub(crate) fn app_name(title: &str, address: &str) -> String {
    let name = title.trim();
    let name = if name.is_empty() {
        crate::dashboards::check::target(address)
            .map_or_else(|| "App".to_string(), |(host, _)| host)
    } else {
        name.to_string()
    };
    name.chars().take(64).collect()
}

/// After a round of checks: each app's light and time from its address's
/// monitor (none, or a skipped one, shows no light rather than an old one).
pub fn lights(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let apps: Vec<(i64, String, String)> = db
        .prepare("SELECT id, address, ping_address FROM board_apps")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let kept = crate::uptime::kept_addresses(db)?;
    for (id, address, ping_address) in apps {
        let found: Option<(Option<i64>, Option<i64>)> = match check_address(&address, &ping_address)
        {
            None => None,
            Some(checked) => db
                .query_row(
                    "SELECT up, last_ms FROM monitors WHERE address = ?1 AND skip = 0",
                    [&crate::uptime::kept_as(&kept, checked)],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?,
        };
        let (up, ms) = found.unwrap_or((None, None));
        db.execute(
            "UPDATE board_apps SET up = ?1, ms = ?2, checked_at = ?3 WHERE id = ?4",
            params![up, ms, now, id],
        )?;
    }
    Ok(())
}

/// What asking an app's address once showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tried {
    /// Answered, and the page does not forbid a frame.
    Answers,
    /// Answered, but its headers forbid being shown in a frame.
    NoFrame,
    /// No answer (or not an address that may be asked).
    Down,
}

impl Tried {
    /// The worse of two results (down, then no frame, then answers).
    pub fn worse(self, other: Self) -> Self {
        match (self, other) {
            (Self::Down, _) | (_, Self::Down) => Self::Down,
            (Self::NoFrame, _) | (_, Self::NoFrame) => Self::NoFrame,
            _ => Self::Answers,
        }
    }

    /// The code the Apps page reads a result from.
    pub fn notice(self) -> &'static str {
        match self {
            Self::Answers => "test_ok",
            Self::NoFrame => "test_noframe",
            Self::Down => "test_down",
        }
    }
}

/// Whether an answer's headers forbid being shown in a frame: an
/// `X-Frame-Options` of any kind, or a content policy with `frame-ancestors`.
pub fn forbids_frames(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("x-frame-options")
            || (name.eq_ignore_ascii_case("content-security-policy")
                && value.to_ascii_lowercase().contains("frame-ancestors"))
    })
}

/// Asks `address` once (the same vetting and limits as every outside
/// request) and says what came back. Nothing is kept.
pub async fn try_address(address: &str) -> Tried {
    let Some(parsed) = crate::fetch::AppAddress::parse_connection(address) else {
        return Tried::Down;
    };
    let request = crate::fetch::Request {
        method: "GET",
        path: "",
        headers: &[],
        json: None,
        form: None,
    };
    match crate::fetch::send(&parsed, &request).await {
        Ok(answer) if forbids_frames(&answer.headers) => Tried::NoFrame,
        Ok(_) => Tried::Answers,
        Err(_) => Tried::Down,
    }
}

/// One app, as the Apps page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardApp {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub address: String,
    pub ping_address: String,
    /// What people on the home network open instead of `address` (empty: none).
    pub home_address: String,
    /// The last check: up, down, or not checked yet.
    pub up: Option<bool>,
    pub ms: Option<i64>,
    /// How many items on boards show it.
    pub items: i64,
    /// Whether its items show a picture: its own, or that of Bottleship's
    /// app at the same address.
    pub has_icon: bool,
}

/// What an admin typed for an app.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppForm {
    pub name: String,
    pub description: String,
    pub address: String,
    pub ping_address: String,
    /// For people on the home network, when it differs (empty: none).
    pub home_address: String,
}

/// Why an app wasn't saved, with the field it is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppRefused {
    NameMissing,
    NameTooLong,
    DescriptionTooLong,
    /// Not an `http://` or `https://` address.
    AddressBad,
    PingAddressBad,
    HomeAddressBad,
}

impl AppRefused {
    pub fn field(self) -> &'static str {
        match self {
            Self::NameMissing | Self::NameTooLong => "name",
            Self::DescriptionTooLong => "description",
            Self::AddressBad => "address",
            Self::PingAddressBad => "ping_address",
            Self::HomeAddressBad => "home_address",
        }
    }
}

pub const MAX_APP_NAME_CHARS: usize = 64;
pub const MAX_APP_DESCRIPTION_CHARS: usize = 512;

/// Checks and tidies what was typed. Both addresses may be empty (an app
/// with nothing to open is a label; without a ping address the address is
/// checked); otherwise each must be a plain web address.
pub fn check_form(form: &AppForm) -> Result<AppForm, Vec<AppRefused>> {
    let mut refused = Vec::new();
    let name = form.name.trim().to_string();
    if name.is_empty() {
        refused.push(AppRefused::NameMissing);
    } else if name.chars().count() > MAX_APP_NAME_CHARS {
        refused.push(AppRefused::NameTooLong);
    }
    let description = form.description.trim().to_string();
    if description.chars().count() > MAX_APP_DESCRIPTION_CHARS {
        refused.push(AppRefused::DescriptionTooLong);
    }
    let address = match form.address.trim() {
        "" => String::new(),
        typed => crate::dashboards::check_address(typed).unwrap_or_else(|_| {
            refused.push(AppRefused::AddressBad);
            String::new()
        }),
    };
    let ping_address = match form.ping_address.trim() {
        "" => String::new(),
        typed => crate::dashboards::check_address(typed).unwrap_or_else(|_| {
            refused.push(AppRefused::PingAddressBad);
            String::new()
        }),
    };
    let home_address = match form.home_address.trim() {
        "" => String::new(),
        typed => crate::dashboards::check_address(typed).unwrap_or_else(|_| {
            refused.push(AppRefused::HomeAddressBad);
            String::new()
        }),
    };
    if refused.is_empty() {
        Ok(AppForm {
            name,
            description,
            address,
            ping_address,
            home_address,
        })
    } else {
        Err(refused)
    }
}

/// Every app on `site`, by name.
pub fn list(db: &Connection, site: HubSiteId) -> rusqlite::Result<Vec<BoardApp>> {
    db.prepare(
        "SELECT a.id, a.name, a.description, a.address, a.ping_address, a.home_address, a.up, a.ms,
                (SELECT COUNT(*) FROM tiles t WHERE t.board_app_id = a.id),
                a.icon IS NOT NULL OR EXISTS (
                    SELECT 1 FROM apps p
                      JOIN sidebar_items s ON s.kind = 'app' AND s.target = p.id
                       AND s.hub_site_id = p.hub_site_id
                     WHERE p.hub_site_id = a.hub_site_id AND s.icon IS NOT NULL
                       AND p.address = rtrim(replace(replace(lower(a.address),
                               'https://', ''), 'http://', ''), '/'))
         FROM board_apps a WHERE a.hub_site_id = ?1 ORDER BY a.name COLLATE NOCASE, a.id",
    )?
    .query_map([site], |row| {
        let up: Option<i64> = row.get(6)?;
        Ok(BoardApp {
            id: row.get(0)?,
            name: row.get(1)?,
            description: row.get(2)?,
            address: row.get(3)?,
            ping_address: row.get(4)?,
            home_address: row.get(5)?,
            up: up.map(|up| up == 1),
            ms: row.get(7)?,
            items: row.get(8)?,
            has_icon: row.get(9)?,
        })
    })?
    .collect()
}

/// Adds an app (`id` none) or changes one. Returns its id, or `None` when
/// the app to change is gone. Items showing it change with it; their light
/// waits for the next check when an address changed.
pub fn save(
    db: &Connection,
    site: HubSiteId,
    id: Option<i64>,
    form: &AppForm,
) -> rusqlite::Result<Option<i64>> {
    match id {
        None => {
            db.execute(
                "INSERT INTO board_apps
                     (name, description, address, ping_address, home_address, created_at, hub_site_id)
                 VALUES (?1, ?2, ?3, ?4, ?6, CAST(strftime('%s', 'now') AS INTEGER), ?5)",
                params![
                    form.name,
                    form.description,
                    form.address,
                    form.ping_address,
                    site,
                    form.home_address
                ],
            )?;
            let id = db.last_insert_rowid();
            // A new app is checked, whatever was removed at its address before.
            if let Some(checked) = check_address(&form.address, &form.ping_address) {
                crate::uptime::removed::restore(db, &checked)?;
            }
            crate::uptime::check_soon();
            Ok(Some(id))
        }
        Some(id) => {
            let before: Option<(String, String)> = db
                .query_row(
                    "SELECT address, ping_address FROM board_apps
                      WHERE id = ?1 AND hub_site_id = ?2",
                    params![id, site],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let changed = db.execute(
                "UPDATE board_apps SET name = ?1, description = ?2,
                     up = CASE WHEN address = ?3 AND ping_address = ?4 THEN up ELSE NULL END,
                     address = ?3, ping_address = ?4, home_address = ?7
                 WHERE id = ?5 AND hub_site_id = ?6",
                params![
                    form.name,
                    form.description,
                    form.address,
                    form.ping_address,
                    id,
                    site,
                    form.home_address
                ],
            )?;
            if changed == 1 {
                // The items' own copies follow (#380): choosing an item's
                // icon writes its copy back to the app, and uptime checks
                // read the item's address.
                db.execute(
                    "UPDATE tiles SET title = ?1, address = ?2 WHERE board_app_id = ?3",
                    params![form.name, form.address, id],
                )?;
            }
            // Moved to another address: that one is checked.
            let new = check_address(&form.address, &form.ping_address);
            if let Some((address, ping)) = before
                && changed == 1
                && check_address(&address, &ping) != new
                && let Some(new) = new
            {
                crate::uptime::removed::restore(db, &new)?;
            }
            Ok((changed == 1).then_some(id))
        }
    }
}

/// Removes an app. Items that showed it keep their own last name and
/// address (Homarr shows "app not found"; a working link is kinder).
pub fn remove(db: &Connection, site: HubSiteId, id: i64) -> rusqlite::Result<Option<String>> {
    let found: Option<(String, String, String)> = db
        .query_row(
            "SELECT name, address, ping_address FROM board_apps
              WHERE id = ?1 AND hub_site_id = ?2",
            params![id, site],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let checked = found
        .as_ref()
        .and_then(|(_, address, ping)| check_address(address, ping));
    // With an address to check, the address a click opens may still have the
    // row it had before the two became one.
    let clicked = found
        .as_ref()
        .filter(|(_, _, ping)| !ping.is_empty())
        .and_then(|(_, address, _)| crate::uptime::front_page(address));
    let name = found.map(|(name, ..)| name);
    if name.is_some() {
        db.execute("DELETE FROM board_apps WHERE id = ?1", [id])?;
        // Its check leaves the lists now, unless something else (a tile,
        // another app) still points there. The history waits its usual 30
        // days.
        let now = jiff::Timestamp::now().as_second();
        for address in checked.iter().chain(clicked.iter()) {
            crate::uptime::removed::put_away(db, address, now)?;
        }
        // Its note of a removed check goes, unless something else still
        // points at the address.
        crate::uptime::removed::tidy(db)?;
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_forbidden_by_either_header() {
        let header = |name: &str, value: &str| vec![(name.to_string(), value.to_string())];
        assert!(forbids_frames(&header("X-Frame-Options", "SAMEORIGIN")));
        assert!(forbids_frames(&header(
            "content-security-policy",
            "default-src 'self'; frame-ancestors 'none'"
        )));
        assert!(!forbids_frames(&header(
            "content-security-policy",
            "default-src 'self'"
        )));
        assert!(!forbids_frames(&[]));
        assert_eq!(Tried::Answers.worse(Tried::NoFrame), Tried::NoFrame);
        assert_eq!(Tried::NoFrame.worse(Tried::Down), Tried::Down);
    }

    #[test]
    fn the_app_form_is_checked() {
        let good = AppForm {
            name: " Jellyfin ".into(),
            description: String::new(),
            address: "http://media.lan:8096".into(),
            ping_address: String::new(),
            home_address: String::new(),
        };
        assert_eq!(
            check_form(&good).map(|form| form.name),
            Ok("Jellyfin".to_string())
        );
        let bad = AppForm {
            name: String::new(),
            description: "x".repeat(513),
            address: "javascript:alert(1)".into(),
            ping_address: "ftp://x".into(),
            home_address: String::new(),
        };
        assert_eq!(
            check_form(&bad),
            Err(vec![
                AppRefused::NameMissing,
                AppRefused::DescriptionTooLong,
                AppRefused::AddressBad,
                AppRefused::PingAddressBad
            ])
        );
    }

    #[test]
    fn app_names_fall_back_to_the_machine() {
        assert_eq!(app_name(" Jellyfin ", "http://media.lan:8096"), "Jellyfin");
        assert_eq!(app_name("", "http://media.lan:8096/web"), "media.lan");
        assert_eq!(app_name("", "not an address"), "App");
        assert_eq!(app_name(&"x".repeat(80), "").chars().count(), 64);
    }

    #[test]
    fn the_check_asks_the_ping_address_or_the_front_page() {
        assert_eq!(
            check_address("http://media.lan:8096/web#x", ""),
            Some("http://media.lan:8096".to_string())
        );
        assert_eq!(check_address("not an address", ""), None);
    }

    /// Two dashboards with the same app share one; another app gets its own;
    /// editing a tile in the old form changes its app.
    #[test]
    fn app_tiles_get_shared_apps() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        crate::db::migrate_to(&mut connection, 85)?;
        connection.execute_batch(
            "INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'A', 0, 0), (2, 'B', 1, 0);
             INSERT INTO tiles (id, dashboard_id, kind, title, address, icon) VALUES
                 (10, 1, 'app', 'Jellyfin', 'http://media.lan:8096', 'selfhst/jellyfin'),
                 (11, 2, 'app', 'Jellyfin', 'http://media.lan:8096', NULL),
                 (12, 2, 'app', 'Sonarr', 'http://tv.lan:8989', NULL),
                 (13, 2, 'note', 'Hi', '', NULL);",
        )?;
        crate::db::migrate(&mut connection)?;
        let app_of = |tile: i64| -> rusqlite::Result<Option<i64>> {
            connection.query_row(
                "SELECT board_app_id FROM tiles WHERE id = ?1",
                [tile],
                |row| row.get(0),
            )
        };
        assert_eq!(app_of(10)?, app_of(11)?);
        assert_ne!(app_of(10)?, app_of(12)?);
        assert_eq!(app_of(13)?, None);
        let apps: i64 =
            connection.query_row("SELECT COUNT(*) FROM board_apps", [], |row| row.get(0))?;
        assert_eq!(apps, 2);
        let icon: Option<String> = connection.query_row(
            "SELECT icon FROM board_apps WHERE name = 'Jellyfin'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(icon.as_deref(), Some("selfhst/jellyfin"));

        connection.execute("UPDATE tiles SET title = 'Media' WHERE id = 11", [])?;
        sync_from_tile(&connection, 11)?;
        let name: String = connection.query_row(
            "SELECT a.name FROM board_apps a JOIN tiles t ON t.board_app_id = a.id WHERE t.id = 10",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(name, "Media", "one app, changed everywhere");
        let copy = |tile: i64| -> rusqlite::Result<(String, String)> {
            connection.query_row(
                "SELECT title, address FROM tiles WHERE id = ?1",
                [tile],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        };
        assert_eq!(copy(10)?.0, "Media", "the other item's copy too (#380)");

        // #380: an app changed under Board apps stays changed when one of
        // its items is saved again (choosing its icon), and uptime checks
        // read the new address from the items.
        let app = app_of(10)?.ok_or("no app")?;
        let form = AppForm {
            name: "Films".to_string(),
            description: String::new(),
            address: "http://films.lan:8096".to_string(),
            ping_address: String::new(),
            home_address: String::new(),
        };
        save(&connection, HubSiteId::MAIN, Some(app), &form)?;
        for tile in [10, 11] {
            assert_eq!(
                copy(tile)?,
                ("Films".to_string(), "http://films.lan:8096".to_string())
            );
        }
        connection.execute("UPDATE tiles SET icon = 'selfhst/plex' WHERE id = 10", [])?;
        sync_from_tile(&connection, 10)?;
        let (name, address): (String, String) = connection.query_row(
            "SELECT name, address FROM board_apps WHERE id = ?1",
            [app],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(name, "Films");
        assert_eq!(address, "http://films.lan:8096");
        Ok(())
    }
}
