//! The service check's results (step 52, f152): which devices answered on
//! which of [`SERVICE_PORTS`], as each Ghostship machine found them. Kept
//! apart from the device list itself and joined in when shown.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use ghostship_proto::services::{
    MAX_CHECKED, SERVICE_PORTS, ServicesAsk, ServicesReport, app_question, is_service_port,
    ssh_greeting,
};
use ghostship_proto::{KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

/// Asked this often (Ghostship checks once a day; this picks it up soon).
pub const ASK_EVERY_SECONDS: u64 = 3600;
/// A port not seen this long is forgotten.
const FORGET_SECONDS: i64 = 7 * 24 * 60 * 60;

/// Far from the ids answered requests use.
static NEXT_ID: AtomicU64 = AtomicU64::new(3 << 61);

/// When each machine was last asked from a page (at most once a minute).
static ASKED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, i64>>> =
    std::sync::LazyLock::new(Default::default);

/// Whether a page may ask this machine now (and notes it).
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

pub fn request(now: i64) -> (u64, ToGhostship) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    (id, ToGhostship::ServicesAsk(ServicesAsk { id, at: now }))
}

/// A port's plain name (`Jellyfin`, `SSH`).
/// The most "new open port" alerts one service check raises; more are said
/// as one (f153).
const MAX_PORT_ALERTS: usize = 5;

/// The app connection kind whose usual port this is (#74), for "Add it as
/// an app": only apps Bottleship has an integration for.
pub fn app_kind(port: u16) -> Option<&'static str> {
    match port {
        2283 => Some("immich"),
        5055 => Some("seerr"),
        7878 => Some("radarr"),
        8096 => Some("jellyfin"),
        8686 => Some("lidarr"),
        8989 => Some("sonarr"),
        9696 => Some("prowlarr"),
        32400 => Some("plex"),
        _ => None,
    }
}

/// Whether `kind` is one [`app_kind`] gives.
pub fn is_app_kind(kind: &str) -> bool {
    SERVICE_PORTS
        .iter()
        .any(|(port, _)| app_kind(*port) == Some(kind))
}

/// The address the device page offers for its suggestions (#74): its first
/// IPv4 address, else its first address of any kind.
pub fn suggest_address(ips: &[String]) -> Option<std::net::IpAddr> {
    let parsed: Vec<std::net::IpAddr> = ips.iter().filter_map(|ip| ip.parse().ok()).collect();
    parsed
        .iter()
        .find(|ip| ip.is_ipv4())
        .or_else(|| parsed.first())
        .copied()
}

/// A query value, percent-encoded (letters, digits and `-._~` stay).
pub fn query_value(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                char::from(b).to_string()
            } else {
                ["%", &format!("{b:02X}")].concat()
            }
        })
        .collect()
}

pub fn port_name(port: u16) -> Option<&'static str> {
    SERVICE_PORTS
        .iter()
        .find(|(known, _)| *known == port)
        .map(|(_, name)| *name)
}

/// Keeps a machine's report: only ports in the list, only for devices that
/// machine itself has reported, at most [`MAX_CHECKED`] devices. False if
/// the machine is gone or paired again.
pub fn record(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    report: &ServicesReport,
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
    if !allowed.split(',').any(|w| w == "services") {
        forget(&transaction, machine)?;
        transaction.commit()?;
        return Ok(true);
    }
    // Answered as its app: only from a machine whose host allows `identify`.
    let identifies = allowed.split(',').any(|w| w == "identify");
    // When the ports were seen: the check's own time, never later than now.
    let seen_at = report.checked_at.clamp(0, now);
    if seen_at == 0 {
        return Ok(true);
    }
    let source = super::machine_source(machine);
    // A machine's first check finds every port at once: only later ones
    // alert (f153).
    let checked_before = transaction
        .query_row(
            "SELECT 1 FROM network_ports WHERE machine = ?1 LIMIT 1",
            [machine],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    let mut opened: Vec<String> = Vec::new();
    let reported: HashSet<String> = transaction
        .prepare("SELECT mac FROM network_seen WHERE source = ?1")?
        .query_map([&source], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for answered in report.found.iter().take(MAX_CHECKED) {
        let mac = answered.mac.to_ascii_lowercase();
        if !reported.contains(&mac) {
            continue;
        }
        for port in answered
            .ports
            .iter()
            .filter(|p| is_service_port(**p))
            .take(SERVICE_PORTS.len())
        {
            let new_port = transaction
                .query_row(
                    "SELECT 1 FROM network_ports WHERE mac = ?1 AND port = ?2",
                    (&mac, i64::from(*port)),
                    |_| Ok(()),
                )
                .optional()?
                .is_none();
            if checked_before && new_port {
                let known = transaction
                    .query_row(
                        "SELECT known FROM network_devices WHERE mac = ?1",
                        [&mac],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()?
                    == Some(1);
                if known {
                    opened.push(
                        [
                            "A known device (",
                            &mac,
                            ") now answers on port ",
                            &port.to_string(),
                            " (",
                            port_name(*port).unwrap_or_default(),
                            ")",
                        ]
                        .concat(),
                    );
                }
            }
            // The SSH line, checked again here: port 22 only.
            let greeting = (*port == 22)
                .then_some(answered.ssh.as_deref())
                .flatten()
                .and_then(|line| ssh_greeting(format!("{line}\n").as_bytes()));
            // Only a port that has a question, said by an allowed machine.
            let identified =
                identifies && app_question(*port).is_some() && answered.identified.contains(port);
            transaction.execute(
                "INSERT INTO network_ports (mac, machine, port, first_seen, last_seen, greeting, identified)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)
                 ON CONFLICT (mac, port, machine) DO UPDATE SET
                    last_seen = excluded.last_seen, greeting = excluded.greeting,
                    identified = excluded.identified",
                (&mac, machine, i64::from(*port), seen_at, greeting, identified),
            )?;
        }
    }
    // Within the machine's hourly share of alerts (#218).
    let name = crate::machines::name_of(&transaction, machine)?;
    if opened.len() > MAX_PORT_ALERTS {
        let said = [
            &opened.len().to_string(),
            " new open ports on known devices. See Settings, Network.",
        ]
        .concat();
        crate::machines::conditions::alert(
            &transaction,
            machine,
            &name,
            crate::events::EventKind::DevicePortNew,
            &said,
            now,
        )?;
    } else {
        for said in &opened {
            crate::machines::conditions::alert(
                &transaction,
                machine,
                &name,
                crate::events::EventKind::DevicePortNew,
                said,
                now,
            )?;
        }
    }
    // Every machine's old ones, so a machine that stopped reporting can't
    // keep them for ever.
    transaction.execute(
        "DELETE FROM network_ports WHERE last_seen < ?1",
        [now - FORGET_SECONDS],
    )?;
    transaction.commit()?;
    Ok(true)
}

/// The paired machines whose host allows the service check.
pub fn checkers(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let machines: Vec<(String, String)> = db
        .prepare("SELECT id, allowed FROM machines WHERE ghostship_key IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(machines
        .into_iter()
        .filter(|(_, allowed)| allowed.split(',').any(|w| w == "services"))
        .map(|(id, _)| id)
        .collect())
}

/// Forgets what a machine found (it no longer allows `services`, or was
/// paired again).
pub fn forget(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_ports WHERE machine = ?1", [machine])?;
    Ok(())
}

/// The ports a device answered on in the last week, by any machine, in order.
pub fn of(db: &Connection, mac: &str, now: i64) -> rusqlite::Result<Vec<u16>> {
    db.prepare(
        "SELECT DISTINCT port FROM network_ports WHERE mac = ?1 AND last_seen >= ?2 ORDER BY port",
    )?
    .query_map((mac, now - FORGET_SECONDS), |row| row.get::<_, i64>(0))?
    .map(|port| port.map(|p| u16::try_from(p).unwrap_or(0)))
    .collect()
}

/// The ports that answered as their app in the last week, by any machine.
pub fn identified(db: &Connection, mac: &str, now: i64) -> rusqlite::Result<Vec<u16>> {
    db.prepare(
        "SELECT DISTINCT port FROM network_ports
         WHERE mac = ?1 AND identified = 1 AND last_seen >= ?2 ORDER BY port",
    )?
    .query_map((mac, now - FORGET_SECONDS), |row| row.get::<_, i64>(0))?
    .map(|port| port.map(|p| u16::try_from(p).unwrap_or(0)))
    .collect()
}

/// Every device's ports seen in the last week, by any machine, in order,
/// each with whether it answered as its app: for the grouped map.
pub fn all(
    db: &Connection,
    now: i64,
) -> rusqlite::Result<std::collections::HashMap<String, Vec<(u16, bool)>>> {
    let mut found: std::collections::HashMap<String, Vec<(u16, bool)>> =
        std::collections::HashMap::new();
    let mut statement = db.prepare(
        "SELECT mac, port, MAX(identified) FROM network_ports
         WHERE last_seen >= ?1 GROUP BY mac, port ORDER BY mac, port",
    )?;
    let rows = statement.query_map([now - FORGET_SECONDS], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)? == 1,
        ))
    })?;
    for row in rows {
        let (mac, port, identified) = row?;
        if let Ok(port) = u16::try_from(port) {
            found.entry(mac).or_default().push((port, identified));
        }
    }
    Ok(found)
}

/// Forgets which ports answered as their app (the host no longer allows
/// `identify`).
pub fn forget_identified(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE network_ports SET identified = 0 WHERE machine = ?1",
        [machine],
    )?;
    Ok(())
}

/// The newest SSH line a device's port 22 gave in the last week, if any.
pub fn ssh_line(db: &Connection, mac: &str, now: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT greeting FROM network_ports
         WHERE mac = ?1 AND port = 22 AND greeting IS NOT NULL AND last_seen >= ?2
         ORDER BY last_seen DESC LIMIT 1",
        (mac, now - FORGET_SECONDS),
        |row| row.get(0),
    )
    .optional()
}

/// The machines that may wake a device: those allowing `wake` whose own
/// source has seen it (others are on another subnet).
pub fn wakers(db: &Connection, mac: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let machines: Vec<(String, String, String)> = db
        .prepare(
            "SELECT m.id, m.name, m.allowed FROM machines m
               JOIN network_seen s ON s.source = 'machine:' || m.id
              WHERE s.mac = ?1 AND m.ghostship_key IS NOT NULL
              ORDER BY m.name COLLATE NOCASE",
        )?
        .query_map([mac], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(machines
        .into_iter()
        .filter(|(_, _, allowed)| allowed.split(',').any(|w| w == "wake"))
        .map(|(id, name, _)| (id, name))
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use ghostship_proto::services::Answered;

    #[test]
    fn suggestions_for_open_ports() {
        // An app's usual port names its connection kind; others name none.
        assert_eq!(app_kind(8096), Some("jellyfin"));
        assert_eq!(app_kind(32400), Some("plex"));
        assert_eq!(app_kind(22), None);
        assert!(is_app_kind("sonarr") && !is_app_kind("other") && !is_app_kind("<b>"));
        // Every suggested kind is a built-in integration.
        for (port, _) in SERVICE_PORTS {
            if let Some(kind) = app_kind(port) {
                assert!(crate::integrations::built_in(kind).is_some(), "{kind}");
            }
        }
        // The first IPv4 address, else the first address.
        let ips = |list: &[&str]| list.iter().map(|ip| ip.to_string()).collect::<Vec<_>>();
        assert_eq!(
            suggest_address(&ips(&["fe80::1", "192.168.1.5"])),
            Some("192.168.1.5".parse().unwrap())
        );
        assert_eq!(
            suggest_address(&ips(&["junk", "fd00::5"])),
            Some("fd00::5".parse().unwrap())
        );
        assert_eq!(suggest_address(&ips(&["junk"])), None);
        assert_eq!(query_value("Den Pi & <b>"), "Den%20Pi%20%26%20%3Cb%3E");
        assert_eq!(query_value("fd00::5"), "fd00%3A%3A5");
    }

    fn db() -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut connection).unwrap();
        connection
    }

    /// A paired machine allowing `allowed`, which has reported `macs`.
    fn machine(db: &mut Connection, allowed: &str, macs: &[&str]) -> (String, [u8; KEY_LEN]) {
        let (id, _) = crate::machines::add(db, &format!("Box {}", macs.len() + allowed.len()), 0)
            .unwrap()
            .unwrap();
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM machines", [], |r| r.get(0))
            .unwrap();
        let key = [u8::try_from(count).unwrap(); KEY_LEN];
        db.execute(
            "UPDATE machines SET ghostship_key = ?2, allowed = ?3 WHERE id = ?1",
            (&id, key.as_slice(), allowed),
        )
        .unwrap();
        let devices: Vec<crate::integrations::devices::Device> = macs
            .iter()
            .map(|mac| crate::integrations::devices::Device {
                mac: (*mac).to_string(),
                name: None,
                ips: vec!["192.168.1.40".parse().unwrap()],
                kind: None,
                uplink: None,
                signal: None,
                maker: None,
                name_from: None,
                announced: Vec::new(),
                now: Default::default(),
            })
            .collect();
        super::super::record(db, &super::super::machine_source(&id), &devices, 1).unwrap();
        (id, key)
    }

    fn report(found: Vec<(&str, Vec<u16>)>) -> ServicesReport {
        ServicesReport {
            id: 1,
            at: 10,
            checked_at: 10,
            found: found
                .into_iter()
                .map(|(mac, ports)| Answered {
                    mac: mac.into(),
                    ip: "192.168.1.40".into(),
                    ports,
                    ssh: None,
                    identified: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn only_listed_ports_on_devices_the_machine_reported_are_kept() {
        let mut db = db();
        let (id, key) = machine(&mut db, "devices,services", &["02:00:00:00:00:01"]);
        let report = report(vec![
            ("02:00:00:00:00:01", vec![22, 8096, 23, 31337]),
            ("02:00:00:00:00:99", vec![22]),
        ]);
        assert!(record(&db, &id, &key, &report, 100).unwrap());
        assert_eq!(of(&db, "02:00:00:00:00:01", 300).unwrap(), vec![22, 8096]);
        assert!(of(&db, "02:00:00:00:00:99", 300).unwrap().is_empty());
        assert_eq!(port_name(8096), Some("Jellyfin"));
    }

    #[test]
    fn only_a_plain_ssh_line_on_port_22_is_kept() {
        let mut db = db();
        let (id, key) = machine(&mut db, "devices,services", &["02:00:00:00:00:01"]);
        let mut said = report(vec![("02:00:00:00:00:01", vec![22, 8096])]);
        said.found[0].ssh = Some("SSH-2.0-OpenSSH_8.2p1 Ubuntu-4ubuntu0.1".into());
        assert!(record(&db, &id, &key, &said, 100).unwrap());
        assert_eq!(
            ssh_line(&db, "02:00:00:00:00:01", 300).unwrap().as_deref(),
            Some("SSH-2.0-OpenSSH_8.2p1 Ubuntu-4ubuntu0.1")
        );
        let stored: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM network_ports WHERE greeting IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, 1);
        // A line that isn't plain is dropped, and the old one with it.
        said.found[0].ssh = Some("SSH-2.0-<script>\u{1b}".into());
        assert!(record(&db, &id, &key, &said, 200).unwrap());
        assert_eq!(ssh_line(&db, "02:00:00:00:00:01", 300).unwrap(), None);
    }

    #[test]
    fn an_app_is_recognised_only_from_a_machine_allowing_identify() {
        let mut db = db();
        let mac = "02:00:00:00:00:01";
        let (id, key) = machine(&mut db, "devices,services", &[mac]);
        // 22 has no question and 8989 wasn't found open: neither is kept.
        let mut said = report(vec![(mac, vec![22, 8096])]);
        said.found[0].identified = vec![22, 8096, 8989];
        assert!(record(&db, &id, &key, &said, 100).unwrap());
        assert!(identified(&db, mac, 300).unwrap().is_empty());
        let (id, key) = machine(&mut db, "devices,services,identify", &[mac]);
        assert!(record(&db, &id, &key, &said, 100).unwrap());
        assert_eq!(identified(&db, mac, 300).unwrap(), vec![8096]);
        forget_identified(&db, &id).unwrap();
        assert!(identified(&db, mac, 300).unwrap().is_empty());
    }

    fn alerts(db: &Connection, kind: &str) -> Vec<String> {
        db.prepare("SELECT subject FROM event_outbox WHERE kind = ?1 ORDER BY id")
            .unwrap()
            .query_map([kind], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_new_port_on_a_known_device_alerts_after_the_first_check() {
        let mut db = db();
        let known = "02:00:00:00:00:01";
        let stranger = "02:00:00:00:00:02";
        let (id, key) = machine(&mut db, "devices,services", &[known, stranger]);
        db.execute(
            "UPDATE network_devices SET known = 1 WHERE mac = ?1",
            [known],
        )
        .unwrap();
        // The first check finds everything at once: no alerts.
        record(
            &db,
            &id,
            &key,
            &report(vec![(known, vec![22]), (stranger, vec![22])]),
            100,
        )
        .unwrap();
        assert!(alerts(&db, "device_port_new").is_empty());
        // Later: a new port on the known device alerts; on an unknown one, not.
        record(
            &db,
            &id,
            &key,
            &report(vec![(known, vec![22, 8096]), (stranger, vec![22, 8096])]),
            200,
        )
        .unwrap();
        let said = alerts(&db, "device_port_new");
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains(known) && said[0].contains("8096"),
            "{}",
            said[0]
        );
        // The same port again doesn't.
        record(&db, &id, &key, &report(vec![(known, vec![22, 8096])]), 300).unwrap();
        assert_eq!(alerts(&db, "device_port_new").len(), 1);
    }

    #[test]
    fn nothing_is_kept_without_services_or_from_another_key() {
        let mut db = db();
        let (id, key) = machine(&mut db, "devices", &["02:00:00:00:00:01"]);
        let report = report(vec![("02:00:00:00:00:01", vec![22])]);
        assert!(record(&db, &id, &key, &report, 100).unwrap());
        assert!(of(&db, "02:00:00:00:00:01", 300).unwrap().is_empty());
        assert!(!record(&db, &id, &[200u8; KEY_LEN], &report, 100).unwrap());
    }

    #[test]
    fn ports_age_out_and_go_with_the_device() {
        let mut db = db();
        let (id, key) = machine(&mut db, "devices,services", &["02:00:00:00:00:01"]);
        record(
            &db,
            &id,
            &key,
            &report(vec![("02:00:00:00:00:01", vec![22])]),
            100,
        )
        .unwrap();
        record(
            &db,
            &id,
            &key,
            &report(Vec::new()),
            100 + FORGET_SECONDS + 1,
        )
        .unwrap();
        assert!(of(&db, "02:00:00:00:00:01", 300).unwrap().is_empty());
        record(
            &db,
            &id,
            &key,
            &report(vec![("02:00:00:00:00:01", vec![22])]),
            200,
        )
        .unwrap();
        super::super::forget(&db, "02:00:00:00:00:01").unwrap();
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM network_ports", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn old_ports_are_hidden_and_a_machine_that_stops_checking_forgets() {
        let mut db = db();
        let (id, key) = machine(&mut db, "devices,services", &["02:00:00:00:00:01"]);
        record(
            &db,
            &id,
            &key,
            &report(vec![("02:00:00:00:00:01", vec![22])]),
            100,
        )
        .unwrap();
        // Seen at the check's own time (10), not when it was asked.
        assert!(
            of(&db, "02:00:00:00:00:01", 10 + FORGET_SECONDS + 1)
                .unwrap()
                .is_empty()
        );
        assert_eq!(of(&db, "02:00:00:00:00:01", 300).unwrap(), vec![22]);
        // No longer allowed: forgotten at the next report.
        db.execute(
            "UPDATE machines SET allowed = 'devices' WHERE id = ?1",
            [&id],
        )
        .unwrap();
        record(&db, &id, &key, &report(Vec::new()), 400).unwrap();
        assert!(of(&db, "02:00:00:00:00:01", 300).unwrap().is_empty());
    }

    #[test]
    fn page_asks_are_at_most_one_a_minute_per_machine() {
        assert!(may_ask("m-page-1", 1000));
        assert!(!may_ask("m-page-1", 1030));
        assert!(may_ask("m-page-2", 1030));
        assert!(may_ask("m-page-1", 1061));
    }

    #[test]
    fn only_machines_allowing_wake_that_saw_the_device_may_wake_it() {
        let mut db = db();
        let (waker, _) = machine(&mut db, "devices,wake", &["02:00:00:00:00:01"]);
        let _other = machine(&mut db, "devices", &["02:00:00:00:00:01"]);
        let _far = machine(&mut db, "devices,wake", &["02:00:00:00:00:02"]);
        let found = wakers(&db, "02:00:00:00:00:01").unwrap();
        assert_eq!(
            found.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
            vec![waker]
        );
    }
}
