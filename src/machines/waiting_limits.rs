//! Alert limits an import brought for a host that isn't in Bottleship yet
//! (Beszel's, 2026-12-23). They wait under the host's name and become its own
//! when a host with that name is added, or one that gives it as its host name
//! is paired.

use rusqlite::Connection;

use super::limits::{self, Kind, Pair};
use crate::auth::AccountId;

/// Keeps `limits` for a host called `host`, in place of what waited for it.
pub fn keep(
    db: &Connection,
    host: &str,
    limits: &[(Kind, Pair, u32)],
    made_by: AccountId,
) -> rusqlite::Result<()> {
    forget(db, host)?;
    for (kind, pair, minutes) in limits {
        db.execute(
            "INSERT INTO waiting_limits (host, kind, warning, critical, minutes, made_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            (
                host,
                kind.key(),
                pair.warning,
                pair.critical,
                minutes,
                made_by.get(),
            ),
        )?;
    }
    Ok(())
}

pub fn forget(db: &Connection, host: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM waiting_limits WHERE host = ?1", [host])?;
    Ok(())
}

/// Gives a machine the limits that waited under `host`. A limit it already
/// has stays, and what a Co-Admin left never reaches the owner's own machine
/// (#211).
pub(super) fn take(db: &Connection, machine: &str, host: &str, now: i64) -> rusqlite::Result<()> {
    let found: Vec<(String, Pair, u32, i64)> = db
        .prepare(
            "SELECT kind, warning, critical, minutes, made_by FROM waiting_limits WHERE host = ?1",
        )?
        .query_map([host], |row| {
            let pair = Pair {
                warning: row.get(1)?,
                critical: row.get(2)?,
            };
            Ok((row.get(0)?, pair, row.get(3)?, row.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let owners = super::made_by_owner(db, machine)? != Some(false);
    let mut used = false;
    for (word, pair, minutes, made_by) in found {
        let by_owner: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND owner = 1)",
            [made_by],
            |row| row.get(0),
        )?;
        if owners && !by_owner {
            continue;
        }
        let has: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM machine_limits WHERE machine_id = ?1 AND kind = ?2)",
            (machine, &word),
            |row| row.get(0),
        )?;
        let kind = Kind::ALL.into_iter().find(|kind| kind.key() == word);
        if let Some(kind) = kind
            && !has
        {
            used |= limits::set_with(db, machine, kind, pair, minutes)?;
        }
        db.execute(
            "DELETE FROM waiting_limits WHERE host = ?1 AND kind = ?2",
            (host, &word),
        )?;
    }
    if used {
        crate::auth::record_system_change(
            db,
            now,
            crate::auth::Event::SettingChanged,
            super::words::LOG_SUBJECT,
            (
                &super::name_of(db, machine)?,
                super::words::LIMITS_WAITED_LOG,
            ),
            None,
        )?;
    }
    Ok(())
}
