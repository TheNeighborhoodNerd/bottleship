//! A host's figures by the hour, for the 30-day charts. The hourly tidy sums
//! each finished hour once, while its readings are still kept.

use ghostship_proto::{ContainerUsage, DiskRate, NetworkRate};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{Pick, RateTotals, Reading, readings_picked};

const HOUR: i64 = 3600;
/// How long the hours are kept.
pub const KEPT_DAYS: i64 = 30;
/// The one entry a stored hour's traffic and disk speed are under.
const ALL: &str = "all";

/// What a chart needs of one hour.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    cpu: f64,
    memory_used: i64,
    memory_total: i64,
    load1: f64,
    load5: Option<f64>,
    load15: Option<f64>,
    memory_cache: Option<i64>,
    swap_used: i64,
    swap_total: i64,
    disks: Vec<ghostship_proto::Disk>,
    temperatures: Vec<ghostship_proto::Temperature>,
    gpus: Vec<ghostship_proto::Gpu>,
    fans: Vec<ghostship_proto::Fan>,
    batteries: Vec<ghostship_proto::Battery>,
    network: Vec<NetworkRate>,
    disk_io: Vec<DiskRate>,
    containers: Vec<ContainerUsage>,
}

/// Sums every finished hour not yet kept, and drops those past 30 days.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let this_hour = now - now.rem_euclid(HOUR);
    let waiting: Vec<(String, i64)> = db
        .prepare(
            "SELECT DISTINCT s.machine_id, s.at - s.at % 3600 FROM machine_stats s
              WHERE s.at < ?1 AND NOT EXISTS (
                    SELECT 1 FROM machine_stats_hours h
                     WHERE h.machine_id = s.machine_id AND h.hour = s.at - s.at % 3600)",
        )?
        .query_map([this_hour], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (machine, hour) in waiting {
        for pick in [Pick::Average, Pick::Highest] {
            let Some(kept) = sum(db, &machine, hour, pick)? else {
                continue;
            };
            let Ok(text) = serde_json::to_string(&kept) else {
                continue;
            };
            db.execute(
                "INSERT OR IGNORE INTO machine_stats_hours (machine_id, hour, highest, reading)
                 VALUES (?1, ?2, ?3, ?4)",
                (&machine, hour, pick == Pick::Highest, text),
            )?;
        }
    }
    db.execute(
        "DELETE FROM machine_stats_hours WHERE hour < ?1",
        [now - KEPT_DAYS * 24 * HOUR],
    )?;
    Ok(())
}

/// One hour's readings as a single set of figures.
fn sum(db: &Connection, machine: &str, hour: i64, pick: Pick) -> rusqlite::Result<Option<Kept>> {
    let Some(first) = readings_picked(db, machine, hour, hour + HOUR - 1, HOUR, pick)?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    // No history of the signal: a past hour has none.
    let network = first.network_total().map(|(receive, send)| NetworkRate {
        signal: None,
        name: ALL.to_string(),
        receive: whole(receive),
        send: whole(send),
    });
    let disk_io = first.disk_io_total().map(|(read, write)| DiskRate {
        name: ALL.to_string(),
        read: whole(read),
        write: whole(write),
        busy: None,
        wait: None,
    });
    Ok(Some(Kept {
        cpu: first.cpu,
        memory_used: first.memory_used,
        memory_total: first.memory_total,
        load1: first.load1,
        load5: first.load5,
        load15: first.load15,
        memory_cache: first.memory_cache,
        swap_used: first.swap_used,
        swap_total: first.swap_total,
        disks: first.disks,
        temperatures: first.temperatures,
        gpus: first.gpus,
        fans: first.fans,
        batteries: first.batteries,
        network: network.into_iter().collect(),
        disk_io: disk_io.into_iter().collect(),
        containers: containers(db, machine, hour, pick)?,
    }))
}

/// Each container's average or highest over the hour, by name.
fn containers(
    db: &Connection,
    machine: &str,
    hour: i64,
    pick: Pick,
) -> rusqlite::Result<Vec<ContainerUsage>> {
    let one = |field: &str| pick.sql(&format!("json_extract(item.value, '$.{field}')"));
    // A reading the engine gave no network count for says nothing: it is
    // left out of the average, and the hour says "not reported" only when
    // every reading in it did.
    let network = |field: &str| {
        pick.sql(&format!(
            "CASE WHEN json_extract(item.value, '$.network_missing') THEN NULL
                  ELSE json_extract(item.value, '$.{field}') END"
        ))
    };
    // Disk speed is absent where there was no block count: such readings
    // are left out the same way, and an hour with none says "not reported".
    let disk = |field: &str| pick.sql(&format!("json_extract(item.value, '$.{field}')"));
    let query = format!(
        "SELECT json_extract(item.value, '$.name'), {}, {}, {}, {},
                MIN(COALESCE(json_extract(item.value, '$.network_missing'), 0)), {}, {}
           FROM machine_stats, json_each(machine_stats.container_usage) AS item
          WHERE machine_id = ?1 AND at >= ?2 AND at < ?3 AND json_valid(machine_stats.container_usage)
          GROUP BY 1",
        one("cpu_percent"),
        one("memory_used"),
        network("receive"),
        network("send"),
        disk("disk_read"),
        disk("disk_write"),
    );
    db.prepare(&query)?
        .query_map((machine, hour, hour + HOUR), |row| {
            let value = |at: usize| row.get::<_, Option<f64>>(at).map(Option::unwrap_or_default);
            #[allow(clippy::cast_possible_truncation)]
            let cpu_percent = value(1)? as f32;
            Ok(ContainerUsage {
                name: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                cpu_percent,
                memory_used: whole(value(2)?),
                memory_limit: 0,
                receive: whole(value(3)?),
                send: whole(value(4)?),
                network_missing: row.get::<_, Option<i64>>(5)? == Some(1),
                disk_read: row.get::<_, Option<f64>>(6)?.map(whole),
                disk_write: row.get::<_, Option<f64>>(7)?.map(whole),
            })
        })?
        .collect()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(value: f64) -> u64 {
    value.max(0.0) as u64
}

/// The hours since `since`, oldest first, then what has not been summed yet
/// (at least the hour now running), thinned the same way.
pub fn readings(
    db: &Connection,
    machine: &str,
    since: i64,
    pick: Pick,
) -> rusqlite::Result<Vec<Reading>> {
    let mut found: Vec<Reading> = db
        .prepare(
            "SELECT hour, reading FROM machine_stats_hours
              WHERE machine_id = ?1 AND hour >= ?2 AND highest = ?3 ORDER BY hour",
        )?
        .query_map((machine, since, pick == Pick::Highest), |row| {
            let at: i64 = row.get(0)?;
            let text: String = row.get(1)?;
            Ok(reading(at, serde_json::from_str(&text).unwrap_or_default()))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let last: Option<i64> = db
        .query_row(
            "SELECT MAX(hour) FROM machine_stats_hours WHERE machine_id = ?1",
            [machine],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let tail = last.map_or(since, |hour| since.max(hour + HOUR));
    found.extend(readings_picked(db, machine, tail, i64::MAX, HOUR, pick)?);
    Ok(found)
}

fn reading(at: i64, kept: Kept) -> Reading {
    let totals = (!kept.network.is_empty() || !kept.disk_io.is_empty()).then(|| {
        let network = kept.network.first();
        let disk = kept.disk_io.first();
        #[allow(clippy::cast_precision_loss)]
        RateTotals {
            receive: network.map_or(0.0, |n| n.receive as f64),
            send: network.map_or(0.0, |n| n.send as f64),
            read: disk.map_or(0.0, |d| d.read as f64),
            write: disk.map_or(0.0, |d| d.write as f64),
        }
    });
    Reading {
        at,
        cpu: kept.cpu,
        memory_used: kept.memory_used,
        memory_total: kept.memory_total,
        load1: kept.load1,
        load5: kept.load5,
        load15: kept.load15,
        memory_cache: kept.memory_cache,
        uptime: 0,
        disks: kept.disks,
        temperatures: kept.temperatures,
        gpus: kept.gpus,
        drives: Vec::new(),
        drives_read: None,
        swap_used: kept.swap_used,
        swap_total: kept.swap_total,
        network: kept.network,
        disk_io: kept.disk_io,
        container_usage: kept.containers,
        cpu_cores: Vec::new(),
        fans: kept.fans,
        batteries: kept.batteries,
        pools: Vec::new(),
        checks: Vec::new(),
        updates: None,
        totals,
    }
}

#[cfg(test)]
#[path = "hours_tests.rs"]
mod tests;
