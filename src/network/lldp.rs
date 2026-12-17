//! Which switch port each machine is plugged into, from its Ghostship's
//! local lldpd (the Scanopy port, P5; see `ghostship/src/lldp.rs`).

use std::sync::atomic::{AtomicU64, Ordering};

use ghostship_proto::lldp::{LldpAsk, LldpNeighbour, LldpReport, MAX_NEIGHBOURS, checked};
use ghostship_proto::{KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

/// Ask ids, apart from the service check's (3 << 61) and host watch's
/// (1 << 62).
static NEXT_ID: AtomicU64 = AtomicU64::new(7 << 60);

/// When each machine was last asked from its page (at most once a minute).
static ASKED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, i64>>> =
    std::sync::LazyLock::new(Default::default);

/// Whether the machine page may ask this machine now (and notes it).
pub fn may_ask(machine: &str, now: i64) -> bool {
    let Ok(mut asked) = ASKED.lock() else {
        return false;
    };
    asked.retain(|_, at| *at > now - 60);
    if asked.contains_key(machine) {
        return false;
    }
    asked.insert(machine.to_string(), now);
    true
}

/// A new ask; its answer is taken only for this id.
pub fn request(now: i64) -> (u64, ToGhostship) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    (id, ToGhostship::LldpAsk(LldpAsk { id, at: now }))
}

/// Keeps a machine's report in place of the last: only checked neighbours,
/// at most [`MAX_NEIGHBOURS`]. A machine that no longer allows `lldp` has
/// its rows removed instead. False if the machine is gone or paired again.
pub fn record(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    report: &LldpReport,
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
    transaction.execute("DELETE FROM machine_lldp WHERE machine = ?1", [machine])?;
    if allowed.split(',').any(|w| w == "lldp") {
        for neighbour in report
            .neighbours
            .iter()
            .filter_map(checked)
            .take(MAX_NEIGHBOURS)
        {
            transaction.execute(
                "INSERT INTO machine_lldp
                    (machine, interface, switch, switch_mac, port, port_description, seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                (
                    machine,
                    &neighbour.interface,
                    &neighbour.switch,
                    &neighbour.switch_mac,
                    &neighbour.port,
                    &neighbour.port_description,
                    now,
                ),
            )?;
        }
    }
    transaction.commit()?;
    Ok(true)
}

/// What a machine is plugged into, by its own interface.
pub fn of(db: &Connection, machine: &str) -> rusqlite::Result<Vec<LldpNeighbour>> {
    db.prepare(
        "SELECT interface, switch, switch_mac, port, port_description FROM machine_lldp
         WHERE machine = ?1 ORDER BY interface, switch, port",
    )?
    .query_map([machine], |row| {
        Ok(LldpNeighbour {
            interface: row.get(0)?,
            switch: row.get(1)?,
            switch_mac: row.get(2)?,
            port: row.get(3)?,
            port_description: row.get(4)?,
        })
    })?
    .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn machine(db: &mut Connection, allowed: &str) -> (String, [u8; KEY_LEN]) {
        let (id, _) = crate::machines::add(db, "NAS", 0).unwrap().unwrap();
        let key = [7u8; KEY_LEN];
        db.execute(
            "UPDATE machines SET ghostship_key = ?2, allowed = ?3 WHERE id = ?1",
            (&id, key.as_slice(), allowed),
        )
        .unwrap();
        (id, key)
    }

    fn report(neighbours: Vec<LldpNeighbour>) -> LldpReport {
        LldpReport {
            id: 1,
            at: 10,
            neighbours,
        }
    }

    #[test]
    fn kept_checked_replaced_and_forgotten() {
        let mut db = db();
        let (id, key) = machine(&mut db, "lldp");
        let uplink = LldpNeighbour {
            interface: "eno1".into(),
            switch: Some("core-switch".into()),
            switch_mac: Some("c0:c9:89:ef:20:d2".into()),
            port: Some("Port 7".into()),
            port_description: Some("<b>\u{1b}".into()),
        };
        assert!(record(&db, &id, &key, &report(vec![uplink.clone()]), 100).unwrap());
        let kept = of(&db, &id).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].port.as_deref(), Some("Port 7"));
        // Not plain: dropped, the rest kept.
        assert_eq!(kept[0].port_description, None);
        // Another key: refused, nothing changed.
        assert!(!record(&db, &id, &[1u8; KEY_LEN], &report(Vec::new()), 200).unwrap());
        assert_eq!(of(&db, &id).unwrap().len(), 1);
        // A new report replaces the old one.
        assert!(record(&db, &id, &key, &report(Vec::new()), 300).unwrap());
        assert!(of(&db, &id).unwrap().is_empty());
        // Without `lldp`, nothing is kept.
        db.execute(
            "UPDATE machines SET allowed = 'devices' WHERE id = ?1",
            [&id],
        )
        .unwrap();
        assert!(record(&db, &id, &key, &report(vec![uplink]), 400).unwrap());
        assert!(of(&db, &id).unwrap().is_empty());
    }
}
