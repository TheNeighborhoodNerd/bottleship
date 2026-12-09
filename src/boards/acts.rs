//! Which app actions a board item offers, and their place in the activity log
//! (step s64, 64f; plan 2026-11-25). Built-in integrations only, and only
//! while switched on: a plugin's file takes the place of the built-in one
//! with its key, and must never act in its name.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::{reads, widgets};
use crate::auth::{AdminSession, Event, WidgetSealer, record_admin_change};
use crate::dashboards::Tile;
use crate::integrations::registry::{self, Source};
use crate::integrations::{Action, Integration, act::Outcome};
use crate::widgets::apps::Target;

/// How many actions one account may ask for in a minute.
pub const MOST_A_MINUTE: i64 = 10;
const ASKED: &str = "asked";

/// One connection an item names, with what it can be asked to do.
pub struct Offer {
    pub connection: i64,
    pub name: String,
    pub integration: Integration,
    pub actions: Vec<Action>,
    pub target: Target,
    /// `Err`: a key is saved, but needs typing again.
    pub key: Result<Option<String>, ()>,
}

/// What this item offers now. `tile` is one its viewer may see.
pub fn offers(db: &Connection, sealer: &WidgetSealer, tile: &Tile) -> rusqlite::Result<Vec<Offer>> {
    let kind = tile.kind.key();
    let Some(definition) = widgets::definition(kind) else {
        return Ok(Vec::new());
    };
    let available = registry::available(db)?;
    let mut offers = Vec::new();
    for id in reads::chosen(&tile.options) {
        let row: Option<(String, String)> = db
            .query_row(
                "SELECT name, kind FROM app_connections WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((name, app)) = row else { continue };
        if !definition.integrations.contains(&app.as_str()) {
            continue;
        }
        let Some(found) = available
            .iter()
            .find(|item| item.on && item.source == Source::BuiltIn && item.integration.key == app)
        else {
            continue;
        };
        let actions: Vec<Action> = found
            .integration
            .actions
            .iter()
            .filter(|action| action.on.as_deref() == Some(kind))
            .cloned()
            .collect();
        if actions.is_empty() {
            continue;
        }
        let Some((target, key)) = crate::connections::target(db, sealer, id)? else {
            continue;
        };
        offers.push(Offer {
            connection: id,
            name,
            integration: found.integration.clone(),
            actions,
            target,
            key,
        });
    }
    Ok(offers)
}

/// The app and what it is asked, for the log and the Admin's alert.
pub fn named(app: &str, words: &str) -> String {
    format!("{app}: {words}")
}

/// Writes that this is about to be asked, before it is, so that nothing
/// asked is missing from the log. `false`: too many in the last minute. A
/// Co-Admin's is told to the Admin with it.
pub fn reserve(
    db: &Connection,
    who: &AdminSession,
    what: &str,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<bool> {
    let lately: i64 = db.query_row(
        "SELECT COUNT(*) FROM activity
          WHERE actor_id = ?1 AND event = ?2 AND after = ?3 AND at > ?4",
        (
            who.account_id().get(),
            Event::AppAsked.key(),
            ASKED,
            now - 60,
        ),
        |row| row.get(0),
    )?;
    if lately >= MOST_A_MINUTE {
        return Ok(false);
    }
    record_admin_change(db, now, who, Event::AppAsked, what, Some(("", ASKED)), from)?;
    crate::auth::tell_admin(db, who.account_id(), now, |co_admin| {
        crate::auth::co_admin::said::app_action(co_admin, what)
    })?;
    Ok(true)
}

/// Writes how it went.
pub fn record(
    db: &Connection,
    who: &AdminSession,
    what: &str,
    outcome: Outcome,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<()> {
    record_admin_change(
        db,
        now,
        who,
        Event::AppAsked,
        what,
        Some((ASKED, outcome.word())),
        from,
    )
}
