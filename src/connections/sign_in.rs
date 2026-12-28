//! Jellyfin, typed once (0.0.7): the address and key given to Jellyfin
//! sign-in are also set up under Settings, Apps, which dashboards read.
//!
//! - Only a key typed in that save does anything. Under Apps it does more
//!   than sign-in does (dashboards, invites, account requests, Status), so
//!   nothing is copied on its own.
//! - Only that way round. An app's key never turns sign-in on: that would
//!   let Jellyfin's users into Bottleship.
//! - A key only goes to the address it was typed for, as everywhere.
//! - A Jellyfin an admin set up at another address is left alone, and so is
//!   one whose certificate was confirmed for the old address.
//! - Disconnecting sign-in leaves the app: it is removed under Apps.

use std::net::IpAddr;

use rusqlite::Connection as Sql;

use super::{Connections, free_name, seal_into, secret_ok};
use crate::auth::{AuthError, Event, TwoStepAdminSession, WidgetSealer, record_admin_change};
use crate::fetch::AppAddress;
use crate::jellyfin::Jellyfin;

/// What Jellyfin sign-in holds, with addresses as connections keep them.
struct SignIn {
    address: String,
    /// The address sign-in had until now.
    before: Option<String>,
    key: String,
}

/// One Jellyfin under Apps.
struct Found {
    id: i64,
    name: String,
    has_certificate: bool,
}

/// An address as connections keep it, unless Bottleship may not call it.
async fn kept_form(address: &str) -> Option<String> {
    let parsed = AppAddress::parse_connection(address)?;
    let vetted = crate::fetch::vet(&parsed.host, parsed.port).await;
    (!matches!(vetted, Err(crate::fetch::FetchError::NotAllowed))).then(|| parsed.to_string())
}

/// The saved sign-in, if it has an address and a key to copy.
async fn saved(jellyfin: &Jellyfin) -> Option<(String, String)> {
    let address = jellyfin.saved_address().await.ok()??;
    let (_, key) = jellyfin.connection().await.ok()??;
    let key = key.filter(|key| secret_ok(key))?;
    Some((kept_form(&address).await?, key))
}

fn at(db: &Sql, address: &str) -> rusqlite::Result<Vec<Found>> {
    db.prepare(
        "SELECT id, name, certificate IS NOT NULL
         FROM app_connections WHERE kind = 'jellyfin' AND address = ?1 ORDER BY id",
    )?
    .query_map([address], |row| {
        Ok(Found {
            id: row.get(0)?,
            name: row.get(1)?,
            has_certificate: row.get(2)?,
        })
    })?
    .collect()
}

/// Brings Apps up to date with a sign-in whose key was just typed. The name
/// of an app it changed.
fn keep(
    db: &Sql,
    sealer: &WidgetSealer,
    given: &SignIn,
    now: i64,
) -> rusqlite::Result<Option<String>> {
    let here = at(db, &given.address)?;
    if !here.is_empty() {
        let mut changed = None;
        for app in here {
            seal_into(db, sealer, app.id, &given.key, &given.address)?;
            changed = Some(app.name);
        }
        return Ok(changed);
    }
    if let Some(before) = given.before.as_deref() {
        let mut moved = None;
        for app in at(db, before)? {
            if app.has_certificate {
                continue;
            }
            db.execute(
                "UPDATE app_connections SET address = ?1 WHERE id = ?2",
                (&given.address, app.id),
            )?;
            db.execute(
                "UPDATE widgets SET fetch_from = ?1, result = NULL, fetched_at = NULL,
                     problem = NULL WHERE connection_id = ?2",
                (&given.address, app.id),
            )?;
            seal_into(db, sealer, app.id, &given.key, &given.address)?;
            moved = Some(app.name);
        }
        if moved.is_some() {
            return Ok(moved);
        }
    }
    let any: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM app_connections WHERE kind = 'jellyfin')",
        [],
        |row| row.get(0),
    )?;
    if any {
        return Ok(None);
    }
    let name = free_name(db, "Jellyfin")?;
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at)
         VALUES (?1, 'jellyfin', ?2, ?3)",
        (&name, &given.address, now),
    )?;
    seal_into(
        db,
        sealer,
        db.last_insert_rowid(),
        &given.key,
        &given.address,
    )?;
    Ok(Some(name))
}

impl Connections {
    /// After an admin saves Jellyfin sign-in: `before` is the address it had,
    /// `new_key` whether a key was typed.
    pub async fn keep_sign_in(
        &self,
        who: &TwoStepAdminSession,
        jellyfin: &Jellyfin,
        before: Option<&str>,
        new_key: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        if !new_key {
            return Ok(());
        }
        let Some((address, key)) = saved(jellyfin).await else {
            return Ok(());
        };
        let before = before
            .and_then(AppAddress::parse_connection)
            .map(|before| before.to_string())
            .filter(|before| *before != address);
        let given = SignIn {
            address,
            before,
            key,
        };
        let sealer = self.sealer.clone();
        let admin = who.as_admin();
        self.run(move |db| {
            if let Some(name) = keep(db, &sealer, &given, now)? {
                record_admin_change(
                    db,
                    now,
                    &admin,
                    Event::SettingChanged,
                    "app connection",
                    Some(("", name.as_str())),
                    from,
                )?;
            }
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;
