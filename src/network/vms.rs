//! The virtual machines on each libvirt host, from its Ghostship's read-only
//! listing (the Scanopy port, S4; see `ghostship/src/vms.rs`), and the
//! devices on the network they show up as.

use std::sync::atomic::{AtomicU64, Ordering};

use ghostship_proto::vms::{MAX_VMS, Vm, VmState, VmsAsk, VmsReport, checked};
use ghostship_proto::{KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

/// Ask ids, apart from the service check's (3 << 61), host watch's
/// (1 << 62) and the switch ports' (7 << 60).
static NEXT_ID: AtomicU64 = AtomicU64::new(9 << 60);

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
    (id, ToGhostship::VmsAsk(VmsAsk { id, at: now }))
}

fn state_word(state: VmState) -> &'static str {
    match state {
        VmState::Running => "running",
        VmState::Paused => "paused",
        VmState::ShuttingDown => "shutting_down",
        VmState::Stopped => "stopped",
        VmState::Crashed => "crashed",
        VmState::Suspended => "suspended",
        VmState::Unknown => "unknown",
    }
}

fn state_of(word: &str) -> VmState {
    match word {
        "running" => VmState::Running,
        "paused" => VmState::Paused,
        "shutting_down" => VmState::ShuttingDown,
        "stopped" => VmState::Stopped,
        "crashed" => VmState::Crashed,
        "suspended" => VmState::Suspended,
        _ => VmState::Unknown,
    }
}

/// Keeps a machine's list in place of the last: only checked machines, at
/// most [`MAX_VMS`], each name once. A machine that no longer allows `vms`
/// has its rows removed instead. False if the machine is gone or paired
/// again.
pub fn record(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    report: &VmsReport,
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
    transaction.execute("DELETE FROM machine_vms WHERE machine = ?1", [machine])?;
    if allowed.split(',').any(|w| w == "vms") {
        for vm in report.vms.iter().filter_map(checked).take(MAX_VMS) {
            // A name twice (it can't be, but a wrong peer could): the first.
            transaction.execute(
                "INSERT OR IGNORE INTO machine_vms
                    (machine, name, state, cpus, memory_mib, macs, seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                (
                    machine,
                    &vm.name,
                    state_word(vm.state),
                    vm.cpus,
                    i64::try_from(vm.memory_mib).unwrap_or(i64::MAX),
                    vm.macs.join(","),
                    now,
                ),
            )?;
        }
    }
    transaction.commit()?;
    Ok(true)
}

/// A machine's virtual machines, by name.
pub fn of(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Vm>> {
    db.prepare(
        "SELECT name, state, cpus, memory_mib, macs FROM machine_vms
         WHERE machine = ?1 ORDER BY name",
    )?
    .query_map([machine], |row| {
        let macs: String = row.get(4)?;
        Ok(Vm {
            name: row.get(0)?,
            state: state_of(&row.get::<_, String>(1)?),
            cpus: row.get(2)?,
            memory_mib: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
            macs: macs
                .split(',')
                .filter(|mac| !mac.is_empty())
                .map(str::to_string)
                .collect(),
        })
    })?
    .collect()
}

/// A virtual machine, and the addresses of the network devices it shows up
/// as: libvirt won't say a machine's addresses over its read-only socket, so
/// they are found by the hardware addresses of its cards among the devices
/// the network sources already know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub vm: Vm,
    pub ips: Vec<String>,
}

/// A machine's virtual machines with the addresses they show up at.
pub fn shown(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Shown>> {
    let vms = of(db, machine)?;
    if vms.is_empty() {
        return Ok(Vec::new());
    }
    let devices = crate::network::list(db, None)?;
    Ok(vms
        .into_iter()
        .map(|vm| {
            let mut ips: Vec<String> = Vec::new();
            for mac in &vm.macs {
                for device in devices.iter().filter(|device| &device.mac == mac) {
                    for ip in &device.ips {
                        if !ips.contains(ip) {
                            ips.push(ip.clone());
                        }
                    }
                }
            }
            Shown { vm, ips }
        })
        .collect())
}

/// Every machine's virtual machines, for the Workloads tab: (machine id,
/// virtual machine).
pub fn all(db: &Connection) -> rusqlite::Result<Vec<(String, Vm)>> {
    db.prepare(
        "SELECT machine, name, state, cpus, memory_mib, macs FROM machine_vms
         ORDER BY machine, name",
    )?
    .query_map([], |row| {
        let macs: String = row.get(5)?;
        Ok((
            row.get(0)?,
            Vm {
                name: row.get(1)?,
                state: state_of(&row.get::<_, String>(2)?),
                cpus: row.get(3)?,
                memory_mib: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
                macs: macs
                    .split(',')
                    .filter(|mac| !mac.is_empty())
                    .map(str::to_string)
                    .collect(),
            },
        ))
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
        let (id, _) = crate::machines::add(db, "Host", 0).unwrap().unwrap();
        // A key of its own: two machines can't share one.
        let count: i64 = db
            .query_row("SELECT count(*) FROM machines", [], |row| row.get(0))
            .unwrap();
        let key = [u8::try_from(count).unwrap_or(1); KEY_LEN];
        db.execute(
            "UPDATE machines SET ghostship_key = ?2, allowed = ?3 WHERE id = ?1",
            (&id, key.as_slice(), allowed),
        )
        .unwrap();
        (id, key)
    }

    fn vm(name: &str, state: VmState, macs: &[&str]) -> Vm {
        Vm {
            name: name.into(),
            state,
            cpus: 2,
            memory_mib: 1024,
            macs: macs.iter().map(|mac| (*mac).to_string()).collect(),
        }
    }

    fn report(vms: Vec<Vm>) -> VmsReport {
        VmsReport { id: 1, at: 10, vms }
    }

    #[test]
    fn a_report_replaces_the_last_and_comes_back_by_name() {
        let mut db = db();
        let (id, key) = machine(&mut db, "stats,vms");
        let first = report(vec![
            vm("web", VmState::Running, &["52:54:00:00:00:01"]),
            vm(
                "db",
                VmState::Stopped,
                &["52:54:00:00:00:02", "52:54:00:00:00:03"],
            ),
        ]);
        assert!(record(&db, &id, &key, &first, 100).unwrap());
        let listed = of(&db, &id).unwrap();
        assert_eq!(
            listed.iter().map(|vm| vm.name.as_str()).collect::<Vec<_>>(),
            ["db", "web"]
        );
        assert_eq!(listed[0].state, VmState::Stopped);
        assert_eq!(listed[0].macs.len(), 2);
        assert_eq!((listed[1].cpus, listed[1].memory_mib), (2, 1024));
        // The next report is the whole list: `db` is gone.
        let second = report(vec![vm("web", VmState::Paused, &[])]);
        assert!(record(&db, &id, &key, &second, 200).unwrap());
        let listed = of(&db, &id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].state, VmState::Paused);
        assert!(listed[0].macs.is_empty());
    }

    #[test]
    fn only_checked_machines_are_kept_each_name_once() {
        let mut db = db();
        let (id, key) = machine(&mut db, "vms");
        let odd = report(vec![
            vm(
                "good",
                VmState::Running,
                &["NOT A MAC", "52:54:00:AA:BB:CC"],
            ),
            vm("bad\nname", VmState::Running, &[]),
            vm("good", VmState::Crashed, &[]),
            vm(&"x".repeat(65), VmState::Running, &[]),
        ]);
        assert!(record(&db, &id, &key, &odd, 1).unwrap());
        let listed = of(&db, &id).unwrap();
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(
            listed[0].state,
            VmState::Running,
            "the first of a name is kept"
        );
        assert_eq!(listed[0].macs, vec!["52:54:00:aa:bb:cc".to_string()]);
    }

    #[test]
    fn a_machine_that_no_longer_allows_vms_keeps_none() {
        let mut db = db();
        let (id, key) = machine(&mut db, "vms");
        assert!(
            record(
                &db,
                &id,
                &key,
                &report(vec![vm("a", VmState::Running, &[])]),
                1
            )
            .unwrap()
        );
        assert_eq!(of(&db, &id).unwrap().len(), 1);
        db.execute("UPDATE machines SET allowed = 'stats' WHERE id = ?1", [&id])
            .unwrap();
        assert!(
            record(
                &db,
                &id,
                &key,
                &report(vec![vm("a", VmState::Running, &[])]),
                2
            )
            .unwrap()
        );
        assert!(of(&db, &id).unwrap().is_empty());
    }

    #[test]
    fn a_report_from_the_wrong_key_or_a_gone_machine_is_refused() {
        let mut db = db();
        let (id, key) = machine(&mut db, "vms");
        let list = report(vec![vm("a", VmState::Running, &[])]);
        assert!(!record(&db, &id, &[9u8; KEY_LEN], &list, 1).unwrap());
        assert!(!record(&db, "nobody", &key, &list, 1).unwrap());
        assert!(of(&db, &id).unwrap().is_empty());
    }

    #[test]
    fn all_lists_every_machines_virtual_machines() {
        let mut db = db();
        let (a, ka) = machine(&mut db, "vms");
        let (b, kb) = machine(&mut db, "vms");
        record(
            &db,
            &a,
            &ka,
            &report(vec![vm("one", VmState::Running, &[])]),
            1,
        )
        .unwrap();
        record(
            &db,
            &b,
            &kb,
            &report(vec![vm("two", VmState::Stopped, &[])]),
            1,
        )
        .unwrap();
        let everything = all(&db).unwrap();
        assert_eq!(everything.len(), 2);
        assert!(everything.iter().any(|(m, v)| *m == a && v.name == "one"));
        assert!(everything.iter().any(|(m, v)| *m == b && v.name == "two"));
    }

    #[test]
    fn a_machine_is_found_on_the_network_by_the_hardware_address_of_its_cards() {
        let mut db = db();
        let (id, key) = machine(&mut db, "vms");
        let list = report(vec![
            vm(
                "web",
                VmState::Running,
                &["52:54:00:00:00:01", "52:54:00:00:00:09"],
            ),
            vm("quiet", VmState::Stopped, &["52:54:00:00:00:02"]),
        ]);
        record(&db, &id, &key, &list, 1).unwrap();
        // Nothing known on the network yet: the machines have no address.
        let none = shown(&db, &id).unwrap();
        assert!(none.iter().all(|one| one.ips.is_empty()));
        let seen = crate::integrations::devices::Device {
            mac: "52:54:00:00:00:01".to_string(),
            name: Some("web".to_string()),
            ips: vec!["192.168.122.45".parse().unwrap()],
            kind: None,
            uplink: None,
            signal: None,
            maker: None,
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Default::default(),
        };
        // A sighting must come from a real source: this machine itself.
        crate::network::record(&mut db, &format!("machine:{id}"), &[seen], 50).unwrap();
        let found = shown(&db, &id).unwrap();
        let web = found.iter().find(|one| one.vm.name == "web").unwrap();
        assert_eq!(web.ips, vec!["192.168.122.45".to_string()]);
        let quiet = found.iter().find(|one| one.vm.name == "quiet").unwrap();
        assert!(quiet.ips.is_empty());
    }

    #[test]
    fn a_machine_page_may_ask_once_a_minute() {
        assert!(may_ask("vms-test-machine", 1000));
        assert!(!may_ask("vms-test-machine", 1030));
        assert!(may_ask("vms-test-machine", 1061));
    }

    #[test]
    fn asks_have_their_own_ids() {
        let (first, ask) = request(5);
        let (second, _) = request(5);
        assert_ne!(first, second);
        assert!(matches!(ask, ToGhostship::VmsAsk(VmsAsk { at: 5, .. })));
    }
}
