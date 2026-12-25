//! Full themes downloaded from the signed list (0.0.6): keeping one, taking
//! it away, and what every page reads from it.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension, Row};

use super::AdminSession;
use super::activity::{self, Event, Record};
use super::plugins::settle_looks;
use super::service::{Auth, AuthError};
use crate::theme::downloaded::{Downloaded, FileKind};
use crate::theme::manifest::Manifest;
use crate::theme::scene::ColourSet;
use crate::theme::scene_package::ScenePackage;

/// The subject of its lines in the activity log.
const SUBJECT: &str = "theme download";

/// What keeping a theme did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    New,
    /// It took the place of an earlier version.
    Replaced,
    /// A theme that didn't come from the list already has its key.
    KeyTaken,
}

const COLUMNS: &str = "manifest, about, scene, css, dark_css, sets";

/// A row, or `None` for one this Bottleship no longer reads as a theme.
fn read(row: &Row<'_>) -> rusqlite::Result<Option<Downloaded>> {
    let [manifest, about, scene]: [String; 3] = [row.get(0)?, row.get(1)?, row.get(2)?];
    let (css, dark_css, sets): (String, Option<String>, String) =
        (row.get(3)?, row.get(4)?, row.get(5)?);
    Ok((|| {
        Some(Downloaded {
            manifest: Manifest::parse(manifest.as_bytes()).ok()?,
            about: serde_json::from_str(&about).ok()?,
            scene: serde_json::from_str(&scene).ok()?,
            css,
            dark_css,
            sets: serde_json::from_str(&sets).ok()?,
        })
    })())
}

fn json<T: serde::Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))
}

/// Every look saved with theme `key`, in use or behind Undo, becomes Default.
fn forget_choices(db: &Connection, key: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE site_looks SET theme = 'standard', colour_set = NULL,
             font = CASE WHEN font = 'own' THEN NULL ELSE font END
         WHERE theme = ?1",
        [key],
    )?;
    Ok(())
}

fn store(db: &Connection, package: &ScenePackage, now: i64) -> rusqlite::Result<()> {
    let key = &package.manifest.key;
    db.prepare(
        "INSERT INTO downloaded_themes
             (key, manifest, about, licence, scene, css, dark_css, sets, installed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?
    .execute((
        key,
        json(&package.manifest)?,
        json(&package.about)?,
        &package.licence,
        json(&package.scene)?,
        &package.css,
        &package.dark_css,
        json(&package.sets)?,
        now,
    ))?;
    let mut add = db.prepare(
        "INSERT INTO downloaded_theme_files (theme, kind, name, data) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (kind, files) in [
        (FileKind::Art, &package.art),
        (FileKind::Font, &package.fonts),
        (FileKind::Preview, &package.previews),
    ] {
        for (name, data) in files {
            add.execute((key, kind.word(), name, data))?;
        }
    }
    Ok(())
}

impl Auth {
    /// Keeps a theme from the signed list, in place of an earlier version of
    /// it. No site's look changes, except that one already using the theme
    /// is drawn in the new version. A choice saved before the theme left the
    /// app is forgotten on the first download.
    pub async fn keep_downloaded_theme(
        &self,
        who: &AdminSession,
        package: ScenePackage,
        from: IpAddr,
        now: i64,
    ) -> Result<Kept, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let key = &package.manifest.key;
            // Old themes' names are not refused: those are theirs to take.
            let taken = crate::theme::builtin::get(key).is_some()
                || key == crate::theme::builtin::HIGH_CONTRAST_KEY
                || crate::theme::template::is_key(key)
                || db
                    .prepare("SELECT EXISTS (SELECT 1 FROM theme_packages WHERE key = ?1)")?
                    .query_row([key], |row| row.get::<_, bool>(0))?;
            if taken {
                return Ok(Kept::KeyTaken);
            }
            let replaced = db.execute("DELETE FROM downloaded_themes WHERE key = ?1", [key])? > 0;
            store(db, &package, now)?;
            if !replaced {
                // A choice saved before the theme left the app: getting it
                // switches nothing, so it is picked again (the owner,
                // 2026-12-25).
                forget_choices(db, key)?;
            }
            settle_looks(db)?;
            let what = format!("{} {}", package.manifest.name, package.about.version);
            activity::record(
                db,
                now,
                Record::new(Event::SettingChanged, Some(actor), Some(from))
                    .subject(SUBJECT)
                    .change("", &what),
            )?;
            Ok(if replaced { Kept::Replaced } else { Kept::New })
        })
        .await
    }

    /// Takes a downloaded theme away. Every site on it goes back to Default.
    /// False if there was none.
    pub async fn remove_downloaded_theme(
        &self,
        who: &AdminSession,
        key: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let actor = who.account_id();
        let key = key.to_string();
        self.run(move |db, _| {
            if db.execute("DELETE FROM downloaded_themes WHERE key = ?1", [&key])? == 0 {
                return Ok(false);
            }
            forget_choices(db, &key)?;
            settle_looks(db)?;
            activity::record(
                db,
                now,
                Record::new(Event::SettingChanged, Some(actor), Some(from))
                    .subject(SUBJECT)
                    .change(&key, ""),
            )?;
            Ok(true)
        })
        .await
    }

    /// The downloaded theme `key`. Anyone may read it: every page, signed in
    /// or not, is drawn in the live one.
    pub async fn downloaded_theme(&self, key: &str) -> Result<Option<Downloaded>, AuthError> {
        let key = key.to_string();
        self.read(move |db, _| {
            Ok(db
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM downloaded_themes WHERE key = ?1"
                ))?
                .query_row([key], read)
                .optional()?
                .flatten())
        })
        .await
    }

    /// Whether downloaded theme `key` has a dark side, without loading it:
    /// every page asks. `None`: no such theme.
    pub async fn downloaded_has_dark(&self, key: &str) -> Result<Option<bool>, AuthError> {
        let key = key.to_string();
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT json_extract(manifest, '$.dark') IS NOT NULL
                     FROM downloaded_themes WHERE key = ?1",
                )?
                .query_row([key], |row| row.get(0))
                .optional()?)
        })
        .await
    }

    /// Every downloaded theme, by key.
    pub async fn downloaded_themes(&self) -> Result<Vec<Downloaded>, AuthError> {
        self.read(|db, _| {
            let all = db
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM downloaded_themes ORDER BY key"
                ))?
                .query_map([], read)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(all.into_iter().flatten().collect())
        })
        .await
    }

    /// Only the colour sets of downloaded theme `key`, for every page's head
    /// and menus. `None`: no such theme.
    pub async fn downloaded_sets(&self, key: &str) -> Result<Option<Vec<ColourSet>>, AuthError> {
        let key = key.to_string();
        self.read(move |db, _| {
            let sets: Option<String> = db
                .prepare("SELECT sets FROM downloaded_themes WHERE key = ?1")?
                .query_row([key], |row| row.get(0))
                .optional()?;
            Ok(sets.and_then(|sets| serde_json::from_str(&sets).ok()))
        })
        .await
    }

    /// One file of downloaded theme `key`.
    pub async fn downloaded_file(
        &self,
        key: &str,
        kind: FileKind,
        name: &str,
    ) -> Result<Option<Vec<u8>>, AuthError> {
        let (key, name) = (key.to_string(), name.to_string());
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT data FROM downloaded_theme_files
                     WHERE theme = ?1 AND kind = ?2 AND name = ?3",
                )?
                .query_row((key, kind.word(), name), |row| row.get(0))
                .optional()?)
        })
        .await
    }

    /// A picture of this site's live theme, when that is a downloaded one.
    pub async fn live_art(&self, name: &str) -> Result<Option<Vec<u8>>, AuthError> {
        let site = self.site();
        let name = name.to_string();
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT f.data FROM site_looks l JOIN downloaded_theme_files f ON f.theme = l.theme
                     WHERE l.hub_site_id = ?1 AND l.id = 1 AND f.kind = 'art' AND f.name = ?2",
                )?
                .query_row((site, name), |row| row.get(0))
                .optional()?)
        })
        .await
    }
}
