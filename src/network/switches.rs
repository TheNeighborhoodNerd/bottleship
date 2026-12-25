//! Which device is on which port of a switch, from the switches a machine's
//! Ghostship reads over SNMP (the Scanopy port, S2; see
//! `ghostship/src/snmp.rs`).

use std::sync::atomic::{AtomicU64, Ordering};

use ghostship_proto::snmp::{MAX_SWITCHES, SnmpAsk, SnmpReport, checked, checked_problem};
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
