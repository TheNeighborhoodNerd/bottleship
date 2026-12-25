//! Which device is on which port of a switch, from the switches a machine's
//! Ghostship reads over SNMP (the Scanopy port, S2; see
//! `ghostship/src/snmp.rs`).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use ghostship_proto::snmp::{
    MAX_SWITCHES, SnmpAsk, SnmpCounters, SnmpCountersAsk, SnmpReport, checked, checked_counters,
    checked_problem,
};
use ghostship_proto::{KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

/// How often a machine is asked: the switches' tables change slowly, and each
/// walk is a few dozen small requests.
pub const ASK_EVERY_SECONDS: u64 = 300;
/// What a switch said is shown for this long without a newer answer.
const KEEP_SECONDS: i64 = 24 * 60 * 60;

/// Ask ids, apart from the service check's (3 << 61), host watch's (1 << 62)
/// and lldp's (7 << 60).
static NEXT_ID: AtomicU64 = AtomicU64::new(5 << 60);

/// A new ask; its answer is taken only for this id.
pub fn request(now: i64) -> (u64, ToGhostship) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    (id, ToGhostship::SnmpAsk(SnmpAsk { id, at: now }))
}

/// How often a machine is asked for its switches' byte counters while the
/// map shows traffic. Ghostship answers at most every ten seconds whatever
/// it is asked; a little longer here, so no ask is wasted.
pub const COUNT_EVERY_SECONDS: u64 = 11;
/// The counters are asked for this long after the map last asked for rates.
const WANTED_FOR: i64 = 30;
/// A rate is shown this long after the reading it came from.
const RATE_FOR: i64 = 30;
/// Two readings of a switch give a rate when they are this far apart, in
/// milliseconds on the machine's own clock.
const APART: std::ops::RangeInclusive<u64> = 5_000..=60_000;
/// A port that doesn't say its speed is taken to carry at most ten
/// gigabits a second, in bytes.
const FASTEST: u64 = 1_250_000_000;
/// A port walk older than this says nothing of who is on a port now.
const PORTS_FOR: i64 = 600;

/// Until when (in seconds) the counters are wanted: set by the map's
/// traffic request, read by each machine's connection.
static WANTED_UNTIL: AtomicI64 = AtomicI64::new(0);

/// The map asked for rates: the switches' counters are wanted for a while.
pub fn want(now: i64) {
    WANTED_UNTIL.store(now + WANTED_FOR, Ordering::Relaxed);
}

/// Whether anyone looked at the map's traffic lately.
pub fn wanted(now: i64) -> bool {
    now < WANTED_UNTIL.load(Ordering::Relaxed)
}

/// A new ask for the counters; its answer is taken only for this id.
pub fn counters_request(now: i64) -> (u64, ToGhostship) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    (
        id,
        ToGhostship::SnmpCountersAsk(SnmpCountersAsk { id, at: now }),
    )
}

/// By port: what the switch received and sent, in bytes.
type PortBytes = BTreeMap<String, (u64, u64)>;

/// The last reading of one switch by one machine, and the rates it gave.
#[derive(Debug, Default)]
struct Counted {
    /// The machine's own clock at the reading, in milliseconds.
    ms: u64,
    /// By port: what the switch received and sent, in bytes.
    ports: BTreeMap<String, (u64, u64)>,
    /// The reading before this one, when the two fit together: many
    /// switches renew their counters only every few seconds, so the rate
    /// between two readings jumps, and the rate over three is steadier.
    older: Option<(u64, PortBytes)>,
    /// By port: what the device there gets and sends, in bytes a second.
    rates: BTreeMap<String, (i64, i64)>,
    at: i64,
}

/// By machine and switch. Never kept anywhere else.
static COUNTED: Mutex<BTreeMap<(String, String), Counted>> = Mutex::new(BTreeMap::new());

fn counted_now() -> std::sync::MutexGuard<'static, BTreeMap<(String, String), Counted>> {
    COUNTED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The rate at a switch port between two readings `ms` apart, as the device
/// on it sees it: what the switch sent out of the port is the device's
/// download, what it received there the device's upload. `None`, never a
/// guess, when a counter went down (the switch restarted or the counter
/// began again), the readings are too close or too far apart, or the rate
/// is more than the port can carry.
fn port_rate(
    before: (u64, u64),
    after: (u64, u64),
    ms: u64,
    speed: Option<u32>,
) -> Option<(i64, i64)> {
    if !APART.contains(&ms) {
        return None;
    }
    // A tenth over the port's speed is still believed.
    let most = speed.map_or(FASTEST, |megabits| u64::from(megabits) * 137_500);
    let per_second = |before: u64, after: u64| {
        let rate = after.checked_sub(before)?.checked_mul(1000)? / ms;
        (rate <= most).then_some(i64::try_from(rate).ok()?)
    };
    let (received, sent) = (
        per_second(before.0, after.0)?,
        per_second(before.1, after.1)?,
    );
    Some((sent, received))
}

/// Takes a machine's counters: the rate at each port since that machine's
/// reading before, by the machine's own clock. Only checked switches and
/// ports, at most [`MAX_SWITCHES`].
pub fn counted(machine: &str, report: &SnmpCounters, now: i64) {
    let mut all = counted_now();
    all.retain(|_, counted| now - counted.at < 3600);
    for switch in report
        .switches
        .iter()
        .take(MAX_SWITCHES)
        .filter_map(checked_counters)
    {
        let ports: BTreeMap<String, (u64, u64)> = switch
            .ports
            .iter()
            .map(|port| (port.name.clone(), (port.rx, port.tx)))
            .collect();
        let key = (machine.to_string(), switch.name.clone());
        // Not when the machine's clock went back: its Ghostship started
        // again.
        let before = all.remove(&key).filter(|before| switch.ms > before.ms);
        let rates = before.as_ref().map_or_else(BTreeMap::new, |before| {
            switch
                .ports
                .iter()
                .filter_map(|port| {
                    let now = (port.rx, port.tx);
                    // The last step must make sense by itself.
                    let step = port_rate(
                        *before.ports.get(&port.name)?,
                        now,
                        switch.ms - before.ms,
                        port.speed,
                    )?;
                    let wide = before.older.as_ref().and_then(|(ms, ports)| {
                        port_rate(*ports.get(&port.name)?, now, switch.ms - ms, port.speed)
                    });
                    Some((port.name.clone(), wide.unwrap_or(step)))
                })
                .collect()
        });
        // The reading before is kept only if every port went on from it: a
        // switch that restarted starts afresh.
        let older = before
            .filter(|before| {
                ports.iter().all(|(name, now)| {
                    before
                        .ports
                        .get(name)
                        .is_none_or(|was| now.0 >= was.0 && now.1 >= was.1)
                })
            })
            .map(|before| (before.ms, before.ports));
        all.insert(
            key,
            Counted {
                ms: switch.ms,
                ports,
                older,
                rates,
                at: now,
            },
        );
    }
}

/// A machine's counters are forgotten (it no longer allows `snmp`, or is gone).
pub fn forget_counted(machine: &str) {
    counted_now().retain(|(of, _), _| of != machine);
}

/// The devices that are alone on a switch port, as machine, switch, port
/// and hardware address: the port walk of the last ten minutes found only
/// this address there, the port leads to no other switch, the address is
/// alone on no other port, and no source knows the device as wireless (a
/// phone that moved stays in a switch's table for a few minutes).
pub fn alone_on_ports(
    db: &Connection,
    now: i64,
) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    db.prepare(
        "SELECT a.machine, a.switch, a.port, a.mac FROM switch_macs a
         WHERE a.seen >= ?1 AND a.neighbour IS NULL AND a.on_port = 1
           AND NOT EXISTS (
               SELECT 1 FROM switch_macs b
               WHERE b.mac = a.mac AND b.seen >= ?1 AND b.neighbour IS NULL AND b.on_port = 1
                 AND (b.switch <> a.switch OR b.port <> a.port))
           AND NOT EXISTS (
               SELECT 1 FROM network_seen s
               WHERE s.mac = a.mac AND (s.kind = 'wireless' OR s.signal IS NOT NULL))
         ORDER BY a.machine, a.switch, a.port",
    )?
    .query_map([now - PORTS_FOR], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?
    .collect()
}

/// The rate at the switch port of each device in `alone` (from
/// [`alone_on_ports`]), by hardware address, from readings of the last
/// half minute. A port without a fresh rate gives none.
pub fn port_rates(
    alone: &[(String, String, String, String)],
    now: i64,
) -> BTreeMap<String, (i64, i64)> {
    let all = counted_now();
    alone
        .iter()
        .filter_map(|(machine, switch, port, mac)| {
            let counted = all.get(&(machine.clone(), switch.clone()))?;
            (now - counted.at < RATE_FOR).then_some(())?;
            Some((mac.clone(), *counted.rates.get(port)?))
        })
        .collect()
}

/// Keeps what the switches in a machine's report said, in place of what the
/// machine said of those switches before: only checked switches, ports and
/// addresses. What it said of other switches stays for a day. A machine that
/// no longer allows `snmp` has everything removed instead. False if the
/// machine is gone or paired again.
pub fn record(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    report: &SnmpReport,
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    let allowed: Option<String> = transaction
        .query_row(
            "SELECT allowed FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| row.get(0),
        )
        .optional()?;
    let Some(allowed) = allowed else {
        return Ok(false);
    };
    if !allowed.split(',').any(|w| w == "snmp") {
        forget(&transaction, machine)?;
        transaction.commit()?;
        return Ok(true);
    }
    transaction.execute(
        "DELETE FROM switch_macs WHERE machine = ?1 AND seen < ?2",
        (machine, now - KEEP_SECONDS),
    )?;
    // The switches that gave trouble now replace those that did before (S6).
    transaction.execute("DELETE FROM switch_problems WHERE machine = ?1", [machine])?;
    let mut add_problem = transaction.prepare(
        "INSERT OR REPLACE INTO switch_problems (machine, switch, reason, seen)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    let mut add_mac = transaction.prepare(
        "INSERT OR REPLACE INTO switch_macs
            (machine, switch, port, mac, neighbour, on_port, seen)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for problem in report
        .problems
        .iter()
        .take(MAX_SWITCHES)
        .filter_map(checked_problem)
    {
        add_problem.execute((machine, &problem.switch, &problem.reason, now))?;
    }
    for switch in report
        .switches
        .iter()
        .take(MAX_SWITCHES)
        .filter_map(checked)
    {
        transaction.execute(
            "DELETE FROM switch_macs WHERE machine = ?1 AND switch = ?2",
            (machine, &switch.name),
        )?;
        for port in &switch.ports {
            let on_port = i64::try_from(port.macs.len()).unwrap_or(i64::MAX);
            for mac in &port.macs {
                add_mac.execute((
                    machine,
                    &switch.name,
                    &port.name,
                    mac,
                    &port.neighbour,
                    on_port,
                    now,
                ))?;
            }
        }
    }
    drop((add_problem, add_mac));
    transaction.commit()?;
    Ok(true)
}

/// Removes everything a machine's switches said (it stopped reading them).
pub fn forget(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM switch_macs WHERE machine = ?1", [machine])?;
    db.execute("DELETE FROM switch_problems WHERE machine = ?1", [machine])?;
    db.execute("DELETE FROM switch_speeds WHERE machine = ?1", [machine])?;
    Ok(())
}

/// The switches a machine could not read in its last answer of the last day,
/// with the reason each gave, by name.
pub fn problems_of(
    db: &Connection,
    machine: &str,
    now: i64,
) -> rusqlite::Result<Vec<(String, String)>> {
    db.prepare(
        "SELECT switch, reason FROM switch_problems
         WHERE machine = ?1 AND seen >= ?2 ORDER BY switch",
    )?
    .query_map((machine, now - KEEP_SECONDS), |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?
    .collect()
}

/// The switch and port a device is plugged into, from the newest answers of
/// the last day: where its address was learned on a port that doesn't lead
/// to another switch (an address behind a trunk is somewhere farther). If
/// several switches name it, the port with the fewest addresses on it.
pub fn of_device(
    db: &Connection,
    mac: &str,
    now: i64,
) -> rusqlite::Result<Option<(String, String)>> {
    db.query_row(
        "SELECT switch, port FROM switch_macs
         WHERE mac = ?1 AND neighbour IS NULL AND seen >= ?2
         ORDER BY on_port ASC, seen DESC, switch, port LIMIT 1",
        (mac, now - KEEP_SECONDS),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use ghostship_proto::snmp::{Switch, SwitchPort};

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn machine(db: &mut Connection, allowed: &str) -> (String, [u8; KEY_LEN]) {
        let (id, _) = crate::machines::add(db, "NAS", 0).unwrap().unwrap();
        let key = [9u8; KEY_LEN];
        db.execute(
            "UPDATE machines SET ghostship_key = ?2, allowed = ?3 WHERE id = ?1",
            (&id, key.as_slice(), allowed),
        )
        .unwrap();
        (id, key)
    }

    fn port(name: &str, neighbour: Option<&str>, macs: &[&str]) -> SwitchPort {
        SwitchPort {
            name: name.into(),
            neighbour: neighbour.map(Into::into),
            macs: macs.iter().map(|mac| (*mac).to_string()).collect(),
        }
    }

    fn report(switches: Vec<Switch>) -> SnmpReport {
        SnmpReport {
            id: 1,
            at: 10,
            switches,
            problems: Vec::new(),
        }
    }

    const A: &str = "02:00:00:00:00:0a";
    const B: &str = "02:00:00:00:00:0b";
    const C: &str = "02:00:00:00:00:0c";

    fn core() -> Switch {
        Switch {
            name: "core".into(),
            ports: vec![
                port("Gi1", None, &[A]),
                // A trunk to another switch, with a crowd behind it.
                port("Gi8", Some("attic"), &[B, C]),
            ],
        }
    }

    #[test]
    fn the_rate_at_a_port_is_the_devices_and_never_a_spike() {
        // The switch received 20 000 bytes on the port and sent 2 000 000
        // out of it in ten seconds: the device there got 200 000 a second
        // and sent 2 000. The two differ a hundredfold, so a swap can't pass.
        assert_eq!(
            port_rate((1_000, 5_000), (21_000, 2_005_000), 10_000, Some(1000)),
            Some((200_000, 2_000))
        );
        // A counter that went down: the switch restarted.
        assert_eq!(port_rate((1_000, 5_000), (10, 9_000), 10_000, None), None);
        assert_eq!(port_rate((1_000, 5_000), (2_000, 10), 10_000, None), None);
        // Too close together, or too far apart.
        assert_eq!(port_rate((0, 0), (10, 10), 900, None), None);
        assert_eq!(port_rate((0, 0), (10, 10), 120_000, None), None);
        // More than a 100 megabit port can carry (12.5 million bytes a
        // second, and a tenth): not believed. On a gigabit port it is.
        let fast = (0, 140_000_000);
        assert_eq!(port_rate((0, 0), fast, 10_000, Some(100)), None);
        assert_eq!(
            port_rate((0, 0), fast, 10_000, Some(1000)),
            Some((14_000_000, 0))
        );
        // A port that doesn't say its speed: ten gigabits at most.
        assert_eq!(port_rate((0, 0), (0, u64::MAX / 2000), 10_000, None), None);
    }

    fn counters(id: u64, ms: u64, ports: &[(&str, u64, u64)]) -> SnmpCounters {
        SnmpCounters {
            id,
            at: 0,
            switches: vec![ghostship_proto::snmp::SwitchCounters {
                name: "core".into(),
                ms,
                ports: ports
                    .iter()
                    .map(|(name, rx, tx)| ghostship_proto::snmp::PortCounters {
                        name: (*name).to_string(),
                        rx: *rx,
                        tx: *tx,
                        speed: Some(1000),
                    })
                    .collect(),
            }],
        }
    }

    #[test]
    fn two_readings_give_a_rate_only_to_a_device_alone_on_its_port() {
        let mut db = db();
        let (id, key) = machine(&mut db, "snmp");
        // Gi1: one device. Gi2: two (a small switch behind it). Gi8: one
        // address, but the port leads to another switch. Gi3: a phone, which
        // a controller knows as wireless, still in the table.
        const D: &str = "02:00:00:00:00:0d";
        const E: &str = "02:00:00:00:00:0e";
        let switch = Switch {
            name: "core".into(),
            ports: vec![
                port("Gi1", None, &[A]),
                port("Gi2", None, &[B, C]),
                port("Gi3", None, &[E]),
                port("Gi8", Some("attic"), &[D]),
            ],
        };
        assert!(record(&db, &id, &key, &report(vec![switch]), 1_000).unwrap());
        db.execute(
            "INSERT INTO network_devices (mac, known, first_seen, last_seen) VALUES (?1, 0, 1, 1)",
            [E],
        )
        .unwrap();
        db.execute(
            "INSERT INTO network_seen (mac, source, ips, kind, seen)
             VALUES (?1, 'connection:1', '', 'wireless', 1)",
            [E],
        )
        .unwrap();
        let alone = alone_on_ports(&db, 1_100).unwrap();
        assert_eq!(
            alone,
            vec![(
                id.clone(),
                "core".to_string(),
                "Gi1".to_string(),
                A.to_string()
            )]
        );
        // One reading says nothing yet.
        let ports = [("Gi1", 1_000, 5_000), ("Gi2", 0, 0)];
        counted(&id, &counters(1, 50_000, &ports), 1_100);
        assert!(port_rates(&alone, 1_100).is_empty());
        // The second, ten seconds later on the machine's clock.
        let ports = [("Gi1", 21_000, 2_005_000), ("Gi2", 900_000, 900_000)];
        counted(&id, &counters(2, 60_000, &ports), 1_111);
        let rates = port_rates(&alone, 1_111);
        assert_eq!(rates.get(A), Some(&(200_000, 2_000)));
        assert_eq!(rates.len(), 1);
        // A third: the rate is the one over both steps (the switch sent
        // 6 000 000 bytes in twenty seconds), not the last step's 400 000.
        let ports = [("Gi1", 41_000, 6_005_000)];
        counted(&id, &counters(3, 70_000, &ports), 1_122);
        assert_eq!(port_rates(&alone, 1_122).get(A), Some(&(300_000, 2_000)));
        // A counter that went down: no rate, and the next starts afresh
        // from the reading after the fall, not from one before it.
        counted(&id, &counters(4, 80_000, &[("Gi1", 5, 5)]), 1_133);
        assert!(port_rates(&alone, 1_133).is_empty());
        let ports = [("Gi1", 20_005, 2_000_005)];
        counted(&id, &counters(5, 90_000, &ports), 1_144);
        assert_eq!(port_rates(&alone, 1_144).get(A), Some(&(200_000, 2_000)));
        // Nobody reads on: the rate is not shown for ever.
        assert!(port_rates(&alone, 1_200).is_empty());
        // The machine's Ghostship started again (its clock is back near
        // nought): no rate from that pair.
        counted(
            &id,
            &counters(6, 4_000, &[("Gi1", 30_000, 3_000_000)]),
            1_210,
        );
        assert!(port_rates(&alone, 1_210).is_empty());
        // A port walk older than ten minutes names nobody.
        assert!(
            alone_on_ports(&db, 1_000 + PORTS_FOR + 1)
                .unwrap()
                .is_empty()
        );
        forget_counted(&id);
        assert!(port_rates(&alone, 1_210).is_empty());
    }

    /// A switch that renews its counters less often than it is read: one
    /// round the counter stands still, the next it jumps by two rounds'
    /// worth. Over two steps the rate is the real one both times.
    #[test]
    fn a_counter_that_stands_still_and_then_jumps_gives_a_steady_rate() {
        let id = "machine-of-the-standing-counter";
        let read = |round: u64, sent: u64, now: i64| {
            let ports = [("Gi1", sent / 100, sent)];
            counted(id, &counters(round, round * 10_000, &ports), now);
            let alone = vec![(
                id.to_string(),
                "core".to_string(),
                "Gi1".to_string(),
                A.to_string(),
            )];
            port_rates(&alone, now).get(A).copied()
        };
        // 200 000 bytes a second for real; the switch shows it late.
        assert_eq!(read(1, 0, 100), None);
        assert_eq!(read(2, 4_000_000, 110), Some((400_000, 4_000)));
        // Stood still: over the two steps 4 000 000 in twenty seconds.
        assert_eq!(read(3, 4_000_000, 120), Some((200_000, 2_000)));
        // Jumped: 8 000 000 minus 4 000 000 over twenty seconds again.
        assert_eq!(read(4, 8_000_000, 130), Some((200_000, 2_000)));
        assert_eq!(read(5, 8_000_000, 140), Some((200_000, 2_000)));
        forget_counted(id);
    }

    /// A counter that went down between the first and the second reading:
    /// nothing from that pair, and the third reading's rate is from the
    /// second only, never across the fall.
    #[test]
    fn a_counter_that_went_down_at_once_is_never_measured_across() {
        let id = "machine-of-the-fallen-counter";
        let alone = vec![(
            id.to_string(),
            "core".to_string(),
            "Gi1".to_string(),
            A.to_string(),
        )];
        counted(
            id,
            &counters(1, 10_000, &[("Gi1", 9_000_000, 9_000_000)]),
            100,
        );
        counted(id, &counters(2, 20_000, &[("Gi1", 1_000, 1_000)]), 110);
        assert!(port_rates(&alone, 110).is_empty());
        counted(id, &counters(3, 30_000, &[("Gi1", 11_000, 1_001_000)]), 120);
        assert_eq!(port_rates(&alone, 120).get(A), Some(&(100_000, 1_000)));
        forget_counted(id);
    }

    #[test]
    fn the_counters_are_wanted_only_for_a_while_after_the_map_asked() {
        // Far in the future, so no other test's time is near it.
        let then = 9_000_000_000;
        want(then);
        assert!(wanted(then + WANTED_FOR - 1));
        assert!(!wanted(then + WANTED_FOR));
    }

    #[test]
    fn a_device_is_on_the_port_it_was_learned_on_but_not_behind_a_trunk() {
        let mut db = db();
        let (id, key) = machine(&mut db, "snmp");
        assert!(record(&db, &id, &key, &report(vec![core()]), 100).unwrap());
        assert_eq!(
            of_device(&db, A, 200).unwrap(),
            Some(("core".into(), "Gi1".into()))
        );
        assert_eq!(of_device(&db, B, 200).unwrap(), None);
        // The attic switch is read too: B is on its own port, with the
        // fewest addresses, and that is the answer.
        let attic = Switch {
            name: "attic".into(),
            ports: vec![port("Fa3", None, &[B]), port("Fa24", Some("core"), &[A])],
        };
        record(&db, &id, &key, &report(vec![core(), attic]), 200).unwrap();
        assert_eq!(
            of_device(&db, B, 300).unwrap(),
            Some(("attic".into(), "Fa3".into()))
        );
        // A is still on core's Gi1, not on attic's trunk.
        assert_eq!(
            of_device(&db, A, 300).unwrap(),
            Some(("core".into(), "Gi1".into()))
        );
    }

    #[test]
    fn a_new_answer_replaces_that_switch_and_others_age_out_after_a_day() {
        let mut db = db();
        let (id, key) = machine(&mut db, "snmp");
        let other = Switch {
            name: "attic".into(),
            ports: vec![port("Fa3", None, &[B])],
        };
        record(&db, &id, &key, &report(vec![core(), other]), 100).unwrap();
        // Only core answers next time, and A moved to another port.
        let moved = Switch {
            name: "core".into(),
            ports: vec![port("Gi2", None, &[A])],
        };
        record(&db, &id, &key, &report(vec![moved]), 200).unwrap();
        assert_eq!(
            of_device(&db, A, 300).unwrap(),
            Some(("core".into(), "Gi2".into()))
        );
        // The attic's older answer still shows, then not after a day.
        assert!(of_device(&db, B, 300).unwrap().is_some());
        assert!(of_device(&db, B, 100 + KEEP_SECONDS + 1).unwrap().is_none());
    }

    #[test]
    fn nothing_is_kept_without_the_word_or_from_another_key_and_it_goes_with_it() {
        let mut db = db();
        let (id, key) = machine(&mut db, "snmp");
        assert!(!record(&db, &id, &[1u8; KEY_LEN], &report(vec![core()]), 100).unwrap());
        assert_eq!(of_device(&db, A, 200).unwrap(), None);
        record(&db, &id, &key, &report(vec![core()]), 100).unwrap();
        assert!(of_device(&db, A, 200).unwrap().is_some());
        // The word is taken away: the next answer, or the change itself, clears it.
        db.execute(
            "UPDATE machines SET allowed = 'devices' WHERE id = ?1",
            [&id],
        )
        .unwrap();
        assert!(record(&db, &id, &key, &report(vec![core()]), 300).unwrap());
        assert_eq!(of_device(&db, A, 300).unwrap(), None);
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM switch_macs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_switch_that_could_not_be_read_is_told_with_its_reason_and_clears_when_it_recovers() {
        use ghostship_proto::snmp::SwitchProblem;
        let mut db = db();
        let (id, key) = machine(&mut db, "snmp");
        let problem = |switch: &str, reason: &str| SwitchProblem {
            switch: switch.into(),
            reason: reason.into(),
        };
        let mut said = report(vec![core()]);
        said.problems = vec![
            problem("attic", "no_answer"),
            problem("garage", "slow"),
            // Not a reason Bottleship knows, and a name that isn't plain.
            problem("shed", "made_up"),
            problem("<b>\u{1b}", "error"),
        ];
        record(&db, &id, &key, &said, 100).unwrap();
        assert_eq!(
            problems_of(&db, &id, 200).unwrap(),
            [
                ("attic".to_string(), "no_answer".to_string()),
                ("garage".to_string(), "slow".to_string())
            ]
        );
        // Told again: replaced, not added to. Then recovered: gone.
        said.problems = vec![problem("attic", "empty")];
        record(&db, &id, &key, &said, 200).unwrap();
        assert_eq!(
            problems_of(&db, &id, 300).unwrap(),
            [("attic".to_string(), "empty".to_string())]
        );
        said.problems.clear();
        record(&db, &id, &key, &said, 300).unwrap();
        assert!(problems_of(&db, &id, 300).unwrap().is_empty());
        // Old ones aren't shown, and taking the word away forgets them.
        said.problems = vec![problem("attic", "slow")];
        record(&db, &id, &key, &said, 400).unwrap();
        assert!(
            problems_of(&db, &id, 400 + KEEP_SECONDS + 1)
                .unwrap()
                .is_empty()
        );
        db.execute(
            "UPDATE machines SET allowed = 'devices' WHERE id = ?1",
            [&id],
        )
        .unwrap();
        record(&db, &id, &key, &said, 500).unwrap();
        assert!(problems_of(&db, &id, 500).unwrap().is_empty());
    }

    #[test]
    fn nonsense_is_not_kept() {
        let mut db = db();
        let (id, key) = machine(&mut db, "snmp");
        let odd = Switch {
            name: "core".into(),
            ports: vec![port(
                "Gi1",
                None,
                &["ff:ff:ff:ff:ff:ff", "01:00:5e:00:00:01", "not a mac", A],
            )],
        };
        let unnamed = Switch {
            name: "<b>\u{1b}".into(),
            ports: vec![port("Gi1", None, &[B])],
        };
        record(&db, &id, &key, &report(vec![odd, unnamed]), 100).unwrap();
        let kept: i64 = db
            .query_row("SELECT COUNT(*) FROM switch_macs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1);
        assert!(of_device(&db, A, 200).unwrap().is_some());
    }

    #[test]
    fn the_machines_removal_takes_its_rows() {
        let mut db = db();
        let (id, key) = machine(&mut db, "snmp");
        record(&db, &id, &key, &report(vec![core()]), 100).unwrap();
        db.execute("PRAGMA foreign_keys = ON", []).unwrap();
        db.execute("DELETE FROM machines WHERE id = ?1", [&id])
            .unwrap();
        assert_eq!(of_device(&db, A, 200).unwrap(), None);
    }
}
