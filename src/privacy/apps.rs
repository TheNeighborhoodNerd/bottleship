//! What other apps on this server keep about people (privacy round 2).
//!
//! Each built-in app's integration file may carry a `privacy` sheet (what it
//! records, why, for how long, whether members have accounts in it, and the
//! evidence for each sentence). The notice lists the sheet of every app that
//! is connected or found running on a paired machine, added automatically.
//! The admin cannot remove an app's sentences; they can only add a line that
//! members don't use it (with a reason, in the activity log). A container
//! that matches no known app, or a connected app with no sheet, adds the
//! "ask the admin" line, so the notice never claims more than it knows.
//! This cannot see an app on a machine Bottleship never hears from, or an
//! admin who lies on purpose; it makes honesty the default.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};

use crate::connections::find::{self, MachineView, Recognizer};
use crate::integrations::PrivacySheet;
use crate::integrations::registry::AppSheet;

/// The longest reason an admin may give.
pub const MAX_REASON: usize = 200;

/// One app on this server, with what it keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppOnServer {
    /// The integration key (`jellyfin`).
    pub key: String,
    pub name: String,
    pub sheet: Option<PrivacySheet>,
    /// The app's own limit in days, when it could be read.
    pub limit_days: Option<i64>,
    /// The admin's reason, if they said members don't use it.
    pub marked: Option<String>,
    /// Connected (an app connection of this kind exists).
    pub connected: bool,
}

/// Why a mark was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkRefused {
    NoReason,
    ReasonTooLong,
    UnknownApp,
}

/// Images of Bottleship, Ghostship and Caddy are not "other apps".
fn own_image(image: &str) -> bool {
    let name = crate::integrations::image_name(image);
    ["bottleship", "ghostship", "caddy"]
        .iter()
        .any(|own| name.contains(own))
}

fn views(db: &Connection) -> rusqlite::Result<Vec<MachineView>> {
    Ok(crate::machines::list(db)?
        .into_iter()
        .filter(|machine| machine.paired)
        .map(|machine| MachineView {
            id: machine.id,
            name: machine.name,
            hostname: machine.hostname,
            reach: machine.reach,
            containers: machine.containers,
        })
        .collect())
}

fn recognizers(sheets: &[AppSheet]) -> Vec<Recognizer> {
    sheets
        .iter()
        .filter_map(|app| {
            Some(Recognizer {
                kind: app.key.clone(),
                name: app.name.clone(),
                find: app.find.clone()?,
                needs_key: false,
                recognise_only: false,
            })
        })
        .collect()
}

fn connected_kinds(db: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    db.prepare("SELECT DISTINCT kind FROM app_connections")?
        .query_map([], |row| row.get(0))?
        .collect()
}

fn marks(db: &Connection) -> rusqlite::Result<BTreeMap<String, String>> {
    db.prepare("SELECT app_key, reason FROM privacy_app_marks")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// Every app that is connected or found running (by an exact image name),
/// once each, by integration key, from the given sheets.
pub fn on_server_with(db: &Connection, sheets: &[AppSheet]) -> rusqlite::Result<Vec<AppOnServer>> {
    let connected = connected_kinds(db)?;
    let marked = marks(db)?;
    let found = find::apps(&views(db)?, &recognizers(sheets), &[], &[]);
    let running: BTreeSet<String> = found
        .apps
        .iter()
        .chain(found.hidden.iter())
        .filter(|app| app.sure)
        .map(|app| app.kind.clone())
        .collect();
    let mut out: Vec<AppOnServer> = sheets
        .iter()
        .filter(|app| connected.contains(&app.key) || running.contains(&app.key))
        .map(|app| AppOnServer {
            key: app.key.clone(),
            name: app.name.clone(),
            sheet: app.sheet.clone(),
            limit_days: LimitCache::days(&app.key),
            marked: marked.get(&app.key).cloned(),
            connected: connected.contains(&app.key),
        })
        .collect();
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.key.cmp(&b.key))
    });
    Ok(out)
}

/// [`on_server_with`], for the built-in apps.
pub fn on_server(db: &Connection) -> rusqlite::Result<Vec<AppOnServer>> {
    on_server_with(db, &crate::integrations::registry::privacy_sheets())
}

/// Whether something runs that the notice cannot speak for: a running
/// container that matches no known app (Bottleship's, Ghostship's and
/// Caddy's own excepted), or a connected app with no sheet.
pub fn unknown_running_with(db: &Connection, sheets: &[AppSheet]) -> rusqlite::Result<bool> {
    // Only apps the notice has words for: one that is merely recognised is
    // neither listed nor covered, so it must not count as known.
    let known_images: Vec<String> = sheets
        .iter()
        .filter(|app| app.sheet.is_some())
        .filter_map(|app| app.find.as_ref())
        .flat_map(|find| find.images.iter().cloned())
        .collect();
    for machine in views(db)? {
        for container in machine.containers.iter().filter(|c| c.state == "running") {
            let name = crate::integrations::image_name(&container.image);
            if !known_images.contains(&name) && !own_image(&container.image) {
                return Ok(true);
            }
        }
    }
    let with_sheet: BTreeSet<&str> = sheets
        .iter()
        .filter(|app| app.sheet.is_some())
        .map(|app| app.key.as_str())
        .collect();
    Ok(connected_kinds(db)?
        .iter()
        .any(|kind| !with_sheet.contains(kind.as_str())))
}

/// [`unknown_running_with`], for the built-in apps.
pub fn unknown_running(db: &Connection) -> rusqlite::Result<bool> {
    unknown_running_with(db, &crate::integrations::registry::privacy_sheets())
}

/// The apps a member has an account in (state `made`).
pub fn for_member(
    db: &Connection,
    account: i64,
    apps: &[AppOnServer],
) -> rusqlite::Result<Vec<AppOnServer>> {
    let kinds: BTreeSet<String> = db
        .prepare(
            "SELECT DISTINCT c.kind FROM app_accounts a
             JOIN app_connections c ON c.id = a.connection_id
             WHERE a.account_id = ?1 AND a.state = 'made'",
        )?
        .query_map([account], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(apps
        .iter()
        .filter(|app| kinds.contains(&app.key))
        .cloned()
        .collect())
}

/// Says members don't use an app, with a reason. The app's sentences stay.
pub fn mark_unused_with(
    db: &Connection,
    sheets: &[AppSheet],
    key: &str,
    reason: &str,
    by: i64,
    at: i64,
) -> rusqlite::Result<Result<(), MarkRefused>> {
    let reason: String = reason
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .collect::<String>()
        .trim()
        .to_string();
    if reason.is_empty() {
        return Ok(Err(MarkRefused::NoReason));
    }
    if reason.chars().count() > MAX_REASON {
        return Ok(Err(MarkRefused::ReasonTooLong));
    }
    let Some(app) = sheets.iter().find(|app| app.key == key) else {
        return Ok(Err(MarkRefused::UnknownApp));
    };
    db.execute(
        "INSERT INTO privacy_app_marks (app_key, reason, by_account, at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (app_key) DO UPDATE SET reason = excluded.reason,
             by_account = excluded.by_account, at = excluded.at",
        params![key, reason, by, at],
    )?;
    crate::auth::record(
        db,
        at,
        crate::auth::Record::new(
            crate::auth::Event::PrivacyAppMarked,
            Some(crate::auth::AccountId::new(by)),
            None,
        )
        .subject(&app.name),
    )?;
    Ok(Ok(()))
}

/// [`mark_unused_with`], for the built-in apps.
pub fn mark_unused(
    db: &Connection,
    key: &str,
    reason: &str,
    by: i64,
    at: i64,
) -> rusqlite::Result<Result<(), MarkRefused>> {
    mark_unused_with(
        db,
        &crate::integrations::registry::privacy_sheets(),
        key,
        reason,
        by,
        at,
    )
}

/// Takes the mark back.
pub fn unmark(db: &Connection, key: &str, by: i64, at: i64) -> rusqlite::Result<()> {
    let name = crate::integrations::registry::privacy_sheets()
        .into_iter()
        .find(|app| app.key == key)
        .map_or_else(|| key.to_string(), |app| app.name);
    let removed = db.execute("DELETE FROM privacy_app_marks WHERE app_key = ?1", [key])?;
    if removed > 0 {
        crate::auth::record(
            db,
            at,
            crate::auth::Record::new(
                crate::auth::Event::PrivacyAppUnmarked,
                Some(crate::auth::AccountId::new(by)),
                None,
            )
            .subject(&name),
        )?;
    }
    Ok(())
}

/// The mark for one app, if any.
pub fn mark_of(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT reason FROM privacy_app_marks WHERE app_key = ?1",
        [key],
        |row| row.get(0),
    )
    .optional()
}

/// The apps' own limits in days, read at most once an hour and kept in
/// memory only. A failed read leaves nothing (the sheet's `how_long` shows).
pub struct LimitCache;

fn cache() -> &'static Mutex<HashMap<String, i64>> {
    static CACHE: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

impl LimitCache {
    /// The days an app says it keeps records, if read.
    pub fn days(key: &str) -> Option<i64> {
        cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .copied()
    }

    /// Remembers (or forgets, with `None`) one app's limit.
    pub fn set(key: &str, days: Option<i64>) {
        let mut held = cache().lock().unwrap_or_else(PoisonError::into_inner);
        match days.filter(|days| (1..=36_500).contains(days)) {
            Some(days) => held.insert(key.to_string(), days),
            None => held.remove(key),
        };
    }

    /// Reads each connected app's limit through its connection. Once an hour.
    pub async fn refresh(state: &crate::web::AppState) {
        let wanted: Vec<(String, i64, crate::integrations::Integration)> =
            crate::integrations::BUILT_IN
                .iter()
                .filter_map(|(_, text)| crate::integrations::read_any(text.as_bytes()).ok())
                .filter(|integration| {
                    integration
                        .privacy
                        .as_ref()
                        .is_some_and(|sheet| sheet.limit_read.is_some())
                })
                .map(|integration| (integration.key.clone(), 0, integration))
                .collect();
        let sealer = state.auth.widget_sealer();
        for (key, _, integration) in wanted {
            let Some(limit) = integration
                .privacy
                .as_ref()
                .and_then(|sheet| sheet.limit_read.clone())
            else {
                continue;
            };
            let kind = key.clone();
            let sealer = sealer.clone();
            let reach = state
                .db
                .read(move |db| {
                    let id: Option<i64> = db
                        .query_row(
                            "SELECT id FROM app_connections WHERE kind = ?1 ORDER BY id LIMIT 1",
                            [&kind],
                            |row| row.get(0),
                        )
                        .optional()?;
                    match id {
                        Some(id) => crate::connections::target(db, &sealer, id),
                        None => Ok(None),
                    }
                })
                .await;
            let Ok(Some((target, Ok(secret)))) = reach else {
                Self::set(&key, None);
                continue;
            };
            let days = ask(&integration, &limit, &target, secret.as_deref()).await;
            Self::set(&key, days);
        }
    }
}

/// One read of one number.
async fn ask(
    integration: &crate::integrations::Integration,
    limit: &crate::integrations::LimitRead,
    target: &crate::widgets::apps::Target,
    key: Option<&str>,
) -> Option<i64> {
    let mut acting = integration.clone();
    acting
        .words
        .insert("limit".to_string(), format!("{{{}}}", limit.field));
    let read: crate::integrations::Read = serde_json::from_value(serde_json::json!({
        "path": limit.path,
        "lines": [{ "main": ["limit"], "needed": true }]
    }))
    .ok()?;
    acting.reads = vec![read];
    acting.views.clear();
    let lines = crate::integrations::run(&acting, target, key, crate::web::now())
        .await
        .ok()?;
    lines.first()?.main.trim().parse::<i64>().ok()
}

#[cfg(test)]
#[path = "apps_tests.rs"]
mod tests;
