//! Installed plugins (roadmap step 27, `s34`): storing a checked plugin,
//! switching it on and off, removing it, and what the rest of Bottleship
//! reads from the ones switched on (themes, page templates, CSS).
//!
//! A plugin's themes live in `theme_packages` with the plugin's key; its
//! templates, pictures and stylesheet in `plugin_files`. Both go when the
//! plugin is removed (`ON DELETE CASCADE`). Whenever plugins change, a
//! look that used a theme no longer on offer goes back to Default
//! ([`settle_looks`]), and the stylesheet's address changes so browsers
//! fetch the new one.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use super::activity::{self, Event, Record};
use super::service::{Auth, AuthError};
use super::{AccountId, AdminSession};
use crate::plugins::Plugin;
use crate::theme::template::Side;
use crate::theme::template::picture::Shades;

/// How long an upload waits on the "This plugin wants to…" page.
pub const STAGED_SECONDS: i64 = 60 * 60;

/// An installed plugin, for the Plugins page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    pub key: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub enabled: bool,
    pub first_party: bool,
    pub installed_at: i64,
    /// Its themes: key and name.
    pub themes: Vec<(String, String)>,
    /// Its page templates: key and name.
    pub templates: Vec<(String, String)>,
    /// Its collection shapes: key and name.
    pub shapes: Vec<(String, String)>,
    pub css_bytes: Option<usize>,
    /// Its program's size, for a code plugin (step 36).
    pub code_bytes: Option<usize>,
    /// From the signed official library.
    pub signed: bool,
    /// A code plugin's newest log lines (when, what).
    pub log: Vec<(i64, String)>,
}

/// A page template from a switched-on plugin, for the "New page" form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginTemplate {
    pub plugin: String,
    pub key: String,
    pub name: String,
    pub description: String,
}

/// A template's text and the pictures it shows, to copy into a new page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateContent {
    pub name: String,
    pub body: String,
    /// Name, content type, bytes.
    pub pictures: Vec<(String, String, Vec<u8>)>,
}

/// Why a plugin was not installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallRefused {
    /// Another plugin already brings a theme with this key.
    ThemeKeyTaken(String),
    /// Code that didn't come from the signed library, while "Allow unsigned
    /// code plugins" is off (step 36).
    UnsignedCode,
}

/// What installing did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    New,
    /// It replaced the plugin with the same key (switched on or off as that
    /// one was).
    Replaced,
}

fn fingerprint(code: &str) -> Vec<u8> {
    Sha256::digest(code.as_bytes()).to_vec()
}

fn log(
    db: &Connection,
    now: i64,
    event: Event,
    who: Option<AccountId>,
    from: Option<IpAddr>,
    key: &str,
    version: &str,
) -> Result<(), AuthError> {
    activity::record(
        db,
        now,
        Record::new(event, who, from)
            .subject(key)
            .change("", version),
    )?;
    Ok(())
}

/// After any change to plugins: a look whose theme is neither built in nor
/// brought by a switched-on plugin goes back to Default (and its own font
/// with it), and every look's version goes up so pages fetch the new
/// stylesheet.
pub(super) fn settle_looks(db: &Connection) -> Result<(), AuthError> {
    let themes: Vec<(i64, i64, String)> = db
        .prepare("SELECT hub_site_id, id, theme FROM site_looks")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (site, id, theme) in themes {
        // A theme taken out of Bottleship already shows as Default
        // (`settings::read_look`); the choice itself is kept.
        let offered = crate::theme::builtin::get(&theme).is_some()
            || crate::theme::builtin::retired(&theme).is_some()
            || db
                .prepare("SELECT EXISTS (SELECT 1 FROM downloaded_themes WHERE key = ?1)")?
                .query_row([&theme], |row| row.get::<_, bool>(0))?
            || super::templates::find(db, crate::hub_site::HubSiteId(site), &theme)?.is_some()
            || db
                .prepare(
                    "SELECT EXISTS (SELECT 1 FROM theme_packages t
                         WHERE t.key = ?1 AND (t.plugin IS NULL OR t.plugin IN
                             (SELECT key FROM plugins WHERE enabled = 1)))",
                )?
                .query_row([&theme], |row| row.get::<_, bool>(0))?;
        if !offered {
            db.execute(
                "UPDATE site_looks SET theme = 'standard',
                     font = CASE WHEN font = 'own' THEN NULL ELSE font END
                 WHERE hub_site_id = ?1 AND id = ?2",
                (site, id),
            )?;
        }
    }
    db.execute("UPDATE site_looks SET version = version + 1", [])?;
    Ok(())
}

fn delete_old_uploads(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM plugin_uploads WHERE created_at <= ?1",
        [now - STAGED_SECONDS],
    )?;
    Ok(())
}

fn store(
    db: &Connection,
    plugin: &Plugin,
    enabled: bool,
    first_party: bool,
    now: i64,
) -> rusqlite::Result<()> {
    let manifest = &plugin.manifest;
    db.prepare(
        "INSERT INTO plugins
             (key, name, version, interface, manifest, enabled, installed_at, first_party)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute((
        &manifest.key,
        &manifest.name,
        &manifest.version,
        manifest.interface,
        &plugin.manifest_json,
        enabled,
        now,
        first_party,
    ))?;
    // What it may do (step 29): approved with the install.
    crate::capabilities::set_grants(
        db,
        &crate::capabilities::Holder::Plugin(manifest.key.clone()),
        &plugin.capabilities(),
        now,
    )?;
    for theme in &plugin.themes {
        let (preview_type, preview) = split(theme.preview.as_ref());
        let (background_type, background) = split(theme.background.as_ref());
        let [light_shades, dark_shades] = theme.shades.map(|found| found.map(Shades::stored));
        // Kept once it was drawn again, which every upload's is.
        let dark = dark_shades.as_ref().and(theme.picture(Side::Dark));
        db.prepare(
            "INSERT INTO theme_packages
                 (key, manifest, preview_type, preview, font, background_type, background,
                  installed_at, plugin, background_shades, background_dark,
                  background_dark_shades)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?
        .execute((
            &theme.manifest.key,
            &theme.manifest_json,
            preview_type,
            preview,
            &theme.font,
            background_type,
            background,
            now,
            &manifest.key,
            light_shades,
            dark,
            dark_shades,
        ))?;
    }
    let mut add_file = db.prepare(
        "INSERT INTO plugin_files (plugin, path, kind, content_type, data)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for template in &plugin.templates {
        add_file.execute((
            &manifest.key,
            format!("templates/{}.json", template.key),
            "template",
            "application/json",
            template.json.as_bytes(),
        ))?;
    }
    for (key, _, json) in &plugin.log_help {
        add_file.execute((
            &manifest.key,
            format!("log-help/{key}.json"),
            "log_help",
            "application/json",
            json.as_bytes(),
        ))?;
    }
    for picture in &plugin.pictures {
        add_file.execute((
            &manifest.key,
            format!("pictures/{}", picture.name),
            "picture",
            picture.content_type,
            &picture.data,
        ))?;
    }
    for (key, _, json) in &plugin.shapes {
        add_file.execute((
            &manifest.key,
            format!("collections/{key}.json"),
            "shape",
            "application/json",
            json.as_bytes(),
        ))?;
    }
    for (key, _, json) in &plugin.integrations {
        add_file.execute((
            &manifest.key,
            format!("integrations/{key}.json"),
            "integration",
            "application/json",
            json.as_bytes(),
        ))?;
    }
    if let Some(css) = &plugin.css {
        add_file.execute((
            &manifest.key,
            "style.css",
            "css",
            "text/css",
            css.as_bytes(),
        ))?;
    }
    if let Some(code) = &plugin.code {
        add_file.execute((
            &manifest.key,
            "plugin.wasm",
            "code",
            "application/wasm",
            code,
        ))?;
    }
    Ok(())
}

fn split<'a>(
    file: Option<&'a (&'static str, Vec<u8>)>,
) -> (Option<&'static str>, Option<&'a [u8]>) {
    match file {
        Some((kind, data)) => (Some(*kind), Some(data.as_slice())),
        None => (None, None),
    }
}

fn switch(db: &Connection, key: &str, on: bool) -> Result<Option<String>, AuthError> {
    let version: Option<String> = db
        .prepare("SELECT version FROM plugins WHERE key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()?;
    if version.is_some() {
        db.execute("UPDATE plugins SET enabled = ?2 WHERE key = ?1", (key, on))?;
        settle_looks(db)?;
    }
    Ok(version)
}

impl Auth {
    /// The installed plugins, by name.
    pub async fn plugins(&self) -> Result<Vec<PluginInfo>, AuthError> {
        self.read(|db, _| {
            let mut plugins: Vec<PluginInfo> = db
                .prepare(
                    "SELECT key, name, version, manifest, enabled, first_party, installed_at, signed
                     FROM plugins ORDER BY name COLLATE NOCASE, key",
                )?
                .query_map([], |row| {
                    let manifest: String = row.get(3)?;
                    let read = crate::plugins::read_manifest(&manifest).ok();
                    Ok(PluginInfo {
                        key: row.get(0)?,
                        name: row.get(1)?,
                        version: row.get(2)?,
                        author: read.as_ref().map(|m| m.author.clone()).unwrap_or_default(),
                        description: read.map(|m| m.description).unwrap_or_default(),
                        enabled: row.get(4)?,
                        first_party: row.get(5)?,
                        installed_at: row.get(6)?,
                        themes: Vec::new(),
                        templates: Vec::new(),
                        shapes: Vec::new(),
                        css_bytes: None,
                        code_bytes: None,
                        signed: row.get(7)?,
                        log: Vec::new(),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            for plugin in &mut plugins {
                plugin.code_bytes = db
                    .prepare(
                        "SELECT length(data) FROM plugin_files WHERE plugin = ?1 AND kind = 'code'",
                    )?
                    .query_row([&plugin.key], |row| row.get::<_, i64>(0))
                    .optional()?
                    .map(|bytes| usize::try_from(bytes).unwrap_or(usize::MAX));
                if plugin.code_bytes.is_some() {
                    plugin.log = crate::codeplugins::log_of(db, &plugin.key)?
                        .into_iter()
                        .take(5)
                        .collect();
                }
                plugin.themes = db
                    .prepare(
                        "SELECT key, COALESCE(json_extract(manifest, '$.name'), key)
                         FROM theme_packages WHERE plugin = ?1 ORDER BY key",
                    )?
                    .query_map([&plugin.key], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                plugin.templates = db
                    .prepare(
                        "SELECT path, COALESCE(json_extract(CAST(data AS TEXT), '$.name'), path)
                         FROM plugin_files WHERE plugin = ?1 AND kind = 'template' ORDER BY path",
                    )?
                    .query_map([&plugin.key], |row| {
                        let path: String = row.get(0)?;
                        let key = path
                            .strip_prefix("templates/")
                            .and_then(|rest| rest.strip_suffix(".json"))
                            .unwrap_or(&path)
                            .to_string();
                        Ok((key, row.get(1)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                plugin.shapes = db
                    .prepare(
                        "SELECT path, COALESCE(json_extract(CAST(data AS TEXT), '$.name'), path)
                         FROM plugin_files WHERE plugin = ?1 AND kind = 'shape' ORDER BY path",
                    )?
                    .query_map([&plugin.key], |row| {
                        let path: String = row.get(0)?;
                        let key = path
                            .strip_prefix("collections/")
                            .and_then(|rest| rest.strip_suffix(".json"))
                            .unwrap_or(&path)
                            .to_string();
                        Ok((key, row.get(1)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                plugin.css_bytes = db
                    .prepare(
                        "SELECT length(data) FROM plugin_files
                         WHERE plugin = ?1 AND kind = 'css'",
                    )?
                    .query_row([&plugin.key], |row| row.get::<_, i64>(0))
                    .optional()?
                    .and_then(|bytes| usize::try_from(bytes).ok());
            }
            Ok(plugins)
        })
        .await
    }

    /// Keeps a checked upload for the "This plugin wants to…" page. Gives
    /// the code its Install form carries; only this admin can use it, for
    /// an hour.
    pub async fn stage_plugin(
        &self,
        who: &AdminSession,
        bytes: Vec<u8>,
        signed: bool,
        now: i64,
    ) -> Result<String, AuthError> {
        let account = who.account_id();
        let code = super::secrets::new_token()?;
        let id = fingerprint(&code);
        self.run(move |db, _| {
            delete_old_uploads(db, now)?;
            // One waiting upload per admin: a new check replaces the last,
            // so repeated checks can't fill the database (2026-11-17 review).
            db.execute(
                "DELETE FROM plugin_uploads WHERE account_id = ?1",
                [account.get()],
            )?;
            db.execute(
                "INSERT INTO plugin_uploads (id, account_id, data, created_at, signed)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                (id, account.get(), bytes, now, signed),
            )?;
            Ok(code)
        })
        .await
    }

    /// The upload a code names, if it is this admin's and still waiting.
    pub async fn staged_plugin(
        &self,
        who: &AdminSession,
        code: &str,
        now: i64,
    ) -> Result<Option<(Vec<u8>, bool)>, AuthError> {
        let account = who.account_id();
        let id = fingerprint(code);
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT data, signed FROM plugin_uploads
                     WHERE id = ?1 AND account_id = ?2 AND created_at > ?3",
                )?
                .query_row((id, account.get(), now - STAGED_SECONDS), |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .optional()?)
        })
        .await
    }

    /// Forgets a waiting upload (Cancel, or after Install).
    pub async fn drop_staged_plugin(
        &self,
        who: &AdminSession,
        code: &str,
    ) -> Result<(), AuthError> {
        let account = who.account_id();
        let id = fingerprint(code);
        self.run(move |db, _| {
            delete_old_uploads(db, crate::web::now())?;
            db.execute(
                "DELETE FROM plugin_uploads WHERE id = ?1 AND account_id = ?2",
                (id, account.get()),
            )?;
            Ok(())
        })
        .await
    }

    /// Stores a checked plugin. One with the same key is replaced, and the
    /// new one is switched on or off as that one was. Refused if another
    /// plugin already brings one of its themes.
    pub async fn install_plugin(
        &self,
        who: &AdminSession,
        plugin: Plugin,
        signed: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Installed, InstallRefused>, AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let key = plugin.manifest.key.clone();
            if plugin.code.is_some() && !signed && !crate::codeplugins::unsigned_allowed(db)? {
                return Ok(Err(InstallRefused::UnsignedCode));
            }
            for theme in &plugin.themes {
                let owner: Option<Option<String>> = db
                    .prepare("SELECT plugin FROM theme_packages WHERE key = ?1")?
                    .query_row([&theme.manifest.key], |row| row.get(0))
                    .optional()?;
                if let Some(owner) = owner
                    && owner.as_deref() != Some(key.as_str())
                {
                    return Ok(Err(InstallRefused::ThemeKeyTaken(
                        theme.manifest.key.clone(),
                    )));
                }
                // Nor one that was downloaded: two themes would share a card.
                if db
                    .prepare("SELECT EXISTS (SELECT 1 FROM downloaded_themes WHERE key = ?1)")?
                    .query_row([&theme.manifest.key], |row| row.get::<_, bool>(0))?
                {
                    return Ok(Err(InstallRefused::ThemeKeyTaken(
                        theme.manifest.key.clone(),
                    )));
                }
            }
            let was_enabled: Option<bool> = db
                .prepare("SELECT enabled FROM plugins WHERE key = ?1")?
                .query_row([&key], |row| row.get(0))
                .optional()?;
            // `run` makes all of this one transaction.
            db.execute("DELETE FROM plugins WHERE key = ?1", [&key])?;
            store(db, &plugin, was_enabled.unwrap_or(true), false, now)?;
            db.execute(
                "UPDATE plugins SET signed = ?1 WHERE key = ?2",
                (signed, &key),
            )?;
            settle_looks(db)?;
            log(
                db,
                now,
                Event::PluginInstalled,
                Some(actor),
                Some(from),
                &key,
                &plugin.manifest.version,
            )?;
            Ok(Ok(match was_enabled {
                Some(_) => Installed::Replaced,
                None => Installed::New,
            }))
        })
        .await
    }

    /// At start-up: an integration that moved from the image into the
    /// library (Bazarr, AdGuard Home; step 45g) and that this install still
    /// uses (a connection or a tile of that kind) is installed as the
    /// library's plugin, so nothing stops working through the upgrade. On
    /// unless the admin had switched the built-in one off. Logged once (it
    /// isn't done again once installed); gives the keys installed.
    pub async fn keep_moved_integrations(&self, now: i64) -> Result<Vec<String>, AuthError> {
        self.run(move |db, _| {
            let mut kept = Vec::new();
            for (key, files) in crate::library::MOVED {
                // Checked once per install: an admin who later removes the
                // plugin doesn't get it back on every start (review,
                // 2026-11-20).
                let marker = ["moved_integration_checked:", key].concat();
                let checked: Option<String> = db
                    .prepare("SELECT value FROM settings WHERE key = ?1")?
                    .query_row([&marker], |row| row.get(0))
                    .optional()?;
                if checked.is_some() {
                    continue;
                }
                db.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)",
                    (&marker, now.to_string()),
                )?;
                // Kept if a plugin already brings it, by key or by file
                // (an admin's own `integrations/bazarr.json`).
                let file = ["integrations/", key, ".json"].concat();
                let installed: Option<i64> = db
                    .prepare(
                        "SELECT 1 FROM plugins p WHERE p.key = ?1
                         OR EXISTS (SELECT 1 FROM plugin_files f
                                    WHERE f.plugin = p.key AND f.kind = 'integration' AND f.path = ?2)",
                    )?
                    .query_row((key, &file), |row| row.get(0))
                    .optional()?;
                let used: bool = db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM app_connections WHERE kind = ?1)
                         OR EXISTS (SELECT 1 FROM widgets WHERE service = ?1)",
                    [key],
                    |row| row.get(0),
                )?;
                if installed.is_some() || !used {
                    continue;
                }
                let Ok(plugin) = crate::plugins::read_files(&files) else {
                    eprintln!("Bottleship's own copy of the {key} plugin didn't read; it wasn't kept.");
                    continue;
                };
                let switched_off: Option<i64> = db
                    .prepare("SELECT on_ FROM integration_switches WHERE key = ?1")?
                    .query_row([key], |row| row.get(0))
                    .optional()?;
                store(db, &plugin, switched_off != Some(0), false, now)?;
                // Bottleship's own files, as the library signs them.
                db.execute("UPDATE plugins SET signed = 1 WHERE key = ?1", [key])?;
                settle_looks(db)?;
                log(
                    db,
                    now,
                    Event::PluginInstalled,
                    None,
                    None,
                    key,
                    &plugin.manifest.version,
                )?;
                kept.push(key.to_string());
            }
            Ok(kept)
        })
        .await
    }

    /// Installs a plugin from its files, switched off, as if an admin had
    /// approved it. Not used by Bottleship itself (step 32: plugins come
    /// from an upload or the library, through the "wants to" page); for
    /// tests that need a plugin installed.
    #[doc(hidden)]
    pub async fn install_plugin_files(
        &self,
        files: Vec<(String, Vec<u8>)>,
        now: i64,
    ) -> Result<Option<String>, AuthError> {
        let borrowed: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
            .collect();
        let Ok(plugin) = crate::plugins::read_files(&borrowed) else {
            return Ok(None);
        };
        self.run(move |db, _| {
            let key = plugin.manifest.key.clone();
            db.execute("DELETE FROM plugins WHERE key = ?1", [&key])?;
            store(db, &plugin, false, false, now)?;
            settle_looks(db)?;
            Ok(Some(key))
        })
        .await
    }

    /// Switches a plugin on or off. Off keeps it and its data; its themes
    /// stop being offered (a look using one goes back to Default), its
    /// templates leave the list and its CSS stops. False if there was none.
    pub async fn set_plugin_enabled(
        &self,
        who: &AdminSession,
        key: &str,
        on: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let actor = who.account_id();
        let key = key.to_string();
        self.run(move |db, _| {
            let Some(version) = switch(db, &key, on)? else {
                return Ok(false);
            };
            let event = if on {
                Event::PluginSwitchedOn
            } else {
                Event::PluginSwitchedOff
            };
            log(db, now, event, Some(actor), Some(from), &key, &version)?;
            // Only the Admin switches plugins on (#207); a Co-Admin may
            // switch one off, and the Admin hears of it.
            crate::auth::tell_admin(db, actor, now, |co_admin| {
                format!("{co_admin} switched off the plugin {key}")
            })?;
            Ok(true)
        })
        .await
    }

    /// Removes a plugin and everything it brought. False if there was none.
    pub async fn remove_plugin(
        &self,
        who: &AdminSession,
        key: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let actor = who.account_id();
        let key = key.to_string();
        self.run(move |db, _| {
            let version: Option<String> = db
                .prepare("SELECT version FROM plugins WHERE key = ?1")?
                .query_row([&key], |row| row.get(0))
                .optional()?;
            let Some(version) = version else {
                return Ok(false);
            };
            db.execute("DELETE FROM plugins WHERE key = ?1", [&key])?;
            settle_looks(db)?;
            log(
                db,
                now,
                Event::PluginRemoved,
                Some(actor),
                Some(from),
                &key,
                &version,
            )?;
            Ok(true)
        })
        .await
    }

    /// `bottleship plugin off <key>` (or every plugin, with `None`), run on
    /// the server by someone who can already reach its files: the way out
    /// when a plugin's CSS hides the buttons. Gives how many were switched
    /// off. Never called from a web route (`clippy.toml`).
    pub async fn plugins_off_from_server(
        &self,
        key: Option<String>,
        now: i64,
    ) -> Result<usize, AuthError> {
        self.run(move |db, _| {
            let keys: Vec<(String, String)> = db
                .prepare(
                    "SELECT key, version FROM plugins
                     WHERE enabled = 1 AND (?1 IS NULL OR key = ?1) ORDER BY key",
                )?
                .query_map([&key], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (key, version) in &keys {
                switch(db, key, false)?;
                log(db, now, Event::PluginSwitchedOff, None, None, key, version)?;
            }
            Ok(keys.len())
        })
        .await
    }

    /// The page templates of switched-on plugins, by plugin then name.
    pub async fn plugin_templates(&self) -> Result<Vec<PluginTemplate>, AuthError> {
        self.read(|db, _| {
            let rows: Vec<(String, String, Vec<u8>)> = db
                .prepare(
                    "SELECT f.plugin, f.path, f.data FROM plugin_files f
                     JOIN plugins p ON p.key = f.plugin
                     WHERE f.kind = 'template' AND p.enabled = 1
                     ORDER BY p.name COLLATE NOCASE, f.path",
                )?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows
                .into_iter()
                .filter_map(|(plugin, path, data)| {
                    let key = path.strip_prefix("templates/")?.strip_suffix(".json")?;
                    let file: crate::plugins::TemplateFile = serde_json::from_slice(&data).ok()?;
                    Some(PluginTemplate {
                        plugin,
                        key: key.to_string(),
                        name: file.name,
                        description: file.description,
                    })
                })
                .collect())
        })
        .await
    }

    /// A switched-on plugin's template, with the pictures its text shows.
    pub async fn plugin_template(
        &self,
        plugin: &str,
        key: &str,
    ) -> Result<Option<TemplateContent>, AuthError> {
        let plugin = plugin.to_string();
        let path = format!("templates/{key}.json");
        self.read(move |db, _| {
            let data: Option<Vec<u8>> = db
                .prepare(
                    "SELECT f.data FROM plugin_files f JOIN plugins p ON p.key = f.plugin
                     WHERE f.plugin = ?1 AND f.path = ?2 AND f.kind = 'template'
                       AND p.enabled = 1",
                )?
                .query_row((&plugin, &path), |row| row.get(0))
                .optional()?;
            let Some(file) = data.and_then(|data| {
                serde_json::from_slice::<crate::plugins::TemplateFile>(&data).ok()
            }) else {
                return Ok(None);
            };
            let mut pictures = Vec::new();
            for (name, _) in crate::content::body::pictures(&file.body) {
                let picture: Option<(String, Vec<u8>)> = db
                    .prepare(
                        "SELECT content_type, data FROM plugin_files
                         WHERE plugin = ?1 AND path = ?2 AND kind = 'picture'",
                    )?
                    .query_row((&plugin, format!("pictures/{name}")), |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })
                    .optional()?;
                if let Some((content_type, data)) = picture
                    && !pictures
                        .iter()
                        .any(|(had, _, _): &(String, String, Vec<u8>)| *had == name)
                {
                    pictures.push((name, content_type, data));
                }
            }
            Ok(Some(TemplateContent {
                name: file.name,
                body: file.body,
                pictures,
            }))
        })
        .await
    }

    /// The collection shapes of switched-on plugins: plugin, key, shape.
    pub async fn plugin_shapes(
        &self,
    ) -> Result<Vec<(String, String, crate::collections::Shape)>, AuthError> {
        self.read(|db, _| {
            let rows: Vec<(String, String, Vec<u8>)> = db
                .prepare(
                    "SELECT f.plugin, f.path, f.data FROM plugin_files f
                     JOIN plugins p ON p.key = f.plugin
                     WHERE f.kind = 'shape' AND p.enabled = 1
                     ORDER BY p.name COLLATE NOCASE, f.path",
                )?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            // Step 29: only a plugin holding the capabilities to draw blocks
            // and read its own collections is drawn (the one check).
            let mut kept = Vec::new();
            for (plugin, path, data) in rows {
                let holder = crate::capabilities::Holder::Plugin(plugin.clone());
                let may = crate::capabilities::allowed(
                    db,
                    &holder,
                    crate::capabilities::Capability::DrawBlocks,
                    "",
                )? && crate::capabilities::allowed(
                    db,
                    &holder,
                    crate::capabilities::Capability::ReadCollection,
                    crate::capabilities::OWN,
                )?;
                if !may {
                    eprintln!("Plugin {plugin} may not draw its blocks: not granted (refused).");
                    continue;
                }
                let Some(key) = path
                    .strip_prefix("collections/")
                    .and_then(|rest| rest.strip_suffix(".json"))
                else {
                    continue;
                };
                if let Ok(shape) = crate::collections::Shape::parse(&data) {
                    kept.push((plugin, key.to_string(), shape));
                }
            }
            Ok(kept)
        })
        .await
    }

    /// A switched-on plugin's `style.css`, served as a stylesheet of its own.
    pub async fn plugin_css(&self, key: &str) -> Result<Option<String>, AuthError> {
        let key = key.to_string();
        self.read(move |db, _| {
            let data: Option<Vec<u8>> = db
                .prepare(
                    "SELECT f.data FROM plugin_files f JOIN plugins p ON p.key = f.plugin
                     WHERE f.plugin = ?1 AND f.kind = 'css' AND p.enabled = 1",
                )?
                .query_row([key], |row| row.get(0))
                .optional()?;
            Ok(data.map(|data| String::from_utf8_lossy(&data).into_owned()))
        })
        .await
    }
}
