//! Capabilities (step 29, `f107`): one list of what a plugin may do, and
//! later a code plugin (`s37`) or an API token (`s54`), checked in one place.
//!
//! A capability is *what* and *on what* ([`Grant`]): ask an app connection,
//! read a collection, be told about one kind of event… Grants are written
//! when an admin approves an install, shown in plain words on the "This
//! plugin wants to…" page, and go with their holder.
//!
//! **No capability reaches the agent** (2026-11-18): container actions are
//! a fixed list inside the agent and come only from Bottleship's own
//! screens. There is no variant for it here, the database refuses any other
//! name, and a test fails if one is added.
//!
//! [`allowed`] is the one check. It fails closed: no grant, an unknown
//! holder or a database error all mean no.

use rusqlite::{Connection, OptionalExtension};

use crate::auth::AuthError;
use crate::db::Db;

/// What a holder may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    /// Ask an app connection for information.
    AskApp,
    /// Make changes in an app (the integration engine's actions, `s51`).
    ActOnApp,
    /// Read a collection's rows.
    ReadCollection,
    /// Add and change a collection's rows.
    WriteCollection,
    /// Show its own blocks on pages and dashboards.
    DrawBlocks,
    /// Be told when one kind of event happens.
    HearEvents,
    /// Create and remove accounts in an app (onboarding, `s55`).
    ManageAppAccounts,
    /// Send an app the fixed requests its integration file lists, to read
    /// it (Transmission's and NZBGet's reads are posted; #59). Shown at
    /// install with every request, exactly as sent.
    PostToApp,
}

impl Capability {
    pub const ALL: [Self; 8] = [
        Self::AskApp,
        Self::ActOnApp,
        Self::ReadCollection,
        Self::WriteCollection,
        Self::DrawBlocks,
        Self::HearEvents,
        Self::ManageAppAccounts,
        Self::PostToApp,
    ];

    /// How it is stored (the migration's CHECK lists the same names).
    pub fn key(self) -> &'static str {
        match self {
            Self::AskApp => "ask_app",
            Self::ActOnApp => "act_on_app",
            Self::ReadCollection => "read_collection",
            Self::WriteCollection => "write_collection",
            Self::DrawBlocks => "draw_blocks",
            Self::HearEvents => "hear_events",
            Self::ManageAppAccounts => "manage_app_accounts",
            Self::PostToApp => "post_to_app",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|capability| capability.key() == key)
    }
}

/// Who holds capabilities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    /// An installed plugin, by its key.
    Plugin(String),
    /// A program's API token (step 35), by its number.
    Token(i64),
}

impl Holder {
    fn parts(&self) -> (&'static str, String) {
        match self {
            Self::Plugin(key) => ("plugin", key.clone()),
            Self::Token(id) => ("token", id.to_string()),
        }
    }
}

/// The target a plugin's collection capabilities use for the collections
/// made from its own shapes.
pub const OWN: &str = "own";

/// One capability on one target (`""` when it needs none).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Grant {
    pub capability: Capability,
    pub target: String,
}

impl Grant {
    pub fn new(capability: Capability, target: &str) -> Self {
        Self {
            capability,
            target: target.to_string(),
        }
    }
}

/// The one check, inside a database transaction or read.
pub fn allowed(
    db: &Connection,
    holder: &Holder,
    capability: Capability,
    target: &str,
) -> rusqlite::Result<bool> {
    let (kind, key) = holder.parts();
    let key = key.as_str();
    Ok(db
        .prepare(
            "SELECT 1 FROM capability_grants
             WHERE holder_kind = ?1 AND holder = ?2 AND capability = ?3 AND target = ?4",
        )?
        .query_row((kind, key, capability.key(), target), |_| Ok(()))
        .optional()?
        .is_some())
}

/// Writes a holder's grants, replacing any it had (an install, or an
/// update the admin approved).
pub fn set_grants(
    db: &Connection,
    holder: &Holder,
    grants: &[Grant],
    now: i64,
) -> rusqlite::Result<()> {
    let (kind, key) = holder.parts();
    let key = key.as_str();
    db.execute(
        "DELETE FROM capability_grants WHERE holder_kind = ?1 AND holder = ?2",
        (kind, key),
    )?;
    let mut insert = db.prepare(
        "INSERT OR IGNORE INTO capability_grants (holder_kind, holder, capability, target, granted_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for grant in grants {
        insert.execute((kind, key, grant.capability.key(), &grant.target, now))?;
    }
    Ok(())
}

/// A holder's grants.
pub fn grants_of(db: &Connection, holder: &Holder) -> rusqlite::Result<Vec<Grant>> {
    let (kind, key) = holder.parts();
    let key = key.as_str();
    let rows = db
        .prepare(
            "SELECT capability, target FROM capability_grants
             WHERE holder_kind = ?1 AND holder = ?2 ORDER BY capability, target",
        )?
        .query_map((kind, key), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(capability, target)| {
            Capability::from_key(&capability).map(|capability| Grant { capability, target })
        })
        .collect())
}

/// [`allowed`] for code outside a transaction. A database error is a no
/// (logged by the caller).
pub async fn check(
    db: &Db,
    holder: Holder,
    capability: Capability,
    target: String,
) -> Result<bool, AuthError> {
    db.read(move |db| allowed(db, &holder, capability, &target))
        .await
        .map_err(AuthError::Db)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn every_capability_has_one_stored_name() {
        for capability in Capability::ALL {
            assert_eq!(Capability::from_key(capability.key()), Some(capability));
        }
    }

    /// 2026-11-18: no plugin, of any kind, can ever reach the agent. A
    /// capability for containers, the host or the agent fails this test.
    #[test]
    fn no_capability_reaches_the_agent() {
        for capability in Capability::ALL {
            let key = capability.key();
            for word in [
                "agent",
                "container",
                "docker",
                "podman",
                "host",
                "socket",
                "exec",
            ] {
                assert!(!key.contains(word), "{key}");
            }
        }
        // post_to_app: 2026-11-22 (#59, "yes to option 2").
        assert_eq!(
            Capability::ALL.len(),
            8,
            "a new capability needs the owner's say"
        );
    }
}
