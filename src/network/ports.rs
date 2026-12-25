//! The service check's results (step 52, f152): which devices answered on
//! which of [`SERVICE_PORTS`], as each Ghostship machine found them. Kept
//! apart from the device list itself and joined in when shown.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use ghostship_proto::apps::{self, MOST_APPS};
use ghostship_proto::services::{
    MAX_CHECKED, PortCert, SERVICE_PORTS, ServicesAsk, ServicesReport, can_identify,
    is_service_port, ssh_greeting,
};
use ghostship_proto::{KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

/// Asked this often (Ghostship checks once a day; this picks it up soon).
pub const ASK_EVERY_SECONDS: u64 = 3600;
/// A port not seen this long is forgotten.
const FORGET_SECONDS: i64 = 7 * 24 * 60 * 60;
const DAY: i64 = 24 * 60 * 60;

/// How far a certificate's end has come (S1): 0 more than three weeks away,
/// 1 within three weeks, 2 within a week, 3 ended. Each step alerts once.
pub fn cert_stage(ends: i64, now: i64) -> i64 {
    let left = ends - now;
    if left <= 0 {
        3
    } else if left <= 7 * DAY {
        2
    } else if left <= 21 * DAY {
        1
    } else {
        0
    }
}

/// What is wrong with this port answering on a device (S3), in plain words,
/// or nothing. Telnet sends passwords with no encryption. A Docker or Podman
/// API on port 2375 needs no password: said only when the device answered
/// `/version` as one (`recognised`, which needs the machine's `identify`),
/// never from an open port alone. A VNC server (5900) only when it offered
/// no sign-in at all (`open`).
pub fn exposure(port: u16, recognised: bool, open: bool) -> Option<&'static str> {
    match port {
        5900 if recognised && open => Some(
            "answers as a VNC server that lets anyone in without a password, which shows and controls that screen",
        ),
        23 => Some("answers on telnet, which sends passwords with no encryption"),
        2375 if recognised => Some(
            "answers as a Docker or Podman API with no password, which gives whoever connects control of that machine",
        ),
        _ => None,
    }
}

/// The alert's words for an exposed port on a device.
fn exposure_words(mac: &str, why: &str, port: u16) -> String {
    let said = format!("The device {mac} {why} (port {port}). See Network settings.");
    said.chars().take(190).collect()
}

/// The alert's words for a known device whose certificate is ending or has ended.
fn cert_alert_words(mac: &str, cert: &PortCert, now: i64) -> String {
    let left = cert.not_after - now;
    let days = (left + DAY - 1) / DAY;
    let when = if left <= 0 {
        String::from("has ended")
    } else if days == 1 {
        String::from("ends in 1 day")
    } else {
        format!("ends in {days} days")
    };
    let said = format!(
        "The certificate for {} on a known device ({mac}), port {}, {when}.",
        cert.subject, cert.port
    );
    said.chars().take(190).collect()
}

/// A day as `2033-01-01` (UTC), for the page.
pub fn day_text(at: i64) -> String {
    jiff::Timestamp::from_second(at)
        .map(|stamp| {
            stamp
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .date()
                .to_string()
        })
        .unwrap_or_default()
}

/// Far from the ids answered requests use.
static NEXT_ID: AtomicU64 = AtomicU64::new(3 << 61);

/// When each machine was last asked from a page (at most once a minute).
static ASKED: std::sync::LazyLock<std::sync::Mutex<HashMap<String, i64>>> =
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

/// The app connection kind of a recognised app, for "Add it as an app":
/// only apps Bottleship has an integration for.
fn kind_of_app(app: &str) -> Option<&'static str> {
    Some(match app {
        "Audiobookshelf" => "audiobookshelf",
        "Dockhand" => "dockhand",
        "Emby" => "emby",
        "Forgejo" => "forgejo",
        "FreshRSS" => "freshrss",
        "Glances" => "glances",
        "Home Assistant" => "homeassistant",
        "Jellystat" => "jellystat",
        "Komga" => "komga",
        "MikroTik RouterOS" => "mikrotik",
        "Netdata" => "netdata",
        "Nextcloud" => "nextcloud",
        "Ollama" => "ollama",
        "OpenWrt" => "openwrt",
        "OPNsense" => "opnsense",
        "Paperless-ngx" => "paperless-ngx",
        "PeaNUT" => "peanut",
        "pfSense" => "pfsense",
        "Pi-hole" => "pihole",
        "Proxmox VE" => "proxmox",
        "qBittorrent" => "qbittorrent",
        "SABnzbd" => "sabnzbd",
        "Tautulli" => "tautulli",
        "Traefik" => "traefik",
        "UniFi" => "unifi",
        "Vaultwarden" => "vaultwarden",
        _ => return None,
    })
}

/// A port a device answered on in the last week, as the pages show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answering {
    pub port: u16,
    /// The recognised app's name, else the port's usual use.
    pub name: &'static str,
    /// It answered as that app, not only the port is open.
    pub recognised: bool,
    /// The connection "Add it as an app" makes, if Bottleship has one.
    pub kind: Option<&'static str>,
}

/// A device's ports and recognised apps as one list, by port.
fn answering(ports: &[(u16, bool)], apps: &[(u16, &'static str)]) -> Vec<Answering> {
    let mut all: Vec<Answering> = ports
        .iter()
        .filter(|(port, _)| !apps.iter().any(|(at, _)| at == port))
        .map(|(port, identified)| Answering {
            port: *port,
            name: port_name(*port).unwrap_or_default(),
            recognised: *identified,
            kind: app_kind(*port),
        })
        .chain(apps.iter().map(|(port, app)| Answering {
            port: *port,
            name: app,
            recognised: true,
            kind: kind_of_app(app),
        }))
        .collect();
    all.sort_by_key(|one| one.port);
    all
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
    let mut expiring: Vec<String> = Vec::new();
    let mut exposed: Vec<String> = Vec::new();
    let reported: HashSet<String> = transaction
        .prepare("SELECT mac FROM network_seen WHERE source = ?1")?
        .query_map([&source], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // The same four statements for every device and port.
    let mut port_seen =
        transaction.prepare("SELECT 1 FROM network_ports WHERE mac = ?1 AND port = ?2")?;
    let mut port_identified = transaction
        .prepare("SELECT 1 FROM network_ports WHERE mac = ?1 AND port = ?2 AND identified = 1")?;
    let mut port_alerted = transaction.prepare(
        "SELECT cert_alerted FROM network_ports WHERE mac = ?1 AND port = ?2 AND machine = ?3",
    )?;
    let mut save_port = transaction.prepare(
        "INSERT INTO network_ports (mac, machine, port, first_seen, last_seen, greeting, identified,
                                    cert_subject, cert_issuer, cert_ends, cert_alerted)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (mac, port, machine) DO UPDATE SET
            last_seen = excluded.last_seen, greeting = excluded.greeting,
            identified = excluded.identified,
            cert_subject = COALESCE(excluded.cert_subject, cert_subject),
            cert_issuer = COALESCE(excluded.cert_issuer, cert_issuer),
            cert_ends = COALESCE(excluded.cert_ends, cert_ends),
            cert_alerted = excluded.cert_alerted",
    )?;
    let mut save_app = transaction.prepare(
        "INSERT INTO network_apps (mac, machine, port, app, last_seen) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (mac, port, machine) DO UPDATE SET
            app = excluded.app, last_seen = excluded.last_seen",
    )?;
    for answered in report.found.iter().take(MAX_CHECKED) {
        let mac = answered.mac.to_ascii_lowercase();
        if !reported.contains(&mac) {
            continue;
        }
        // Only names from the list, for the ports the list has them on.
        for found in answered.apps.iter().filter(|_| identifies).take(MOST_APPS) {
            if let Some(app) = apps::known(found.port, &found.app) {
                save_app.execute((&mac, machine, i64::from(found.port), app, seen_at))?;
            }
        }
        // Whether the admin marked this device known: asked once, if at all.
        let mut known: Option<bool> = None;
        for port in answered
            .ports
            .iter()
            .filter(|p| is_service_port(**p))
            .take(SERVICE_PORTS.len())
        {
            let new_port = port_seen
                .query_row((&mac, i64::from(*port)), |_| Ok(()))
                .optional()?
                .is_none();
            if checked_before && new_port && known_once(&transaction, &mac, &mut known)? {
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
            // The SSH line, checked again here: port 22 only.
            let greeting = (*port == 22)
                .then_some(answered.ssh.as_deref())
                .flatten()
                .and_then(|line| ssh_greeting(format!("{line}\n").as_bytes()));
            // Only a port that has a question, said by an allowed machine.
            let identified =
                identifies && can_identify(*port) && answered.identified.contains(port);
            // S3: a VNC server that lets anyone in, said by the same machine.
            let open = identified && *port == 5900 && answered.open.contains(port);
            // S3: telnet, or a Docker API with no password, on any device the
            // first time any machine sees it there (even on a machine's first
            // check: these are not "new", they are open). A port with a
            // question counts from the first time it is recognised.
            let newly = if can_identify(*port) {
                identified
                    && port_identified
                        .query_row((&mac, i64::from(*port)), |_| Ok(()))
                        .optional()?
                        .is_none()
            } else {
                new_port
            };
            if newly && let Some(why) = exposure(*port, identified, open) {
                exposed.push(exposure_words(&mac, why, *port));
            }
            // The certificate read on an https port (S1), checked again here:
            // only from a machine that sent it after being asked.
            let cert = answered
                .certs
                .iter()
                .filter(|cert| cert.port == *port)
                .find_map(PortCert::checked);
            let was_alerted: i64 = port_alerted
                .query_row((&mac, i64::from(*port), machine), |row| row.get(0))
                .optional()?
                .unwrap_or(0);
            let mut alerted = was_alerted;
            if let Some(cert) = &cert {
                let stage = cert_stage(cert.not_after, now);
                if stage > was_alerted {
                    // Only a device the admin marked as known alerts, like a new
                    // port; the step is kept for when it becomes known.
                    if known_once(&transaction, &mac, &mut known)? {
                        expiring.push(cert_alert_words(&mac, cert, now));
                        alerted = stage;
                    }
                } else {
                    // A renewed certificate starts over.
                    alerted = stage;
                }
            }
            save_port.execute((
                &mac,
                machine,
                i64::from(*port),
                seen_at,
                greeting,
                identified,
                cert.as_ref().map(|cert| cert.subject.as_str()),
                cert.as_ref().map(|cert| cert.issuer.as_str()),
                cert.as_ref().map(|cert| cert.not_after),
                alerted,
            ))?;
        }
    }
    drop((
        port_seen,
        port_identified,
        port_alerted,
        save_port,
        save_app,
    ));
    // Within the machine's hourly share of alerts (#218).
    let name = crate::machines::name_of(&transaction, machine)?;
    if opened.len() > MAX_PORT_ALERTS {
        let said = [
            &opened.len().to_string(),
            " new open ports on known devices. See Network settings.",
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
    // Exposed ports (S3): within the machine's hourly share, and many at once
    // are one summary.
    if exposed.len() > MAX_PORT_ALERTS {
        let said = [
            &exposed.len().to_string(),
            " devices answer on telnet, an open Docker API or a VNC server with no password. See Network settings.",
        ]
        .concat();
        crate::machines::conditions::alert(
            &transaction,
            machine,
            &name,
            crate::events::EventKind::DeviceExposed,
            &said,
            now,
        )?;
    } else {
        for said in &exposed {
            crate::machines::conditions::alert(
                &transaction,
                machine,
                &name,
                crate::events::EventKind::DeviceExposed,
                said,
                now,
            )?;
        }
    }
    // Certificates reaching an end (S1): within the machine's hourly share too.
    for said in &expiring {
        crate::machines::conditions::alert(
            &transaction,
            machine,
            &name,
            crate::events::EventKind::DeviceCertificate,
            said,
            now,
        )?;
    }
    // Every machine's old ones, so a machine that stopped reporting can't
    // keep them for ever.
    transaction.execute(
        "DELETE FROM network_ports WHERE last_seen < ?1",
        [now - FORGET_SECONDS],
    )?;
    transaction.execute(
        "DELETE FROM network_apps WHERE last_seen < ?1",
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
    db.execute("DELETE FROM network_apps WHERE machine = ?1", [machine])?;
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

/// The ports and apps one device answered on in the last week, by any
/// machine, in order.
pub fn answers(db: &Connection, mac: &str, now: i64) -> rusqlite::Result<Vec<Answering>> {
    let recognised = identified(db, mac, now)?;
    let ports: Vec<(u16, bool)> = of(db, mac, now)?
        .into_iter()
        .map(|port| (port, recognised.contains(&port)))
        .collect();
    let apps = recognised_apps(db, Some(mac), now)?
        .remove(mac)
        .unwrap_or_default();
    Ok(answering(&ports, &apps))
}

/// Each device's recognised apps, the newest finding of each port: of one
/// device, or of all.
fn recognised_apps(
    db: &Connection,
    mac: Option<&str>,
    now: i64,
) -> rusqlite::Result<HashMap<String, Vec<(u16, &'static str)>>> {
    let mut found: HashMap<String, Vec<(u16, &'static str)>> = HashMap::new();
    let mut statement = db.prepare(
        "SELECT mac, port, app FROM network_apps
         WHERE last_seen >= ?1 AND (?2 IS NULL OR mac = ?2)
         ORDER BY mac, port, last_seen DESC, machine",
    )?;
    let rows = statement.query_map((now - FORGET_SECONDS, mac), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (mac, port, app) = row?;
        // A name an earlier version kept and this one doesn't have is gone.
        let Some((port, app)) = u16::try_from(port)
            .ok()
            .and_then(|port| apps::known(port, &app).map(|app| (port, app)))
        else {
            continue;
        };
        let own = found.entry(mac).or_default();
        if own.last().is_none_or(|(at, _)| *at != port) {
            own.push((port, app));
        }
    }
    Ok(found)
}

/// Every device's ports and apps seen in the last week, by any machine, in
/// order: for the maps.
pub fn all(db: &Connection, now: i64) -> rusqlite::Result<HashMap<String, Vec<Answering>>> {
    let mut ports: HashMap<String, Vec<(u16, bool)>> = HashMap::new();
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
            ports.entry(mac).or_default().push((port, identified));
        }
    }
    let mut apps = recognised_apps(db, None, now)?;
    let mut found: HashMap<String, Vec<Answering>> = ports
        .into_iter()
        .map(|(mac, ports)| {
            let own = apps.remove(&mac).unwrap_or_default();
            let list = answering(&ports, &own);
            (mac, list)
        })
        .collect();
    // Devices with a recognised app and no port of the short list.
    for (mac, own) in apps {
        found.insert(mac, answering(&[], &own));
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
    db.execute("DELETE FROM network_apps WHERE machine = ?1", [machine])?;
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

/// A certificate read on a device's https port, for its page (S1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCert {
    pub port: u16,
    pub subject: String,
    pub issuer: String,
    pub ends: i64,
}

/// The certificates a device showed on its https ports in the last week, by
/// any machine, newest read first for each port, in port order.
pub fn certs(db: &Connection, mac: &str, now: i64) -> rusqlite::Result<Vec<DeviceCert>> {
    let mut found: Vec<DeviceCert> = Vec::new();
    let mut statement = db.prepare(
        "SELECT port, cert_subject, cert_issuer, cert_ends FROM network_ports
         WHERE mac = ?1 AND cert_ends IS NOT NULL AND cert_subject IS NOT NULL AND last_seen >= ?2
         ORDER BY port, last_seen DESC",
    )?;
    let rows = statement.query_map((mac, now - FORGET_SECONDS), |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    for row in rows {
        let (port, subject, issuer, ends) = row?;
        let Ok(port) = u16::try_from(port) else {
            continue;
        };
        if found.iter().any(|seen| seen.port == port) {
            continue;
        }
        found.push(DeviceCert {
            port,
            subject,
            issuer: issuer.unwrap_or_default(),
            ends,
        });
    }
    Ok(found)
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

/// Whether the admin marked the device known, asked of the database once per
/// device (`cache` keeps the answer).
fn known_once(db: &Connection, mac: &str, cache: &mut Option<bool>) -> rusqlite::Result<bool> {
    if let Some(known) = *cache {
        return Ok(known);
    }
    let known = db
        .prepare("SELECT known FROM network_devices WHERE mac = ?1")?
        .query_row([mac], |row| row.get::<_, i64>(0))
        .optional()?
        == Some(1);
    *cache = Some(known);
    Ok(known)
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
                seen_ago: Some(0),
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
                    open: Vec::new(),
                    apps: Vec::new(),
                    certs: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn only_listed_ports_on_devices_the_machine_reported_are_kept() {
        let mut db = db();
        let (id, key) = machine(&mut db, "devices,services", &["02:00:00:00:00:01"]);
        let report = report(vec![
            ("02:00:00:00:00:01", vec![22, 8096, 21, 31337]),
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

    #[test]
    fn every_recognised_app_offered_as_a_connection_has_an_integration() {
        let mut offered = 0;
        for port in apps::ports() {
            for kind in apps::names(port).into_iter().filter_map(kind_of_app) {
                assert!(crate::integrations::built_in(kind).is_some(), "{kind}");
                offered += 1;
            }
        }
        assert!(offered >= 20);
        assert_eq!(kind_of_app("FreshRSS"), Some("freshrss"));
    }

    #[test]
    fn apps_are_kept_by_their_listed_name_and_shown_in_place_of_the_port() {
        use ghostship_proto::apps::PortApp;
        let mut db = db();
        let mac = "02:00:00:00:00:01";
        let app = |port: u16, app: &str| PortApp {
            port,
            app: app.into(),
        };
        let mut said = report(vec![(mac, vec![22, 8080])]);
        said.found[0].apps = vec![
            app(8080, "qBittorrent"),
            app(9000, "Portainer"),
            // Not in the list, or not on that port.
            app(9000, "<b>mine</b>"),
            app(81, "Portainer"),
        ];
        // Without the host's `identify`, nothing is kept.
        let (id, key) = machine(&mut db, "devices,services", &[mac]);
        assert!(record(&db, &id, &key, &said, 100).unwrap());
        assert_eq!(answers(&db, mac, 300).unwrap()[1].name, "web (8080)");
        let (id, key) = machine(&mut db, "devices,services,identify", &[mac]);
        assert!(record(&db, &id, &key, &said, 100).unwrap());
        let shown = answers(&db, mac, 300).unwrap();
        let names: Vec<_> = shown.iter().map(|one| (one.port, one.name)).collect();
        assert_eq!(
            names,
            [(22, "SSH"), (8080, "qBittorrent"), (9000, "Portainer")]
        );
        assert!(!shown[0].recognised && shown[1].recognised && shown[2].recognised);
        assert_eq!((shown[1].kind, shown[2].kind), (Some("qbittorrent"), None));
        assert_eq!(all(&db, 300).unwrap()[mac], shown);
        // Another app on the same port takes the name over.
        said.found[0].apps = vec![app(8080, "SABnzbd")];
        assert!(record(&db, &id, &key, &said, 200).unwrap());
        assert_eq!(answers(&db, mac, 300).unwrap()[1].name, "SABnzbd");
        // A week later it is forgotten; so is all of it without `identify`.
        assert!(
            answers(&db, mac, 200 + FORGET_SECONDS + 1)
                .unwrap()
                .is_empty()
        );
        forget_identified(&db, &id).unwrap();
        assert_eq!(answers(&db, mac, 300).unwrap()[1].name, "web (8080)");
        assert_eq!(answers(&db, mac, 300).unwrap().len(), 2);
    }

    #[test]
    fn every_app_offered_as_a_connection_has_an_integration() {
        let mut offered = 0;
        for port in apps::ports() {
            for name in apps::names(port) {
                if let Some(kind) = kind_of_app(name) {
                    assert!(crate::integrations::built_in(kind).is_some(), "{kind}");
                    offered += 1;
                }
            }
        }
        assert!(offered >= 25);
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
    #[test]
    fn a_certificate_is_in_one_of_four_steps() {
        let now = 1_800_000_000;
        for (left, step) in [
            (60 * DAY, 0),
            (21 * DAY + 1, 0),
            (21 * DAY, 1),
            (7 * DAY + 1, 1),
            (7 * DAY, 2),
            (1, 2),
            (0, 3),
            (-DAY, 3),
        ] {
            assert_eq!(cert_stage(now + left, now), step, "{left}");
        }
        assert_eq!(day_text(1_988_150_400), "2033-01-01");
    }

    /// A report at `at` saying every device in `macs` shows `cert` on 443.
    fn certified(macs: &[&str], cert: PortCert, at: i64) -> ServicesReport {
        let mut said = report(macs.iter().map(|mac| (*mac, vec![443])).collect());
        said.checked_at = at;
        for answered in &mut said.found {
            answered.certs = vec![cert.clone()];
        }
        said
    }

    fn cert_ending(ends: i64) -> PortCert {
        PortCert {
            port: 443,
            subject: "nas.example.test".into(),
            issuer: "Made Up CA".into(),
            not_after: ends,
        }
    }

    #[test]
    fn a_known_devices_certificate_alerts_once_for_each_step_and_starts_over_when_renewed() {
        let mut db = db();
        let known = "02:00:00:00:00:01";
        let stranger = "02:00:00:00:00:02";
        let (id, key) = machine(&mut db, "devices,services", &[known, stranger]);
        db.execute(
            "UPDATE network_devices SET known = 1 WHERE mac = ?1",
            [known],
        )
        .unwrap();
        let start = 1_800_000_000;
        let said = |ends: i64, at: i64| certified(&[known, stranger], cert_ending(ends), at);
        // Far away: kept and shown, no alert.
        record(&db, &id, &key, &said(start + 90 * DAY, start), start).unwrap();
        assert!(alerts(&db, "device_certificate").is_empty());
        let shown = certs(&db, known, start).unwrap();
        assert_eq!(shown.len(), 1);
        assert_eq!(
            (
                shown[0].port,
                shown[0].subject.as_str(),
                shown[0].issuer.as_str()
            ),
            (443, "nas.example.test", "Made Up CA")
        );
        // Three weeks: one alert, for the known device only; again, no more.
        let at = start + DAY;
        record(&db, &id, &key, &said(start + 20 * DAY, at), at).unwrap();
        let first = alerts(&db, "device_certificate");
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            first[0].contains(known)
                && first[0].contains("nas.example.test")
                && first[0].contains("19 days"),
            "{}",
            first[0]
        );
        record(&db, &id, &key, &said(start + 20 * DAY, at + 60), at + 60).unwrap();
        assert_eq!(alerts(&db, "device_certificate").len(), 1);
        // A week, then ended: one more each.
        let at = start + 15 * DAY;
        record(&db, &id, &key, &said(start + 20 * DAY, at), at).unwrap();
        assert_eq!(alerts(&db, "device_certificate").len(), 2);
        let at = start + 21 * DAY;
        record(&db, &id, &key, &said(start + 20 * DAY, at), at).unwrap();
        let all = alerts(&db, "device_certificate");
        assert_eq!(all.len(), 3);
        assert!(all[2].contains("has ended"), "{}", all[2]);
        // Renewed: nothing, and the next approach alerts again.
        let at = start + 22 * DAY;
        record(&db, &id, &key, &said(start + 400 * DAY, at), at).unwrap();
        assert_eq!(alerts(&db, "device_certificate").len(), 3);
        let at = start + 390 * DAY;
        record(&db, &id, &key, &said(start + 400 * DAY, at), at).unwrap();
        assert_eq!(alerts(&db, "device_certificate").len(), 4);
    }

    #[test]
    fn a_device_that_is_not_known_keeps_its_step_until_it_is() {
        let mut db = db();
        let mac = "02:00:00:00:00:02";
        let (id, key) = machine(&mut db, "devices,services", &[mac]);
        let start = 1_800_000_000;
        let ending = start + 5 * DAY;
        record(
            &db,
            &id,
            &key,
            &certified(&[mac], cert_ending(ending), start),
            start,
        )
        .unwrap();
        assert!(alerts(&db, "device_certificate").is_empty());
        db.execute("UPDATE network_devices SET known = 1 WHERE mac = ?1", [mac])
            .unwrap();
        let at = start + 60;
        record(
            &db,
            &id,
            &key,
            &certified(&[mac], cert_ending(ending), at),
            at,
        )
        .unwrap();
        assert_eq!(alerts(&db, "device_certificate").len(), 1);
    }

    #[test]
    fn a_certificate_from_another_port_or_with_nonsense_is_not_kept() {
        let mut db = db();
        let mac = "02:00:00:00:00:01";
        let (id, key) = machine(&mut db, "devices,services", &[mac]);
        let start = 1_800_000_000;
        let mut said = report(vec![(mac, vec![22, 443, 8443])]);
        said.checked_at = start;
        said.found[0].certs = vec![
            // Not a port a certificate is read from.
            PortCert {
                port: 22,
                ..cert_ending(start + DAY)
            },
            // No name, and an end that can't be real.
            PortCert {
                subject: " ".into(),
                ..cert_ending(start + DAY)
            },
            PortCert {
                port: 8443,
                ..cert_ending(0)
            },
        ];
        record(&db, &id, &key, &said, start).unwrap();
        assert!(certs(&db, mac, start).unwrap().is_empty());
        // An old certificate isn't shown after a week without a check.
        said.found[0].certs = vec![cert_ending(start + 300 * DAY)];
        record(&db, &id, &key, &said, start).unwrap();
        assert_eq!(certs(&db, mac, start).unwrap().len(), 1);
        assert!(
            certs(&db, mac, start + FORGET_SECONDS + 1)
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn only_telnet_and_a_recognised_docker_api_are_exposed() {
        assert!(
            exposure(5900, true, true)
                .unwrap()
                .contains("without a password")
        );
        assert_eq!(exposure(5900, true, false), None);
        assert_eq!(exposure(5900, false, true), None);
        assert!(exposure(23, false, false).unwrap().contains("telnet"));
        assert!(exposure(2375, true, false).unwrap().contains("Docker"));
        // An open port alone says nothing about what answers on it.
        assert_eq!(exposure(2375, false, false), None);
        assert_eq!(exposure(22, true, false), None);
        assert_eq!(exposure(8096, true, false), None);
        let said = exposure_words(
            "02:00:00:00:00:01",
            exposure(2375, true, false).unwrap(),
            2375,
        );
        assert!(
            said.len() <= 190 && said.ends_with("See Network settings."),
            "{said}"
        );
    }

    #[test]
    fn telnet_alerts_for_any_device_once_even_on_the_first_check() {
        let mut db = db();
        let (a, b) = ("02:00:00:00:00:01", "02:00:00:00:00:02");
        let (id, key) = machine(&mut db, "devices,services", &[a, b]);
        // Neither device is marked known, and this is the machine's first check.
        record(
            &db,
            &id,
            &key,
            &report(vec![(a, vec![22, 23]), (b, vec![22])]),
            100,
        )
        .unwrap();
        let said = alerts(&db, "device_exposed");
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains(a) && said[0].contains("telnet"),
            "{}",
            said[0]
        );
        // The same port again doesn't; another device's new telnet does.
        record(
            &db,
            &id,
            &key,
            &report(vec![(a, vec![22, 23]), (b, vec![22, 23])]),
            200,
        )
        .unwrap();
        assert_eq!(alerts(&db, "device_exposed").len(), 2);
        record(
            &db,
            &id,
            &key,
            &report(vec![(a, vec![22, 23]), (b, vec![22, 23])]),
            300,
        )
        .unwrap();
        assert_eq!(alerts(&db, "device_exposed").len(), 2);
    }

    #[test]
    fn a_docker_api_alerts_only_when_it_answered_as_one_and_from_the_first_time_it_did() {
        let mut db = db();
        let mac = "02:00:00:00:00:01";
        // Without `identify` the open port alone is never called a Docker API.
        let (plain, plain_key) = machine(&mut db, "devices,services", &[mac]);
        let mut said = report(vec![(mac, vec![2375])]);
        said.found[0].identified = vec![2375];
        record(&db, &plain, &plain_key, &said, 100).unwrap();
        assert!(alerts(&db, "device_exposed").is_empty());
        // A machine that allows `identify` and heard it answer: one alert, then no more.
        let (id, key) = machine(&mut db, "devices,services,identify", &[mac]);
        record(&db, &id, &key, &said, 200).unwrap();
        let first = alerts(&db, "device_exposed");
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            first[0].contains("Docker") && first[0].contains("2375"),
            "{}",
            first[0]
        );
        record(&db, &id, &key, &said, 300).unwrap();
        assert_eq!(alerts(&db, "device_exposed").len(), 1);
    }

    #[test]
    fn many_exposed_devices_are_one_summary() {
        let mut db = db();
        let macs: Vec<String> = (1..=8).map(|n| format!("02:00:00:00:00:{n:02x}")).collect();
        let refs: Vec<&str> = macs.iter().map(String::as_str).collect();
        let (id, key) = machine(&mut db, "devices,services", &refs);
        record(
            &db,
            &id,
            &key,
            &report(refs.iter().map(|mac| (*mac, vec![23])).collect()),
            100,
        )
        .unwrap();
        let said = alerts(&db, "device_exposed");
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("8 devices"), "{}", said[0]);
    }
}
