//! Racks (S4): a rack of so many units and what is mounted in it, drawn on
//! Network → Racks. A mount covers some units from `start_u` (1 is the
//! bottom, as on a real rack) and is either a device Bottleship knows, so
//! its state shows, or only a label. Nothing is sent anywhere: this is the
//! admin's own record.

use rusqlite::{Connection, OptionalExtension, params};

pub const MAX_RACKS: usize = 10;
pub const MAX_MOUNTS: i64 = 200;
pub const MIN_UNITS: i64 = 2;
pub const MAX_UNITS: i64 = 60;
pub const MAX_NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rack {
    pub id: i64,
    pub name: String,
    pub units: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub id: i64,
    pub rack_id: i64,
    pub start_u: i64,
    pub height_u: i64,
    pub label: String,
    pub mac: Option<String>,
}

/// Why something wasn't saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NameMissing,
    BadSize,
    TooMany,
    NoSuchRack,
    /// Outside the rack, or on units something else already covers.
    NoRoom,
    /// Neither a device nor a label was given.
    NothingToMount,
}

pub fn list(db: &Connection) -> rusqlite::Result<(Vec<Rack>, Vec<Mount>)> {
    let racks = db
        .prepare("SELECT id, name, units FROM network_racks ORDER BY name COLLATE NOCASE, id")?
        .query_map([], |row| {
            Ok(Rack {
                id: row.get(0)?,
                name: row.get(1)?,
                units: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mounts = db
        .prepare(
            "SELECT id, rack_id, start_u, height_u, label, mac FROM network_rack_mounts
              ORDER BY rack_id, start_u",
        )?
        .query_map([], |row| {
            Ok(Mount {
                id: row.get(0)?,
                rack_id: row.get(1)?,
                start_u: row.get(2)?,
                height_u: row.get(3)?,
                label: row.get(4)?,
                mac: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok((racks, mounts))
}

pub fn add_rack(
    db: &Connection,
    name: &str,
    units: i64,
    at: i64,
) -> rusqlite::Result<Result<i64, Refused>> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Ok(Err(Refused::NameMissing));
    }
    if !(MIN_UNITS..=MAX_UNITS).contains(&units) {
        return Ok(Err(Refused::BadSize));
    }
    let count: i64 = db.query_row("SELECT COUNT(*) FROM network_racks", [], |row| row.get(0))?;
    if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_RACKS {
        return Ok(Err(Refused::TooMany));
    }
    db.execute(
        "INSERT INTO network_racks (name, units, made_at) VALUES (?1, ?2, ?3)",
        params![name, units, at],
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

pub fn delete_rack(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_racks WHERE id = ?1", [id])?;
    Ok(())
}

/// Mounts something at `start_u`, covering `height_u` units.
pub fn add_mount(
    db: &Connection,
    rack_id: i64,
    start_u: i64,
    height_u: i64,
    label: &str,
    mac: Option<&str>,
) -> rusqlite::Result<Result<(), Refused>> {
    let label = label.trim();
    let mac = mac.map(str::trim).filter(|mac| !mac.is_empty());
    if label.chars().count() > MAX_NAME {
        return Ok(Err(Refused::NameMissing));
    }
    if label.is_empty() && mac.is_none() {
        return Ok(Err(Refused::NothingToMount));
    }
    let units: Option<i64> = db
        .query_row(
            "SELECT units FROM network_racks WHERE id = ?1",
            [rack_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(units) = units else {
        return Ok(Err(Refused::NoSuchRack));
    };
    if start_u < 1 || height_u < 1 || start_u + height_u - 1 > units {
        return Ok(Err(Refused::NoRoom));
    }
    let (_, mounts) = list(db)?;
    let clash = mounts.iter().any(|mount| {
        mount.rack_id == rack_id
            && start_u < mount.start_u + mount.height_u
            && mount.start_u < start_u + height_u
    });
    if clash {
        return Ok(Err(Refused::NoRoom));
    }
    if i64::try_from(mounts.len()).unwrap_or(i64::MAX) >= MAX_MOUNTS {
        return Ok(Err(Refused::TooMany));
    }
    db.execute(
        "INSERT INTO network_rack_mounts (rack_id, start_u, height_u, label, mac)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![rack_id, start_u, height_u, label, mac],
    )?;
    Ok(Ok(()))
}

pub fn remove_mount(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_rack_mounts WHERE id = ?1", [id])?;
    Ok(())
}

/// How many units of `rack` nothing is mounted in.
pub fn free_units(rack: &Rack, mounts: &[Mount]) -> i64 {
    let used: i64 = mounts
        .iter()
        .filter(|mount| mount.rack_id == rack.id)
        .map(|mount| mount.height_u)
        .sum();
    (rack.units - used).max(0)
}

#[cfg(test)]
#[path = "racks_tests.rs"]
mod tests;
