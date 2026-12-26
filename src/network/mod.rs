//! The devices on the home network (step 44, network map). Routers and
//! controllers are app connections whose integration makes device records
//! ([`crate::integrations::devices`]); every few minutes Bottleship asks each
//! one and keeps one row per hardware address, merged across sources.
//!
//! Device names and addresses are household members' data: only admins see
//! them, and only the newest sighting from each source is kept.

pub mod counters;
pub mod diagram;
pub mod history;
pub mod layout;
pub mod live;
pub mod lldp;
pub mod map;
pub mod oui;
pub mod own;
pub mod past;
pub mod ports;
pub mod racks;
pub mod recog;
pub mod scans;
pub mod share;
pub mod speeds;
pub mod switches;
pub mod tags;
pub mod usage;
pub mod vms;
pub mod watched;
pub mod words;

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use crate::auth::WidgetSealer;
use crate::connections::Connections;
use crate::db::Db;
use crate::events::{self, EventKind};
use crate::integrations::devices::{Device, NameFrom};
use crate::widgets::Problem;

/// How often each source is asked.
pub const EVERY: Duration = Duration::from_secs(300);
/// How long after start the first look waits (the server settles first).
const FIRST_LOOK: Duration = Duration::from_secs(30);
/// The most devices kept in all. Past it, new ones aren't added.
pub const MAX_KEPT: i64 = 4000;
/// More new devices than this in one look make one alert, not one each.
const ALERTS_PER_LOOK: usize = 5;
/// The most new-device alerts one source sends in an hour.
const ALERTS_PER_HOUR: i64 = 10;
/// Sightings older than this are dropped, and so are devices nobody named,
/// placed or marked known that haven't been seen for this long.
pub const FORGET_AFTER: i64 = 30 * 24 * 3600;
/// How much newer a source's old sighting must be to count as a new one.
const SIGHTING_SLACK: i64 = 600;

/// What one look at a source found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Looked {
    /// Devices seen for the first time (none on a source's first look).
    pub new: Vec<String>,
    /// Devices left out because the list is full.
    pub left_out: usize,
}

/// The words an alert about a new device says: its name, hardware address
/// and addresses, as the source reported them.
fn new_device_words(device: &Device) -> String {
    let ips: Vec<String> = device.ips.iter().map(ToString::to_string).collect();
    let mut words = match &device.name {
        Some(name) => [name.as_str(), " (", &device.mac, ")"].concat(),
        None => device.mac.clone(),
    };
    if !ips.is_empty() {
        words.push_str(" at ");
        words.push_str(&ips.join(", "));
    }
    words
}

/// What changed about a known device since this source last said (f153): a
/// name or a maker it gave before and now gives differently. Gaining or
/// losing one isn't a change (sources often leave them out).
fn change_words(device: &Device, name: Option<String>, maker: Option<String>) -> Vec<String> {
    let cut = |text: &str| text.chars().take(60).collect::<String>();
    let mut said = Vec::new();
    if let (Some(before), Some(now)) = (name.as_deref(), device.name.as_deref())
        && !before.eq_ignore_ascii_case(now)
    {
        said.push(
            [
                "A known device (",
                &device.mac,
                ") is now called ",
                &cut(now),
                ", not ",
                &cut(before),
            ]
            .concat(),
        );
    }
    if let (Some(before), Some(now)) = (maker.as_deref(), device.maker.as_deref())
        && !before.eq_ignore_ascii_case(now)
    {
        said.push(
            [
                "A known device (",
                &device.mac,
                ") now says it is made by ",
                &cut(now),
                ", not ",
                &cut(before),
            ]
            .concat(),
        );
    }
    said
}

/// Keeps what `connection` says is on the network, as of `now`, inside one
/// transaction. New devices are alerted (step 38), except on the source's
/// first look.
pub fn record(
    db: &mut Connection,
    source: &str,
    devices: &[Device],
    now: i64,
) -> rusqlite::Result<Looked> {
    let tx = db.transaction()?;
    let first_look = tx
        .query_row(
            "SELECT 1 FROM network_sources WHERE source = ?1 AND first_look IS NOT NULL",
            [source],
            |_| Ok(()),
        )
        .optional()?
        .is_none();
    // Old sightings go, then devices nobody cares about that left long ago
    // (review, 2026-11-19: a full list would hide new devices).
    let stale = now - FORGET_AFTER;
    tx.execute("DELETE FROM network_seen WHERE seen < ?1", [stale])?;
    tx.execute(
        "DELETE FROM network_devices
          WHERE known = 0 AND name IS NULL AND place IS NULL AND notes IS NULL AND last_seen < ?1
            AND mac NOT IN (SELECT mac FROM network_seen)
            AND mac NOT IN (SELECT a FROM network_links UNION SELECT b FROM network_links)
            AND mac NOT IN (SELECT mac FROM network_tag_members)",
        [stale],
    )?;
    let mut kept: i64 =
        tx.query_row("SELECT COUNT(*) FROM network_devices", [], |row| row.get(0))?;
    let full_before = kept >= MAX_KEPT;
    let mut looked = Looked::default();
    let mut new_devices: Vec<&Device> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    for device in devices {
        // Whether it is on the list, and whether the admin marked it known.
        let listed: Option<bool> = tx
            .query_row(
                "SELECT known FROM network_devices WHERE mac = ?1",
                [&device.mac],
                |row| Ok(row.get::<_, i64>(0)? == 1),
            )
            .optional()?;
        let known = listed.is_some();
        if listed == Some(true) {
            // What this source said last time, before it is replaced.
            let before: Option<(Option<String>, Option<String>)> = tx
                .query_row(
                    "SELECT name, maker FROM network_seen WHERE mac = ?1 AND source = ?2",
                    (&device.mac, source),
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((name, maker)) = before {
                changed.extend(change_words(device, name, maker));
            }
        }
        // When the source says it was there, if it says at all.
        let sighted = device.seen_ago.map(|ago| now.saturating_sub(ago));
        if known {
            // With no sighting (a lease outlives the device's stay) it keeps
            // what it had. An old sighting only re-arms the "not seen" alert
            // when it is clearly newer: the source counts in whole seconds,
            // so the same one moves a little between looks.
            if let Some(sighted) = sighted {
                tx.execute(
                    "UPDATE network_devices
                        SET gone_alerted = CASE WHEN ?3 OR ?2 > last_seen + ?4 THEN 0 ELSE gone_alerted END,
                            last_seen = MAX(last_seen, ?2)
                      WHERE mac = ?1",
                    (&device.mac, sighted, device.seen_ago == Some(0), SIGHTING_SLACK),
                )?;
            }
        } else if kept >= MAX_KEPT {
            looked.left_out += 1;
            continue;
        } else {
            tx.execute(
                "INSERT INTO network_devices (mac, first_seen, last_seen) VALUES (?1, ?2, ?3)",
                (&device.mac, now, sighted.unwrap_or(now)),
            )?;
            kept += 1;
            if !first_look {
                looked.new.push(device.mac.clone());
                new_devices.push(device);
            }
        }
        let ips: Vec<String> = device.ips.iter().map(ToString::to_string).collect();
        tx.execute(
            "INSERT INTO network_seen (mac, source, name, ips, kind, uplink, signal, seen, maker, name_from, now, announced, sighted)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT (mac, source) DO UPDATE SET
                name = excluded.name, ips = excluded.ips, kind = excluded.kind,
                uplink = excluded.uplink, signal = excluded.signal, seen = excluded.seen,
                maker = excluded.maker, name_from = excluded.name_from, now = excluded.now,
                announced = excluded.announced,
                sighted = COALESCE(MAX(excluded.sighted, sighted), excluded.sighted, sighted)",
            (
                &device.mac,
                source,
                &device.name,
                ips.join(" "),
                device.kind.map(|kind| kind.key()),
                &device.uplink,
                device.signal,
                now,
                &device.maker,
                device.name_from.map(NameFrom::key),
                device.now.to_stored(),
                (!device.announced.is_empty()).then(|| device.announced.join(",")),
                sighted,
            ),
        )?;
    }
    // An empty answer (a controller just restarted) isn't a first look: the
    // household would all be "new" on the next one.
    let looked_at = (!devices.is_empty()).then_some(now);
    tx.execute(
        "INSERT INTO network_sources (source, first_look, last_look, problem)
         VALUES (?1, ?2, ?3, NULL)
         ON CONFLICT (source) DO UPDATE SET
            first_look = COALESCE(first_look, excluded.first_look),
            last_look = excluded.last_look, problem = NULL",
        (source, looked_at, now),
    )?;
    let mut words: Vec<(EventKind, String)> = if new_devices.len() > ALERTS_PER_LOOK {
        vec![(
            EventKind::DeviceNew,
            format!(
                "{} new devices joined the network at once. See Network settings.",
                new_devices.len()
            ),
        )]
    } else {
        new_devices
            .into_iter()
            .map(|device| (EventKind::DeviceNew, new_device_words(device)))
            .collect()
    };
    if looked.left_out > 0 && !full_before {
        words.push((
            EventKind::DeviceNew,
            format!(
                "The device list is full ({MAX_KEPT} devices), so new devices aren't added or alerted. Forget some on Network settings."
            ),
        ));
    }
    if changed.len() > ALERTS_PER_LOOK {
        words.push((
            EventKind::DeviceChanged,
            format!(
                "{} known devices changed their name or maker at once. See Network settings.",
                changed.len()
            ),
        ));
    } else {
        words.extend(
            changed
                .into_iter()
                .map(|said| (EventKind::DeviceChanged, said)),
        );
    }
    // At most ALERTS_PER_HOUR from one source in an hour.
    let (hour, sent): (i64, i64) = tx.query_row(
        "SELECT alert_hour, alerts FROM network_sources WHERE source = ?1",
        [source],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let sent = if now - hour >= 3600 { 0 } else { sent };
    let hour = if sent == 0 { now } else { hour };
    let room = usize::try_from((ALERTS_PER_HOUR - sent).max(0)).unwrap_or(0);
    words.truncate(room);
    // A machine's device alerts also share that machine's hourly allowance
    // with its other alerts (#218), so one taken over can't send 10 of each.
    let machine = source
        .strip_prefix("machine:")
        .map(|id| -> rusqlite::Result<(String, String)> {
            Ok((id.to_string(), crate::machines::name_of(&tx, id)?))
        })
        .transpose()?;
    for (kind, subject) in &words {
        match &machine {
            Some((id, name)) => {
                crate::machines::conditions::alert(&tx, id, name, *kind, subject, now)?;
            }
            None => events::record(&tx, *kind, subject, now)?,
        }
    }
    let sent = sent + i64::try_from(words.len()).unwrap_or(ALERTS_PER_HOUR);
    tx.execute(
        "UPDATE network_sources SET alert_hour = ?2, alerts = ?3 WHERE source = ?1",
        (source, hour, sent),
    )?;
    tx.commit()?;
    Ok(looked)
}

/// Notes why a look at `connection` failed (the page says so). A source that
/// never answered keeps no first look, so its first good look is still quiet.
pub fn record_problem(
    db: &Connection,
    source: &str,
    problem: &Problem,
    now: i64,
) -> rusqlite::Result<()> {
    let stored: String = problem.to_stored().chars().take(200).collect();
    db.execute(
        "INSERT INTO network_sources (source, first_look, last_look, problem)
         VALUES (?1, NULL, ?2, ?3)
         ON CONFLICT (source) DO UPDATE SET last_look = excluded.last_look, problem = excluded.problem",
        (source, now, stored),
    )?;
    Ok(())
}

/// The most characters in an admin's name for a device, and in a place.
pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_PLACE_CHARS: usize = 40;
/// The activity log's subject for changes on the Network page.
pub const LOG_SUBJECT: &str = "network";

/// One device as the Network page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub mac: String,
    /// The admin's name for it, if they gave one.
    pub name: Option<String>,
    /// What its sources call it: a router's, a controller's or Pi-hole's
    /// own record first, then a name a machine heard over multicast DNS,
    /// then a reverse name (step 52), the newest first within each.
    pub reported: Option<String>,
    /// Where `reported` came from.
    pub reported_by: Option<NameSource>,
    /// When it is a container on a Ghostship machine (see `reported_by`):
    /// that machine's id and the container's name, for a link to its page.
    pub container: Option<(String, String)>,
    pub place: Option<String>,
    pub known: bool,
    pub first_seen: i64,
    pub last_seen: i64,
    /// Every address its sources gave, without repeats.
    pub ips: Vec<String>,
    pub kind: Option<crate::integrations::devices::Kind>,
    pub uplink: Option<String>,
    pub signal: Option<i32>,
    /// Who made it, as the first source that names one says, else the
    /// IEEE's list (step 52). Never for a private hardware address.
    pub maker: Option<String>,
    /// Where `maker` came from: a source's name, or `None` for the list.
    pub maker_by: Option<String>,
    /// What it says it is over multicast DNS (kinds words), from the
    /// newest source that says.
    pub announced: Vec<String>,
    /// The app connections that see it, by name.
    pub sources: Vec<String>,
    /// How it is doing now, from the newest report of each source that
    /// says (Network plan, part 2).
    pub now: crate::integrations::devices::Now,
}

/// Where a device's reported name came from: a source's own record, or
/// what a machine's Ghostship found (with the machine's name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameSource {
    Source(String),
    /// A container at that address on a machine (its name): Ghostship
    /// knows the containers it runs (step 52).
    Container(String),
    Mdns(String),
    Ptr(String),
}

impl NameSource {
    fn new(source: String, from: Option<NameFrom>) -> Self {
        match from {
            None => Self::Source(source),
            Some(NameFrom::Mdns) => Self::Mdns(source),
            Some(NameFrom::Ptr) => Self::Ptr(source),
        }
    }

    /// Lower first: the order names are chosen in.
    fn rank(&self) -> u8 {
        match self {
            Self::Source(_) => 0,
            Self::Container(_) => 1,
            Self::Mdns(_) => 2,
            Self::Ptr(_) => 3,
        }
    }
}

impl Listed {
    /// What the page calls it: the admin's name, else the reported one.
    pub fn shown_name(&self) -> Option<&str> {
        self.name.as_deref().or(self.reported.as_deref())
    }

    /// Whether its hardware address is a private (made-up) one, as phones
    /// use: it names no maker.
    pub fn private_address(&self) -> bool {
        oui::private(&self.mac)
    }
}

/// What a device hangs off, from what its sources say, newest first. A
/// router that says "under me" only knows that it gave the device its
/// address or routes for it; a switch or an access point knows where the
/// device is plugged in or joined. So a router is only the answer when no
/// source names anything else, whichever answered last: the device never
/// moves back and forth with the order of the looks (#590).
fn settled_uplink(
    said: Vec<String>,
    routers: &std::collections::HashSet<String>,
) -> Option<String> {
    let closer = said.iter().position(|uplink| !routers.contains(uplink));
    let at = closer.unwrap_or(0);
    said.into_iter().nth(at)
}

fn kind_from_key(key: &str) -> Option<crate::integrations::devices::Kind> {
    use crate::integrations::devices::Kind;
    [
        Kind::Router,
        Kind::Switch,
        Kind::AccessPoint,
        Kind::Wired,
        Kind::Wireless,
    ]
    .into_iter()
    .find(|kind| kind.key() == key)
}

type SeenRow = (
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<i32>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Every device, newest first; `only` limits it to one hardware address.
pub fn list(db: &Connection, only: Option<&str>) -> rusqlite::Result<Vec<Listed>> {
    let mut found: Vec<Listed> = db
        .prepare(
            "SELECT mac, name, place, known, first_seen, last_seen FROM network_devices
              WHERE ?1 IS NULL OR mac = ?1
              ORDER BY known, last_seen DESC, mac",
        )?
        .query_map([only], |row| {
            Ok(Listed {
                mac: row.get(0)?,
                name: row.get(1)?,
                reported: None,
                reported_by: None,
                container: None,
                place: row.get(2)?,
                known: row.get::<_, i64>(3)? == 1,
                first_seen: row.get(4)?,
                last_seen: row.get(5)?,
                ips: Vec::new(),
                kind: None,
                uplink: None,
                signal: None,
                maker: None,
                maker_by: None,
                announced: Vec::new(),
                sources: Vec::new(),
                now: Default::default(),
            })
        })?
        .collect::<Result<_, _>>()?;
    let seen: Vec<SeenRow> = db
        .prepare(
            "SELECT s.mac, s.name, s.ips, s.kind, s.uplink, s.signal, c.name, s.maker, s.name_from, s.now, s.announced
               FROM network_seen s
               JOIN (SELECT 'connection:' || id AS source, name FROM app_connections
                     UNION ALL SELECT 'machine:' || id, name FROM machines) c
                 ON c.source = s.source
              WHERE ?1 IS NULL OR s.mac = ?1
              ORDER BY s.seen DESC",
        )?
        .query_map([only], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    let at: std::collections::HashMap<String, usize> = found
        .iter()
        .enumerate()
        .map(|(index, device)| (device.mac.clone(), index))
        .collect();
    // What each device is said to hang off, newest first, and which devices
    // any source calls a router (also those not listed here).
    let mut uplinks: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let routers: std::collections::HashSet<String> = db
        .prepare("SELECT DISTINCT mac FROM network_seen WHERE kind = ?1")?
        .query_map([crate::integrations::devices::Kind::Router.key()], |row| {
            row.get(0)
        })?
        .collect::<Result<_, _>>()?;
    for (mac, name, ips, kind, uplink, signal, source, maker, name_from, now, announced) in seen {
        let Some(device) = at.get(&mac).and_then(|index| found.get_mut(*index)) else {
            continue;
        };
        if let Some(name) = name {
            let by = NameSource::new(
                source.clone(),
                name_from.as_deref().and_then(NameFrom::from_key),
            );
            // Rows come newest first: a later one wins only by a better source.
            if device
                .reported_by
                .as_ref()
                .is_none_or(|known| by.rank() < known.rank())
            {
                device.reported = Some(name);
                device.reported_by = Some(by);
            }
        }
        for ip in ips.split_whitespace() {
            if !device.ips.iter().any(|known| known == ip) {
                device.ips.push(ip.to_string());
            }
        }
        device.kind = device.kind.or(kind.as_deref().and_then(kind_from_key));
        if let Some(uplink) = uplink {
            uplinks.entry(mac).or_default().push(uplink);
        }
        device.signal = device.signal.or(signal);
        // Rows come newest first: the newest source that says anything
        // gives all of it, never parts mixed with an older one's (review).
        if device.now == crate::integrations::devices::Now::default()
            && let Some(now) = now
        {
            device.now = crate::integrations::devices::Now::from_stored(&now);
        }
        if device.maker.is_none()
            && let Some(maker) = maker
        {
            device.maker = Some(maker);
            device.maker_by = Some(source.clone());
        }
        // Newest first: the newest source that says what it is gives it,
        // and only known words count.
        if device.announced.is_empty()
            && let Some(announced) = announced
        {
            let words: Vec<&str> = announced.split(',').collect();
            device.announced = ghostship_proto::kinds::clean_kinds(&words);
        }
        if !device.sources.contains(&source) {
            device.sources.push(source);
        }
    }
    for device in &mut found {
        device.uplink = settled_uplink(uplinks.remove(&device.mac).unwrap_or_default(), &routers);
    }
    name_containers(db, &mut found)?;
    for device in &mut found {
        // A private address has no maker, whatever a source says.
        if device.private_address() {
            device.maker = None;
            device.maker_by = None;
        } else if device.maker.is_none() {
            device.maker = oui::maker(&device.mac).map(str::to_string);
        }
    }
    lift_gear_seen(&mut found);
    Ok(found)
}

/// A router, switch or access point that a source never lists itself is
/// still plainly up when a device behind it was seen: the traffic had to go
/// through it. So gear is seen as recently as the newest device that connects
/// through it, however many hops down. Without this the Network page said
/// "0 of 5 gear online" beside twelve devices online.
fn lift_gear_seen(found: &mut [Listed]) {
    use crate::integrations::devices::Kind;
    let seen: Vec<(usize, i64)> = found
        .iter()
        .enumerate()
        .map(|(index, device)| (index, device.last_seen))
        .collect();
    for (index, last_seen) in seen {
        let mut at = index;
        // Eight hops is deeper than any home network; it also ends a loop.
        for _ in 0..8 {
            let Some(uplink) = found[at].uplink.clone() else {
                break;
            };
            let Some(parent) = found.iter().position(|other| other.mac == uplink) else {
                break;
            };
            if !matches!(
                found[parent].kind,
                Some(Kind::Router | Kind::Switch | Kind::AccessPoint)
            ) {
                break;
            }
            if found[parent].last_seen < last_seen {
                found[parent].last_seen = last_seen;
            }
            at = parent;
        }
    }
}

/// The network drivers that give a container its own address on the home
/// network, so it can turn up on the map. Bridge addresses (172.17.0.2 and
/// the like) are inside one machine and repeat on every machine: never used.
const HOME_NETWORK_DRIVERS: [&str; 2] = ["macvlan", "ipvlan"];

/// Names devices that are containers on a machine (step 52): an address a
/// container has on a macvlan or ipvlan network, from the machine's last
/// container list. It beats multicast DNS and reverse names, not a router's
/// or Pi-hole's own record. An address two containers claim names neither.
fn name_containers(db: &Connection, found: &mut [Listed]) -> rusqlite::Result<()> {
    use ghostship_proto::inventory::{ContainerDetail, NetworkDetail};
    use std::collections::HashMap;
    use std::net::IpAddr;
    let rows: Vec<(String, String, String, String)> = db
        .prepare(
            "SELECT m.name, i.containers, i.networks, m.id FROM machine_inventory i
               JOIN machines m ON m.id = i.machine",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<_, _>>()?;
    // None: more than one container has the address. The claim is the
    // container's name, its machine's name and its machine's id.
    let mut at: HashMap<IpAddr, Option<(String, String, String)>> = HashMap::new();
    for (machine, containers, networks, machine_id) in rows {
        let containers: Vec<ContainerDetail> =
            serde_json::from_str(&containers).unwrap_or_default();
        let networks: Vec<NetworkDetail> = serde_json::from_str(&networks).unwrap_or_default();
        let home: Vec<&str> = networks
            .iter()
            .filter(|network| HOME_NETWORK_DRIVERS.contains(&network.driver.as_str()))
            .map(|network| network.name.as_str())
            .collect();
        for container in &containers {
            let Some(name) = container_name(&container.name) else {
                continue;
            };
            for network in container
                .networks
                .iter()
                .filter(|network| home.contains(&network.name.as_str()))
            {
                for ip in [&network.ipv4, &network.ipv6].into_iter().flatten() {
                    let Ok(ip) = ip.parse::<IpAddr>() else {
                        continue;
                    };
                    let claim = (name.clone(), machine.clone(), machine_id.clone());
                    at.entry(ip)
                        .and_modify(|known| {
                            if known.as_ref() != Some(&claim) {
                                *known = None;
                            }
                        })
                        .or_insert(Some(claim));
                }
            }
        }
    }
    if at.is_empty() {
        return Ok(());
    }
    for device in found.iter_mut() {
        let by_container = NameSource::Container(String::new());
        if device
            .reported_by
            .as_ref()
            .is_some_and(|known| known.rank() <= by_container.rank())
        {
            continue;
        }
        let named = device
            .ips
            .iter()
            .filter_map(|ip| ip.parse::<IpAddr>().ok())
            .find_map(|ip| at.get(&ip).cloned().flatten());
        if let Some((name, machine, machine_id)) = named {
            device.container = Some((machine_id, name.clone()));
            device.reported = Some(name);
            device.reported_by = Some(NameSource::Container(machine));
        }
    }
    Ok(())
}

/// A container's name as the map shows it: Docker's and Podman's own rule
/// (a letter or digit, then letters, digits, `_`, `.` or `-`), a leading `/`
/// taken off, at most [`ghostship_proto::MAX_DEVICE_NAME`] characters.
fn container_name(name: &str) -> Option<String> {
    let name = name.strip_prefix('/').unwrap_or(name);
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    (first_ok && rest_ok && name.len() <= ghostship_proto::MAX_DEVICE_NAME)
        .then(|| name.to_string())
}

/// How many days a known device may be away before it is alerted (0: never).
pub fn gone_days(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT gone_days FROM network_settings WHERE id = 1",
        [],
        |row| row.get(0),
    )
}

/// The most days [`gone_days`] may be.
pub const MOST_GONE_DAYS: i64 = 90;

/// Sets [`gone_days`]; `false` (nothing written) outside 0 to
/// [`MOST_GONE_DAYS`].
pub fn set_gone_days(db: &Connection, days: i64) -> rusqlite::Result<bool> {
    if !(0..=MOST_GONE_DAYS).contains(&days) {
        return Ok(false);
    }
    db.execute(
        "UPDATE network_settings SET gone_days = ?1 WHERE id = 1",
        [days],
    )?;
    Ok(true)
}

/// The log's words for a new [`gone_days`].
pub fn gone_days_log(days: i64) -> String {
    format!("Known devices away for {days} days alert (0: never)")
}

/// Alerts each known device not seen for [`gone_days`], once until it is seen
/// again (f153). Only while some source has looked without a problem in the
/// last hour: when nothing can look, every device would seem gone.
pub fn alert_gone(db: &mut Connection, now: i64) -> rusqlite::Result<usize> {
    let tx = db.transaction()?;
    let days = gone_days(&tx)?;
    if days == 0 {
        return Ok(0);
    }
    let looking = tx
        .query_row(
            "SELECT 1 FROM network_sources WHERE problem IS NULL AND last_look >= ?1 LIMIT 1",
            [now - 3600],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !looking {
        return Ok(0);
    }
    let gone: Vec<(String, Option<String>)> = tx
        .prepare(
            "SELECT mac, name FROM network_devices
              WHERE known = 1 AND gone_alerted = 0 AND last_seen < ?1
              ORDER BY last_seen",
        )?
        .query_map([now - days * 86_400], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let away = format!(" hasn't been seen for {days} days");
    let words: Vec<String> = if gone.len() > ALERTS_PER_LOOK {
        vec![format!(
            "{} known devices haven't been seen for {days} days. See Network settings.",
            gone.len()
        )]
    } else {
        gone.iter()
            .map(|(mac, name)| match name {
                Some(name) => ["A known device, ", name, " (", mac, "),", &away].concat(),
                None => ["A known device (", mac, ")", &away].concat(),
            })
            .collect()
    };
    for said in &words {
        events::record(&tx, EventKind::DeviceGone, said, now)?;
    }
    for (mac, _) in &gone {
        tx.execute(
            "UPDATE network_devices SET gone_alerted = 1 WHERE mac = ?1",
            [mac],
        )?;
    }
    tx.commit()?;
    Ok(gone.len())
}

/// Whether the list has reached [`MAX_KEPT`] (the page says so).
pub fn full(db: &Connection) -> rusqlite::Result<bool> {
    let kept: i64 = db.query_row("SELECT COUNT(*) FROM network_devices", [], |row| row.get(0))?;
    Ok(kept >= MAX_KEPT)
}

/// The admin's name for a device, its place, and whether it is known. A
/// name or place too long is refused (`false`); an empty one is cleared.
pub fn save(
    db: &Connection,
    mac: &str,
    name: &str,
    place: &str,
    known: bool,
) -> rusqlite::Result<bool> {
    let clean = |text: &str, most: usize| -> Result<Option<String>, ()> {
        match crate::integrations::devices::plain_name(text) {
            None => Ok(None),
            Some(text) if text.chars().count() > most => Err(()),
            Some(text) => Ok(Some(text)),
        }
    };
    if name.chars().count() > MAX_NAME_CHARS || place.chars().count() > MAX_PLACE_CHARS {
        return Ok(false);
    }
    let (Ok(name), Ok(place)) = (clean(name, MAX_NAME_CHARS), clean(place, MAX_PLACE_CHARS)) else {
        return Ok(false);
    };
    let changed = db.execute(
        "UPDATE network_devices SET name = ?2, place = ?3, known = ?4 WHERE mac = ?1",
        (mac, name, place, i64::from(known)),
    )?;
    Ok(changed == 1)
}

/// Forgets a device: its rows go, and it shows as new if it comes back.
pub fn forget(db: &Connection, mac: &str) -> rusqlite::Result<bool> {
    history::forget_device(db, mac)?;
    Ok(db.execute("DELETE FROM network_devices WHERE mac = ?1", [mac])? == 1)
}

/// One source of devices, as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    /// When it was last asked; `None`: not yet.
    pub last_look: Option<i64>,
    pub problem: Option<Problem>,
}

/// A Ghostship machine, as far as Network needs it: to tell which device
/// it is.
pub struct MachineName {
    pub id: String,
    pub name: String,
    pub hostname: String,
    /// Its own addresses, as its Ghostship last said (#81).
    pub addresses: Vec<String>,
}

/// Every Ghostship machine, to link a device that is one to its Hosts page.
pub fn machine_names(db: &Connection) -> rusqlite::Result<Vec<MachineName>> {
    db.prepare("SELECT id, name, hostname, own_addresses FROM machines")?
        .query_map([], |row| {
            let addresses: String = row.get(3)?;
            Ok(MachineName {
                id: row.get(0)?,
                name: row.get(1)?,
                hostname: row.get(2)?,
                addresses: addresses.lines().map(str::to_string).collect(),
            })
        })?
        .collect()
}

/// Whether a connection to an app of this kind adds devices to the list.
fn lists_devices(integration: &crate::integrations::Integration) -> bool {
    integration.reads.iter().any(|read| read.devices.is_some())
}

/// The apps whose connections add devices to the list, as (key, name) by
/// name: what the hints say to connect, so they can't leave one out or name
/// one that doesn't (#682).
pub fn source_apps(db: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    Ok(crate::integrations::registry::available(db)?
        .into_iter()
        .filter(|item| item.on && lists_devices(&item.integration))
        .map(|item| (item.integration.key, item.integration.name))
        .collect())
}

/// The app connections that give devices, with how their last look went.
/// Connections not yet looked at show too, if their kind makes devices.
pub fn sources(db: &Connection) -> rusqlite::Result<Vec<Source>> {
    let rows: Vec<(String, String, Option<i64>, Option<String>)> = db
        .prepare(
            "SELECT c.name, c.kind, s.last_look, s.problem
               FROM app_connections c LEFT JOIN network_sources s ON s.source = 'connection:' || c.id
              ORDER BY c.name",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut found = Vec::new();
    let machines: Vec<(String, Option<i64>, Option<String>)> = db
        .prepare(
            "SELECT m.name, s.last_look, s.problem
               FROM machines m LEFT JOIN network_sources s ON s.source = 'machine:' || m.id
              WHERE ',' || m.allowed || ',' LIKE '%,devices,%'
              ORDER BY m.name",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (name, last_look, problem) in machines {
        found.push(Source {
            name,
            last_look,
            problem: problem.as_deref().map(Problem::from_stored),
        });
    }
    for (name, kind, last_look, problem) in rows {
        let makes_devices = crate::integrations::registry::find(db, &kind)?
            .is_some_and(|integration| lists_devices(&integration));
        if makes_devices {
            found.push(Source {
                name,
                last_look,
                problem: problem.as_deref().map(Problem::from_stored),
            });
        }
    }
    Ok(found)
}

/// What the activity log says for a change.
pub fn saved_log(mac: &str) -> String {
    ["device ", mac, " named or marked"].concat()
}

pub fn forgot_log(mac: &str) -> String {
    ["device ", mac, " forgotten"].concat()
}

pub fn co_admin_words(co_admin: &str, words: &str) -> String {
    format!("{co_admin} changed the network list: {words}")
}

/// How an app connection is written as a source.
pub fn connection_source(id: i64) -> String {
    ["connection:", &id.to_string()].concat()
}

/// How a Ghostship machine is written as a source.
pub fn machine_source(id: &str) -> String {
    ["machine:", id].concat()
}

/// Asks every source once: each app connection whose integration makes
/// device records.
pub async fn look_once(db: &Db, sealer: &WidgetSealer, now: i64) {
    let connections = Connections::new(db.clone(), sealer.clone());
    let list = match connections.list().await {
        Ok(list) => list,
        Err(error) => {
            crate::web::log_problem(&error);
            return;
        }
    };
    // Whether any source answered, for the history: when none did, nobody
    // is said to have gone away.
    let mut answered = false;
    let mut failed = false;
    for connection in list {
        let kind = connection.kind.clone();
        let integration = match db
            .read(move |db| crate::integrations::registry::find(db, &kind))
            .await
        {
            Ok(Some(integration)) => integration,
            Ok(None) => continue,
            Err(error) => {
                crate::web::log_problem(&error);
                continue;
            }
        };
        if !lists_devices(&integration) {
            continue;
        }
        let id = connection.id;
        let found = match connections.target(id).await {
            Ok(Some((target, Ok(secret)))) => {
                crate::integrations::run_all(&integration, &target, secret.as_deref(), now, None)
                    .await
            }
            Ok(Some((_, Err(())))) => Err(Problem::NoKey),
            Ok(None) => Err(Problem::Unreachable(String::new())),
            Err(error) => {
                crate::web::log_problem(&error);
                continue;
            }
        };
        let source = connection_source(id);
        let saved = match found {
            Ok(mut found) => {
                answered = true;
                // A source that only counts bytes: the rate since the last look.
                counters::settle(counters::Asker::Look, id, &mut found.devices);
                db.call(move |db| record(db, &source, &found.devices, now).map(|_| ()))
                    .await
            }
            Err(problem) => {
                failed = true;
                db.call(move |db| record_problem(db, &source, &problem, now))
                    .await
            }
        };
        if let Err(error) = saved {
            crate::web::log_problem(&error);
        }
    }
    // Ghostship machines record what they see as they report; this looks at
    // every source's result together.
    if let Err(error) = db.call(move |db| alert_gone(db, now).map(|_| ())).await {
        crate::web::log_problem(&error);
    }
    if let Err(error) = db.call(move |db| watched::look(db, now)).await {
        crate::web::log_problem(&error);
    }
    // Only when every source answered: with one down, what only it reports
    // would age out and read as a crowd going away.
    let looked = answered && !failed;
    if let Err(error) = db.call(move |db| history::record(db, now, looked)).await {
        crate::web::log_problem(&error);
    }
}

/// Runs for as long as Bottleship does: shortly after start, then every
/// [`EVERY`].
pub async fn keep_looking(db: Db, sealer: WidgetSealer) {
    tokio::time::sleep(FIRST_LOOK).await;
    loop {
        look_once(&db, &sealer, crate::web::now()).await;
        tokio::time::sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Router', 'openwrt', 'http://192.168.1.1', 1)",
            [],
        )
        .unwrap();
        db
    }

    fn device(mac: &str, name: &str) -> Device {
        Device {
            mac: mac.to_string(),
            name: Some(name.to_string()),
            ips: vec!["192.168.1.9".parse().unwrap()],
            kind: None,
            uplink: None,
            signal: None,
            maker: None,
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Default::default(),
        }
    }

    fn alerts(db: &Connection) -> Vec<String> {
        let mut found = db
            .prepare("SELECT subject FROM event_outbox WHERE kind = 'device_new' ORDER BY id")
            .unwrap();
        found
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn the_first_look_is_quiet_then_each_new_device_is_alerted_once() {
        let mut db = db();
        let home = [
            device("02:00:00:00:00:01", "tv"),
            device("02:00:00:00:00:02", "nas"),
        ];
        let first = record(&mut db, "connection:1", &home, 100).unwrap();
        assert!(first.new.is_empty());
        assert!(alerts(&db).is_empty());
        let mut more = home.to_vec();
        more.push(device("02:00:00:00:00:03", "new-laptop"));
        let second = record(&mut db, "connection:1", &more, 400).unwrap();
        assert_eq!(second.new, vec!["02:00:00:00:00:03"]);
        assert_eq!(
            alerts(&db),
            vec!["new-laptop (02:00:00:00:00:03) at 192.168.1.9"]
        );
        // Seen again: no second alert, and last seen moves on.
        record(&mut db, "connection:1", &more, 700).unwrap();
        assert_eq!(alerts(&db).len(), 1);
        let last: i64 = db
            .query_row(
                "SELECT last_seen FROM network_devices WHERE mac = '02:00:00:00:00:03'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(last, 700);
    }

    #[test]
    fn a_lease_alone_never_says_a_listed_device_was_seen() {
        let mut db = db();
        let here = device("02:00:00:00:00:21", "tablet");
        let mut leased = here.clone();
        leased.seen_ago = None;
        // A read that saw it wins over one that only remembers it.
        let mut both = vec![leased.clone()];
        crate::integrations::devices::merge(&mut both, here.clone());
        assert_eq!(both[0].seen_ago, Some(0));
        record(&mut db, "connection:1", &both, 100).unwrap();
        db.execute("UPDATE network_devices SET known = 1", [])
            .unwrap();
        set_gone_days(&db, 7).unwrap();
        let later = 100 + 40 * 86_400;
        record(
            &mut db,
            "connection:1",
            std::slice::from_ref(&leased),
            later,
        )
        .unwrap();
        let listed = list(&db, None).unwrap();
        assert_eq!(listed[0].last_seen, 100);
        assert_eq!(alert_gone(&mut db, later).unwrap(), 1);
        // The lease still there does not arm the alert again.
        record(&mut db, "connection:1", &[leased], later + 300).unwrap();
        assert_eq!(alert_gone(&mut db, later + 300).unwrap(), 0);
        // Nobody's device that only a lease names is kept, not forgotten and
        // then announced as new.
        let mut spare = device("02:00:00:00:00:22", "");
        spare.name = None;
        spare.seen_ago = None;
        record(&mut db, "connection:1", std::slice::from_ref(&spare), later).unwrap();
        for part in [20, 40, 60, 80, 100] {
            let at = later + FORGET_AFTER * part / 50;
            let looked = record(&mut db, "connection:1", std::slice::from_ref(&spare), at).unwrap();
            assert!(looked.new.is_empty(), "{part}");
        }
    }

    #[test]
    fn a_sighting_from_some_time_ago_counts_from_then() {
        let mut db = db();
        let mut phone = device("02:00:00:00:00:31", "phone");
        record(&mut db, "connection:1", std::slice::from_ref(&phone), 1_000).unwrap();
        db.execute("UPDATE network_devices SET known = 1", [])
            .unwrap();
        set_gone_days(&db, 7).unwrap();
        let later = 1_000 + 20 * 86_400;
        // Its lease says it was last heard ten days ago.
        phone.seen_ago = Some(10 * 86_400);
        record(&mut db, "connection:1", std::slice::from_ref(&phone), later).unwrap();
        assert_eq!(list(&db, None).unwrap()[0].last_seen, later - 10 * 86_400);
        assert_eq!(alert_gone(&mut db, later).unwrap(), 1);
        // The same sighting, a second adrift, does not alert again.
        phone.seen_ago = Some(10 * 86_400 + 299);
        record(&mut db, "connection:1", &[phone], later + 300).unwrap();
        assert_eq!(alert_gone(&mut db, later + 300).unwrap(), 0);
    }

    #[test]
    fn a_router_is_what_a_device_hangs_off_only_when_nothing_closer_is_named() {
        use crate::integrations::devices::Kind as DeviceKind;
        let mut router = device("02:00:00:00:00:20", "attic-router");
        router.kind = Some(DeviceKind::Router);
        let mut switch = device("02:00:00:00:00:21", "hall-switch");
        switch.kind = Some(DeviceKind::Switch);
        // The router gave the television its address; the switch's
        // controller knows which switch it is plugged into.
        let mut by_router = device("02:00:00:00:00:22", "living-room-tv");
        by_router.uplink = Some(router.mac.clone());
        let mut by_switch = by_router.clone();
        by_switch.uplink = Some(switch.mac.clone());
        // A laptop only the router knows.
        let mut laptop = device("02:00:00:00:00:23", "sams-laptop");
        laptop.uplink = Some(router.mac.clone());
        let uplink = |db: &Connection, mac: &str| {
            let listed = list(db, None).unwrap();
            listed.iter().find(|d| d.mac == mac).unwrap().uplink.clone()
        };
        // A second and a third source.
        let fresh = || {
            let db = self::db();
            for name in ["Controller", "Old router"] {
                db.execute(
                    "INSERT INTO app_connections (name, kind, address, created_at) VALUES (?1, 'unifi', 'http://192.168.1.2', 1)",
                    [name],
                )
                .unwrap();
            }
            db
        };
        // The router answers last...
        let mut db = fresh();
        record(
            &mut db,
            "connection:2",
            &[switch.clone(), by_switch.clone()],
            100,
        )
        .unwrap();
        record(
            &mut db,
            "connection:1",
            &[router.clone(), by_router.clone(), laptop.clone()],
            200,
        )
        .unwrap();
        assert_eq!(uplink(&db, &by_router.mac), Some(switch.mac.clone()));
        assert_eq!(uplink(&db, &laptop.mac), Some(router.mac.clone()));
        // ...or first: the same.
        let mut db = fresh();
        record(
            &mut db,
            "connection:1",
            &[router.clone(), by_router.clone(), laptop],
            100,
        )
        .unwrap();
        record(&mut db, "connection:2", &[switch.clone(), by_switch], 200).unwrap();
        assert_eq!(uplink(&db, &by_router.mac), Some(switch.mac.clone()));
        // Asked for alone, the television is still on the switch.
        let alone = list(&db, Some(&by_router.mac)).unwrap();
        assert_eq!(alone[0].uplink, Some(switch.mac));
        // Two routers and nothing else: the newest word.
        let mut other = device("02:00:00:00:00:24", "old-router");
        other.kind = Some(DeviceKind::Router);
        let mut by_other = by_router.clone();
        by_other.uplink = Some(other.mac.clone());
        let mut db = fresh();
        record(&mut db, "connection:1", &[router, by_router.clone()], 100).unwrap();
        record(&mut db, "connection:3", &[other.clone(), by_other], 200).unwrap();
        assert_eq!(uplink(&db, &by_router.mac), Some(other.mac));
    }

    #[test]
    fn gear_is_seen_as_recently_as_the_newest_device_behind_it() {
        use crate::integrations::devices::Kind as DeviceKind;
        let mut db = db();
        let mut switch = device("02:00:00:00:00:10", "main-switch");
        switch.kind = Some(DeviceKind::Switch);
        let mut ap = device("02:00:00:00:00:11", "lounge-ap");
        ap.kind = Some(DeviceKind::AccessPoint);
        ap.uplink = Some(switch.mac.clone());
        record(&mut db, "connection:1", &[switch.clone(), ap.clone()], 100).unwrap();
        // Later only a phone is listed, on the access point: the gear itself
        // is not, but the phone could not be seen without it.
        let mut phone = device("02:00:00:00:00:12", "phone");
        phone.uplink = Some(ap.mac.clone());
        record(&mut db, "connection:1", &[phone], 5_000).unwrap();
        let listed = list(&db, None).unwrap();
        let seen = |mac: &str| listed.iter().find(|d| d.mac == mac).unwrap().last_seen;
        assert_eq!(seen("02:00:00:00:00:12"), 5_000);
        assert_eq!(seen("02:00:00:00:00:11"), 5_000, "the access point");
        assert_eq!(seen("02:00:00:00:00:10"), 5_000, "the switch above it");
        // A device that is not gear is never lifted by what hangs under it.
        let mut printer = device("02:00:00:00:00:13", "printer");
        printer.uplink = Some("02:00:00:00:00:12".to_string());
        record(&mut db, "connection:1", &[printer], 9_000).unwrap();
        let listed = list(&db, None).unwrap();
        let phone = listed
            .iter()
            .find(|d| d.mac == "02:00:00:00:00:12")
            .unwrap();
        assert_eq!(phone.last_seen, 5_000);
    }

    #[test]
    fn a_failed_first_look_shows_and_the_first_good_one_is_still_quiet() {
        let mut db = db();
        record_problem(&db, "connection:1", &Problem::Refused, 50).unwrap();
        let shown = sources(&db).unwrap();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].problem, Some(Problem::Refused));
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:01", "tv")],
            100,
        )
        .unwrap();
        assert!(alerts(&db).is_empty());
        assert_eq!(sources(&db).unwrap()[0].problem, None);
    }

    #[test]
    fn the_admin_names_places_marks_and_forgets() {
        let mut db = db();
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:01", "android-5f2a")],
            100,
        )
        .unwrap();
        assert!(
            save(
                &db,
                "02:00:00:00:00:01",
                " Robin's phone ",
                "Upstairs",
                true
            )
            .unwrap()
        );
        let listed = list(&db, None).unwrap();
        assert_eq!(listed[0].shown_name(), Some("Robin's phone"));
        assert_eq!(listed[0].reported.as_deref(), Some("android-5f2a"));
        assert_eq!(listed[0].sources, vec!["Router"]);
        assert!(listed[0].known);
        assert!(!save(&db, "02:00:00:00:00:01", &"x".repeat(65), "", false).unwrap());
        assert!(save(&db, "02:00:00:00:00:01", "", "", false).unwrap());
        assert_eq!(
            list(&db, None).unwrap()[0].shown_name(),
            Some("android-5f2a")
        );
        assert!(forget(&db, "02:00:00:00:00:01").unwrap());
        assert!(list(&db, None).unwrap().is_empty());
        // Back again: new, and alerted.
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:01", "android-5f2a")],
            400,
        )
        .unwrap();
        assert_eq!(alerts(&db).len(), 1);
    }

    #[test]
    fn a_source_sends_at_most_ten_alerts_an_hour() {
        let mut db = db();
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:ff", "tv")],
            100,
        )
        .unwrap();
        for look in 0..5u32 {
            let five: Vec<Device> = (0..5u32)
                .map(|n| device(&format!("02:00:00:00:{look:02x}:{n:02x}"), "x"))
                .collect();
            record(&mut db, "connection:1", &five, 400 + i64::from(look) * 300).unwrap();
        }
        assert_eq!(alerts(&db).len(), 10);
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:aa:01", "x")],
            400 + 3700,
        )
        .unwrap();
        assert_eq!(alerts(&db).len(), 11);
    }

    #[test]
    fn one_machines_device_alerts_stop_at_its_share_of_the_hour() {
        let mut db = db();
        let (machine, _) = crate::machines::add(&db, "Pi", 1).unwrap().unwrap();
        let source = machine_source(&machine);
        record(&mut db, &source, &[device("02:00:00:00:00:ff", "tv")], 100).unwrap();
        // Made-up devices, 5 a look: the source's own cap is 10 an hour, and
        // the machine's share (10, with its other alerts) is used up first
        // when it has sent others.
        for n in 0..crate::machines::conditions::alerts_per_hour() - 2 {
            crate::machines::conditions::alert(
                &db,
                &machine,
                "Pi",
                crate::events::EventKind::DevicePortNew,
                &format!("port {n}"),
                200,
            )
            .unwrap();
        }
        for look in 0..3u32 {
            let five: Vec<Device> = (0..5u32)
                .map(|n| device(&format!("02:00:00:00:{look:02x}:{n:02x}"), "x"))
                .collect();
            record(&mut db, &source, &five, 400 + i64::from(look) * 300).unwrap();
        }
        // Only the 2 left in the machine's share went out, not 10 more.
        assert_eq!(alerts(&db).len(), 2);
    }

    #[test]
    fn an_empty_first_answer_is_not_the_first_look() {
        let mut db = db();
        record(&mut db, "connection:1", &[], 100).unwrap();
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:01", "tv")],
            400,
        )
        .unwrap();
        assert!(alerts(&db).is_empty());
    }

    #[test]
    fn devices_nobody_named_are_forgotten_after_thirty_days() {
        let mut db = db();
        let both = [
            device("02:00:00:00:00:01", "tv"),
            device("02:00:00:00:00:02", "guest"),
        ];
        record(&mut db, "connection:1", &both, 100).unwrap();
        save(&db, "02:00:00:00:00:01", "TV", "", false).unwrap();
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:03", "x")],
            100 + FORGET_AFTER + 10,
        )
        .unwrap();
        let left: Vec<String> = list(&db, None)
            .unwrap()
            .into_iter()
            .map(|d| d.mac)
            .collect();
        assert!(
            left.contains(&"02:00:00:00:00:01".to_string()),
            "named: kept"
        );
        assert!(
            !left.contains(&"02:00:00:00:00:02".to_string()),
            "unnamed: gone"
        );
    }

    #[test]
    fn many_at_once_make_one_alert() {
        let mut db = db();
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:ff", "tv")],
            100,
        )
        .unwrap();
        let many: Vec<Device> = (0..9)
            .map(|n| device(&format!("02:00:00:00:00:{n:02x}"), "x"))
            .collect();
        record(&mut db, "connection:1", &many, 400).unwrap();
        assert_eq!(
            alerts(&db),
            vec!["9 new devices joined the network at once. See Network settings."]
        );
    }

    #[test]
    fn the_list_stops_growing_at_its_limit() {
        let mut db = db();
        let tx = db.transaction().unwrap();
        for n in 0..MAX_KEPT {
            tx.execute(
                "INSERT INTO network_devices (mac, first_seen, last_seen) VALUES (?1, 1, 1)",
                [format!("02:00:00:{:02x}:{:02x}:00", n >> 8, n & 0xff)],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let looked = record(
            &mut db,
            "connection:1",
            &[device("06:00:00:00:00:01", "one more")],
            5,
        )
        .unwrap();
        assert_eq!(looked.left_out, 1);
        assert!(full(&db).unwrap());
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM network_devices", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, MAX_KEPT);
    }

    #[test]
    fn removing_the_connection_removes_what_it_saw() {
        let mut db = db();
        record(
            &mut db,
            "connection:1",
            &[device("02:00:00:00:00:01", "tv")],
            100,
        )
        .unwrap();
        db.execute("DELETE FROM app_connections WHERE id = 1", [])
            .unwrap();
        let seen: i64 = db
            .query_row("SELECT COUNT(*) FROM network_seen", [], |row| row.get(0))
            .unwrap();
        assert_eq!(seen, 0);
    }
}
