//! The speed of each switch port, from the switches Ghostship reads over
//! SNMP: a cable or port that runs slower than it did is told (0.0.6), only
//! while a place takes that alert.

use std::collections::HashMap;

use ghostship_proto::snmp::{MAX_SWITCHES, SnmpCounters, checked_counters};
use rusqlite::{Connection, OptionalExtension};

use super::words;
use crate::events::EventKind;

/// How often the ports are asked for their speed for this alone.
pub const ASK_EVERY: i64 = 300;
/// A slower speed is told once it has lasted this long: a device that
/// restarts, or a cable pushed in, can start slow for a moment.
const LASTS: i64 = 10 * 60;
/// A port not read for this long starts afresh.
const KEEP: i64 = 24 * 60 * 60;
/// When a port was last read is written at most this often.
const SEEN_EVERY: i64 = 60 * 60;
/// The most ports of one switch told one by one; more are told as one (a
/// switch that restarts, or that says something odd).
const MOST: usize = 3;

/// What was kept of a port.
struct Kept {
    speed: u32,
    lower: Option<u32>,
    since: i64,
    seen: i64,
    told: bool,
}

/// One slower port: its name, the speed it had and the speed it has.
struct Slower {
    port: String,
    from: u32,
    to: u32,
}

/// Compares what the switches say now with what was kept, and tells what
/// runs slower for a while. Nothing is kept while no place takes the alert.
pub fn note(
    db: &Connection,
    machine: &str,
    report: &SnmpCounters,
    now: i64,
) -> rusqlite::Result<()> {
    if !crate::alerts::wanted(db, EventKind::LinkSlowed)? {
        return Ok(());
    }
    let transaction = db.unchecked_transaction()?;
    transaction.execute("DELETE FROM switch_speeds WHERE seen < ?1", [now - KEEP])?;
    for switch in report
        .switches
        .iter()
        .take(MAX_SWITCHES)
        .filter_map(checked_counters)
    {
        let mut kept: HashMap<String, Kept> = transaction
            .prepare(
                "SELECT port, speed, lower, COALESCE(lower_at, 0), seen, told FROM switch_speeds
                  WHERE machine = ?1 AND switch = ?2",
            )?
            .query_map((machine, &switch.name), |row| {
                Ok((
                    row.get(0)?,
                    Kept {
                        speed: row.get(1)?,
                        lower: row.get(2)?,
                        since: row.get(3)?,
                        seen: row.get(4)?,
                        told: row.get(5)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut slower = Vec::new();
        for port in &switch.ports {
            let before = kept.remove(&port.name);
            let Some(speed) = port.speed.filter(|speed| *speed > 0) else {
                // Nothing is plugged in, or it doesn't say: what comes next
                // may be another device.
                if before.is_some() {
                    forget(&transaction, machine, &switch.name, &port.name)?;
                }
                continue;
            };
            let keep = |speed: u32, lower: Option<(u32, i64)>, told: bool| {
                transaction.execute(
                    "INSERT OR REPLACE INTO switch_speeds
                        (machine, switch, port, speed, lower, lower_at, seen, told)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    (
                        machine,
                        &switch.name,
                        &port.name,
                        speed,
                        lower.map(|(lower, _)| lower),
                        lower.map(|(_, at)| at),
                        now,
                        told,
                    ),
                )
            };
            let Some(was) = before else {
                keep(speed, None, false)?;
                continue;
            };
            let write_seen = now - was.seen >= SEEN_EVERY;
            if speed >= was.speed {
                if speed > was.speed || was.lower.is_some() || write_seen {
                    keep(speed, None, was.told && speed == was.speed)?;
                }
            } else if was.lower != Some(speed) {
                keep(was.speed, Some((speed, now)), was.told)?;
            } else if now - was.since >= LASTS {
                if !told_by_another(&transaction, machine, &switch.name, &port.name, speed, now)? {
                    slower.push(Slower {
                        port: port.name.clone(),
                        from: was.speed,
                        to: speed,
                    });
                }
                keep(speed, None, true)?;
            } else if write_seen {
                keep(was.speed, Some((speed, was.since)), was.told)?;
            }
        }
        tell(&transaction, machine, &switch.name, &slower, now)?;
    }
    transaction.commit()
}

/// Whether another host that reads the same switch told this already, and the
/// port still runs that slow there.
fn told_by_another(
    db: &Connection,
    machine: &str,
    switch: &str,
    port: &str,
    speed: u32,
    now: i64,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM switch_speeds
                         WHERE machine <> ?1 AND switch = ?2 AND port = ?3
                           AND told = 1 AND speed = ?4 AND seen > ?5)",
        (machine, switch, port, speed, now - 2 * SEEN_EVERY),
        |row| row.get(0),
    )
}

fn forget(db: &Connection, machine: &str, switch: &str, port: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM switch_speeds WHERE machine = ?1 AND switch = ?2 AND port = ?3",
        (machine, switch, port),
    )?;
    Ok(())
}

fn tell(
    db: &Connection,
    machine: &str,
    switch: &str,
    slower: &[Slower],
    now: i64,
) -> rusqlite::Result<()> {
    if slower.len() > MOST {
        let said = words::links_slowed(switch, slower.len());
        return crate::events::record(db, EventKind::LinkSlowed, &said, now);
    }
    for link in slower {
        let there = on_port(db, machine, switch, &link.port)?;
        let said = words::link_slowed(switch, &link.port, there.as_deref(), link.from, link.to);
        crate::events::record(db, EventKind::LinkSlowed, &said, now)?;
    }
    Ok(())
}

/// What is on a port, when that is known: the switch it leads to, or the
/// name of the only device there.
fn on_port(
    db: &Connection,
    machine: &str,
    switch: &str,
    port: &str,
) -> rusqlite::Result<Option<String>> {
    let found: Option<(Option<String>, i64, String)> = db
        .query_row(
            "SELECT neighbour, on_port, mac FROM switch_macs
              WHERE machine = ?1 AND switch = ?2 AND port = ?3
              ORDER BY neighbour IS NULL LIMIT 1",
            (machine, switch, port),
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    match found {
        Some((Some(neighbour), ..)) => Ok(Some(neighbour)),
        Some((None, 1, mac)) => db
            .query_row(
                "SELECT COALESCE(d.name,
                        (SELECT s.name FROM network_seen s
                          WHERE s.mac = d.mac AND s.name <> '' ORDER BY s.seen DESC LIMIT 1))
                   FROM network_devices d WHERE d.mac = ?1",
                [mac],
                |row| row.get(0),
            )
            .optional()
            .map(Option::flatten),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use ghostship_proto::snmp::{PortCounters, SwitchCounters};

    const MAC: &str = "02:00:00:00:00:0a";

    fn db(kinds: &str) -> (Connection, String) {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let (id, _) = crate::machines::add(&db, "NAS", 0).unwrap().unwrap();
        crate::alerts::test_place(&db, kinds);
        (db, id)
    }

    fn report(ports: &[(&str, Option<u32>)]) -> SnmpCounters {
        SnmpCounters {
            id: 1,
            at: 0,
            switches: vec![SwitchCounters {
                name: "core".into(),
                ms: 1,
                ports: ports
                    .iter()
                    .map(|(name, speed)| PortCounters {
                        name: (*name).to_string(),
                        rx: 0,
                        tx: 0,
                        speed: *speed,
                    })
                    .collect(),
            }],
        }
    }

    fn told(db: &Connection) -> Vec<String> {
        db.prepare("SELECT subject FROM event_outbox WHERE kind = 'link_slowed' ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_link_slower_for_ten_minutes_is_told_once() {
        let (db, id) = db("link_slowed");
        db.execute(
            "INSERT INTO network_devices (mac, name, first_seen, last_seen)
             VALUES (?1, 'media-box', 1, 1)",
            [MAC],
        )
        .unwrap();
        db.execute(
            "INSERT INTO switch_macs (machine, switch, port, mac, neighbour, on_port, seen)
             VALUES (?1, 'core', '5', ?2, NULL, 1, 1)",
            (&id, MAC),
        )
        .unwrap();
        let at = |speed: u32, now: i64| note(&db, &id, &report(&[("5", Some(speed))]), now);
        at(1000, 0).unwrap();
        at(100, 300).unwrap();
        at(100, 600).unwrap();
        assert!(told(&db).is_empty(), "not yet ten minutes");
        at(100, 900).unwrap();
        at(100, 1200).unwrap();
        at(100, 1800).unwrap();
        assert_eq!(
            told(&db),
            ["Port 5 of core (media-box) dropped from 1 Gbit to 100 Mbit."]
        );
        // Back to full speed, a moment slower, and full again: nothing.
        at(1000, 2100).unwrap();
        at(100, 2400).unwrap();
        at(1000, 2700).unwrap();
        at(100, 3000).unwrap();
        at(100, 3300).unwrap();
        assert_eq!(told(&db).len(), 1);
    }

    #[test]
    fn two_hosts_reading_one_switch_tell_each_drop_once() {
        let (db, nas) = db("link_slowed");
        let (box_, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
        // Down, back up, and down again within the hour.
        for (n, speed) in [1000, 100, 100, 100, 1000, 100, 100, 100]
            .into_iter()
            .enumerate()
        {
            let now = i64::try_from(n).unwrap() * 300;
            for (host, late) in [(&nas, 0), (&box_, 7)] {
                note(&db, host, &report(&[("5", Some(speed))]), now + late).unwrap();
            }
        }
        assert_eq!(told(&db).len(), 2, "one for each drop");
        // And the filter for repeats lets the second one through.
        let event = crate::events::Event {
            kind: EventKind::LinkSlowed,
            subject: told(&db).remove(0),
            at: 900,
            address: None,
            urgent: false,
        };
        crate::alerts::reserve(&db, &event, 900).unwrap();
        assert!(!crate::alerts::sent_lately(&db, &event, 2100).unwrap());
    }

    #[test]
    fn an_empty_port_starts_afresh_and_nobody_listening_keeps_nothing() {
        let (db, id) = db("link_slowed");
        for (n, speed) in [Some(1000), None, Some(100), Some(100), Some(100)]
            .into_iter()
            .enumerate()
        {
            let now = i64::try_from(n).unwrap() * 600;
            note(&db, &id, &report(&[("5", speed)]), now).unwrap();
        }
        assert!(told(&db).is_empty(), "another device, slower by itself");

        let (db, id) = self::db("app_down");
        note(&db, &id, &report(&[("5", Some(1000))]), 0).unwrap();
        let kept: i64 = db
            .query_row("SELECT COUNT(*) FROM switch_speeds", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 0);
    }

    #[test]
    fn a_whole_switch_slower_is_one_alert() {
        let (db, id) = db("link_slowed");
        let ports = |speed| {
            ["1", "2", "3", "4"]
                .map(|name| (name, Some(speed)))
                .to_vec()
        };
        for (speed, now) in [(1000, 0), (100, 300), (100, 1000)] {
            note(&db, &id, &report(&ports(speed)), now).unwrap();
        }
        assert_eq!(told(&db), ["4 ports of core run slower than they did."]);
    }
}
