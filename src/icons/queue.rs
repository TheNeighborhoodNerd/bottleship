//! Apps waiting for an icon (#673). The writing connection itself notes each
//! app that is new, renamed or moved and has none, so no way in can forget to
//! ask. The list is kept in memory: a restart drops it, and "Get its icon"
//! asks again.

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use super::{Icons, names_for};
use crate::db::DbError;
use crate::hub_site::HubSiteId;

/// How many are looked for at the same time.
const AT_ONCE: i64 = 3;
/// How long one search may take.
const WAIT: Duration = Duration::from_secs(10);
/// How often the list is looked at while it is empty.
const IDLE: Duration = Duration::from_secs(2);

/// A list of at most 5000, and the triggers that fill it. Temporary ones:
/// they live as long as the writing connection, and a change that is rolled
/// back takes its entry with it.
const WATCH: &str = "
CREATE TEMP TABLE icons_wanted (
    subdomain INTEGER NOT NULL,
    app INTEGER NOT NULL,
    PRIMARY KEY (subdomain, app)
) WITHOUT ROWID;
CREATE TEMP TRIGGER icon_for_new_board_app AFTER INSERT ON main.board_apps
WHEN NEW.icon IS NULL
BEGIN
    INSERT INTO icons_wanted (subdomain, app) SELECT 0, NEW.id
     WHERE NOT EXISTS (SELECT 1 FROM icons_wanted WHERE subdomain = 0 AND app = NEW.id)
       AND (SELECT COUNT(*) FROM icons_wanted) < 5000;
END;
CREATE TEMP TRIGGER icon_for_changed_board_app
AFTER UPDATE OF name, address, home_address ON main.board_apps
WHEN NEW.icon IS NULL AND (OLD.name IS NOT NEW.name OR OLD.address IS NOT NEW.address
     OR OLD.home_address IS NOT NEW.home_address)
BEGIN
    INSERT INTO icons_wanted (subdomain, app) SELECT 0, NEW.id
     WHERE NOT EXISTS (SELECT 1 FROM icons_wanted WHERE subdomain = 0 AND app = NEW.id)
       AND (SELECT COUNT(*) FROM icons_wanted) < 5000;
END;
CREATE TEMP TRIGGER icon_for_new_app AFTER INSERT ON main.apps
BEGIN
    INSERT INTO icons_wanted (subdomain, app) SELECT 1, NEW.id
     WHERE NOT EXISTS (SELECT 1 FROM icons_wanted WHERE subdomain = 1 AND app = NEW.id)
       AND (SELECT COUNT(*) FROM icons_wanted) < 5000;
END;
CREATE TEMP TRIGGER icon_for_changed_app AFTER UPDATE OF name, address, upstream ON main.apps
WHEN OLD.name IS NOT NEW.name OR OLD.address IS NOT NEW.address
     OR OLD.upstream IS NOT NEW.upstream
BEGIN
    INSERT INTO icons_wanted (subdomain, app) SELECT 1, NEW.id
     WHERE NOT EXISTS (SELECT 1 FROM icons_wanted WHERE subdomain = 1 AND app = NEW.id)
       AND (SELECT COUNT(*) FROM icons_wanted) < 5000;
END;
";

/// Starts noting apps on this connection, once its layout is up to date.
pub(crate) fn watch(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(WATCH)
}

/// Takes a dashboard app off the list, for an import that chooses its icons
/// itself. Called in the import's own transaction.
pub(crate) fn skip(db: &Connection, board_app: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM icons_wanted WHERE subdomain = 0 AND app = ?1",
        [board_app],
    )?;
    Ok(())
}

/// [`skip`] for the app behind a tile.
pub(crate) fn skip_tile(db: &Connection, tile: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM icons_wanted WHERE subdomain = 0
            AND app = (SELECT board_app_id FROM tiles WHERE id = ?1)",
        [tile],
    )?;
    Ok(())
}

/// Up to [`AT_ONCE`] entries, taken off the list.
fn take(db: &Connection) -> rusqlite::Result<Vec<(bool, i64)>> {
    let some: Vec<(bool, i64)> = db
        .prepare("SELECT subdomain, app FROM icons_wanted ORDER BY subdomain, app LIMIT ?1")?
        .query_map([AT_ONCE], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (subdomain, app) in &some {
        db.execute(
            "DELETE FROM icons_wanted WHERE subdomain = ?1 AND app = ?2",
            (subdomain, app),
        )?;
    }
    Ok(some)
}

/// What an app was called and where it was when its search began.
struct Asked {
    subdomain: bool,
    app: i64,
    site: HubSiteId,
    name: String,
    address: String,
    addresses: [String; 2],
}

/// The app, if it is still there and still has no icon.
fn asked(db: &Connection, subdomain: bool, app: i64) -> rusqlite::Result<Option<Asked>> {
    if subdomain {
        let row: Option<(HubSiteId, String, String, String)> = db
            .prepare("SELECT hub_site_id, name, address, upstream FROM apps WHERE id = ?1")?
            .query_row([app], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .optional()?;
        let Some((site, name, address, upstream)) = row else {
            return Ok(None);
        };
        if crate::sidebar::app_has_icon(db, site, app)? {
            return Ok(None);
        }
        // Where it runs first: its own address may ask visitors to sign in.
        let public = ["https://", address.as_str()].concat();
        return Ok(Some(Asked {
            subdomain,
            app,
            site,
            name,
            address,
            addresses: [upstream, public],
        }));
    }
    let row: Option<HubSiteId> = db
        .prepare("SELECT hub_site_id FROM board_apps WHERE id = ?1")?
        .query_row([app], |row| row.get(0))
        .optional()?;
    let Some(site) = row else {
        return Ok(None);
    };
    // An icon of its own, or the one its subdomain app has.
    let found = crate::boards::apps::list(db, site)?
        .into_iter()
        .find(|found| found.id == app && !found.has_icon);
    Ok(found.map(|found| Asked {
        subdomain,
        app,
        site,
        name: found.name,
        addresses: [found.home_address, found.address.clone()],
        address: found.address,
    }))
}

/// Gives the app the icon found for it, unless it was given one or changed
/// meanwhile (a change puts it on the list again).
fn give(db: &Connection, asked: &Asked, word: &str) -> rusqlite::Result<bool> {
    if !crate::sidebar::icon_exists(db, word)? {
        return Ok(false);
    }
    if asked.subdomain {
        let same: bool = db
            .prepare(
                "SELECT EXISTS (SELECT 1 FROM apps
                  WHERE id = ?1 AND name = ?2 AND address = ?3 AND upstream = ?4)",
            )?
            .query_row(
                (asked.app, &asked.name, &asked.address, &asked.addresses[0]),
                |row| row.get(0),
            )?;
        if !same || crate::sidebar::app_has_icon(db, asked.site, asked.app)? {
            return Ok(false);
        }
        crate::sidebar::give_app_icon(db, asked.site, asked.app, word)?;
        return Ok(true);
    }
    let changed = db.execute(
        "UPDATE board_apps SET icon = ?1
          WHERE id = ?2 AND name = ?3 AND address = ?4 AND home_address = ?5 AND icon IS NULL",
        (
            word,
            asked.app,
            &asked.name,
            &asked.address,
            &asked.addresses[0],
        ),
    )?;
    Ok(changed == 1)
}

impl Icons {
    /// Looks for the icons of the next few apps on the list. `false` when
    /// there was nothing on it.
    pub async fn give_wanted(&self) -> Result<bool, DbError> {
        let (any, asks) = self
            .db
            .call(|db| {
                let some = take(db)?;
                // Switched off: what was taken is dropped, nothing asked.
                if some.is_empty() || !crate::auth::icon_downloads_on_in(db)? {
                    return Ok((!some.is_empty(), Vec::new()));
                }
                let mut asks = Vec::new();
                for (subdomain, app) in &some {
                    if let Some(one) = asked(db, *subdomain, *app)? {
                        asks.push(one);
                    }
                }
                Ok((true, asks))
            })
            .await?;
        let searches = asks.into_iter().map(|one| self.give_one(one));
        futures_util::future::join_all(searches).await;
        Ok(any)
    }

    async fn give_one(&self, one: Asked) {
        let names = names_for("", &one.name);
        let finding = self.find_unasked(&names, &one.addresses, true, crate::web::now());
        let Ok(Ok(Some(word))) = tokio::time::timeout(WAIT, finding).await else {
            return;
        };
        if let Err(error) = self.db.call(move |db| give(db, &one, &word)).await {
            eprintln!("An app's icon couldn't be saved: {error}");
        }
    }

    /// Looks for the icons of apps on the list, for as long as Bottleship
    /// does.
    pub async fn keep_giving(self) {
        loop {
            match self.give_wanted().await {
                Ok(true) => {}
                Ok(false) => tokio::time::sleep(IDLE).await,
                Err(DbError::Closed) => return,
                Err(error) => {
                    eprintln!("The apps waiting for an icon couldn't be read: {error}");
                    tokio::time::sleep(IDLE).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A search that began before an address was put right saves nothing:
    /// the change put the app on the list again.
    #[test]
    fn an_icon_found_before_the_address_was_put_right_is_not_saved() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "INSERT INTO apps (id, name, address, upstream, created_at)
                 VALUES (1, 'One', 'one.example.com', 'wrong:1', 1);
             INSERT INTO board_apps (id, name, address, home_address, created_at)
                 VALUES (1, 'Two', 'http://two.lan', 'http://wrong.lan', 1);",
        )
        .unwrap();
        let before = [true, false].map(|subdomain| asked(&db, subdomain, 1).unwrap().unwrap());
        db.execute_batch(
            "UPDATE apps SET upstream = 'right:1';
             UPDATE board_apps SET home_address = 'http://right.lan';",
        )
        .unwrap();
        for one in &before {
            assert!(!give(&db, one, "ui:bell").unwrap());
        }
        for subdomain in [true, false] {
            let after = asked(&db, subdomain, 1).unwrap().unwrap();
            assert!(give(&db, &after, "ui:bell").unwrap());
        }
    }
}
