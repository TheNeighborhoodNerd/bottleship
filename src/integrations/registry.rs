//! Which integrations are available (step 31, `s52`).
//!
//! Built-in ones ship in the image (`integrations/*.json`) as built-in
//! features: each can be switched off (Settings → Integrations). A plugin may
//! bring `integrations/<key>.json`; while the plugin is on and holds the
//! capability to ask apps of that kind (`ask_app`, target `kind:<key>`), its
//! file **replaces** the built-in one with the same key. Removing or
//! switching off the plugin brings the built-in one back.

use rusqlite::{Connection, OptionalExtension};

use super::{BUILT_IN, Integration, read, read_any};
use crate::capabilities::{Capability, Holder, allowed};

/// Where the integration in use for a key comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    BuiltIn,
    /// A plugin, by its key.
    Plugin(String),
    /// Made on the "Make your own" form (the custom API).
    Custom,
}

/// One integration as Settings → Integrations shows it.
#[derive(Debug, Clone)]
pub struct Available {
    pub integration: Integration,
    pub source: Source,
    /// Switched on (only built-in ones can be switched off here; a plugin's
    /// is switched with its plugin).
    pub on: bool,
}

/// The capability target for "ask apps of this kind".
pub fn kind_target(key: &str) -> String {
    format!("kind:{key}")
}

fn switched_off(db: &Connection, key: &str) -> rusqlite::Result<bool> {
    Ok(db
        .prepare("SELECT on_ FROM integration_switches WHERE key = ?1")?
        .query_row([key], |row| row.get::<_, i64>(0))
        .optional()?
        == Some(0))
}

/// The built-in files, read once (review, 2026-11-18: not on every call).
fn built_ins() -> &'static [Integration] {
    static READ: std::sync::OnceLock<Vec<Integration>> = std::sync::OnceLock::new();
    READ.get_or_init(|| {
        BUILT_IN
            .iter()
            .filter_map(|(_, text)| read_any(text.as_bytes()).ok())
            .collect()
    })
}

/// Every integration, built-in and from plugins, sorted by name. A plugin's
/// replaces the built-in one with the same key.
pub fn available(db: &Connection) -> rusqlite::Result<Vec<Available>> {
    let mut found: Vec<Available> = Vec::new();
    for integration in built_ins() {
        // A recognise-only file is for the privacy notice, never an app to
        // connect to (see `privacy_sheets`).
        if integration.recognise_only() {
            continue;
        }
        let integration = integration.clone();
        let on = !switched_off(db, &integration.key)?;
        found.push(Available {
            integration,
            source: Source::BuiltIn,
            on,
        });
    }
    let rows: Vec<(String, Vec<u8>)> = db
        .prepare(
            "SELECT f.plugin, f.data FROM plugin_files f JOIN plugins p ON p.key = f.plugin
             WHERE f.kind = 'integration' AND p.enabled = 1 ORDER BY p.key, f.path",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (plugin, data) in rows {
        let Ok(mut integration) = read(&data) else {
            continue;
        };
        integration.borrow_ask();
        let holder = Holder::Plugin(plugin.clone());
        let target = kind_target(&integration.key);
        // Reads that post need their own grant too (#59).
        if !allowed(db, &holder, Capability::AskApp, &target)?
            || (integration.posts() && !allowed(db, &holder, Capability::PostToApp, &target)?)
        {
            eprintln!(
                "Plugin {plugin}'s integration {} isn't used: not granted (refused).",
                integration.key
            );
            continue;
        }
        let replacing = Available {
            integration,
            source: Source::Plugin(plugin),
            on: true,
        };
        match found
            .iter_mut()
            .find(|existing| existing.integration.key == replacing.integration.key)
        {
            Some(existing) => *existing = replacing,
            None => found.push(replacing),
        }
    }
    for kept in super::custom::all(db)? {
        // Read again through the plugin review every time, so a file that
        // somehow isn't sound is left out rather than used.
        let Ok(integration) = read(&kept.data) else {
            continue;
        };
        if found
            .iter()
            .any(|existing| existing.integration.key == integration.key)
        {
            continue;
        }
        found.push(Available {
            integration,
            source: Source::Custom,
            on: true,
        });
    }
    found.sort_by(|a, b| {
        a.integration
            .name
            .to_lowercase()
            .cmp(&b.integration.name.to_lowercase())
    });
    Ok(found)
}

/// The integration in use for `key`, if it is available and on.
pub fn find(db: &Connection, key: &str) -> rusqlite::Result<Option<Integration>> {
    Ok(available(db)?
        .into_iter()
        .find(|item| item.on && item.integration.key == key)
        .map(|item| item.integration))
}

/// Switches a built-in integration on or off.
pub fn set_switch(db: &Connection, key: &str, on: bool, now: i64) -> rusqlite::Result<bool> {
    if !BUILT_IN.iter().any(|(built, _)| *built == key) {
        return Ok(false);
    }
    db.execute(
        "INSERT INTO integration_switches (key, on_, changed_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (key) DO UPDATE SET on_ = excluded.on_, changed_at = excluded.changed_at",
        (key, i64::from(on), now),
    )?;
    Ok(true)
}

/// [`available`], from outside a transaction.
pub async fn list(db: &crate::db::Db) -> Result<Vec<Available>, crate::auth::AuthError> {
    db.read(available).await.map_err(crate::auth::AuthError::Db)
}

/// One app's privacy sheet and how to find it running.
#[derive(Debug, Clone)]
pub struct AppSheet {
    pub key: String,
    pub name: String,
    pub sheet: Option<super::PrivacySheet>,
    pub find: Option<super::Find>,
}

/// Every built-in app that has a way to be found or a privacy sheet,
/// including recognise-only files. Plugin and custom files carry neither.
pub fn privacy_sheets() -> Vec<AppSheet> {
    built_ins()
        .iter()
        .filter(|item| item.privacy.is_some() || item.find.is_some())
        .map(|item| AppSheet {
            key: item.key.clone(),
            name: item.name.clone(),
            sheet: item.privacy.clone(),
            find: item.find.clone(),
        })
        .collect()
}
