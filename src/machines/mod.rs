//! Machines with Ghostship (step 44a): adding one and its pairing code,
//! pairing, the encrypted channel each Ghostship keeps open, and its readings
//! (f119: every reading 7 days, a daily summary 90 days).
//!
//! The channel is `ghostship_proto`'s Noise handshakes over a WebSocket at
//! `/ghostship/pair` and `/ghostship/connect`. Nothing reaches a Ghostship
//! except through [`Hub::send`]; no plugin, code plugin or token can: there is
//! no capability for it (see `capabilities`).

pub mod alert_rules;
pub mod alert_rules_form;
pub mod asks;
pub mod bulk;
pub mod card;
pub mod conditions;
pub mod consoles;
pub mod drives;
pub mod hostwatch;
pub mod inventory;
pub mod limits;
pub mod links;
pub mod map;
pub mod range;
pub mod reach;
pub mod registries;
pub mod table;
pub mod units;
pub mod update_window;
pub mod updates;
pub mod usage;
pub mod words;

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use ghostship_proto::{
    ActionRequest, AllowedRequest, BottleshipIntro, Container, ContainerAction, ContainerUsage,
    Disk, DiskRate, Drive, FromGhostship, Gpu, KEY_LEN, Keypair, NetworkRate, PairingCode, Ping,
    Stats, Temperature, ToGhostship, UnlockRequest,
};
use rusqlite::{Connection, OptionalExtension};
use tokio::sync::mpsc;

use crate::db::Db;

/// How long a pairing code works.
pub const CODE_MINUTES: i64 = 10;
/// Wrong tries before a code stops working, from everyone.
pub const CODE_TRIES: i64 = 20;
/// Wrong tries at one code from one address (an IPv6 /64), so someone who
/// sees a code's id can't use the code up for everyone (#188).
pub const CODE_TRIES_PER_ADDRESS: usize = 3;
/// Pairing attempts per minute, for the whole Bottleship.
pub const PAIRS_PER_MINUTE: usize = 30;
/// The most machines.
pub const MAX_MACHINES: i64 = 50;
/// Every reading is kept this long, then only the daily summary.
pub const READINGS_DAYS: i64 = 7;
/// Daily summaries are kept this long.
pub const SUMMARY_DAYS: i64 = 90;
/// How long a handshake may take.
const HANDSHAKE_SECONDS: u64 = 15;
/// Bottleship pings this often; a connection silent for twice as long ends.
const PING_SECONDS: u64 = 45;
/// The largest WebSocket message accepted.
pub const MAX_MESSAGE: usize = ghostship_proto::MAX_MESSAGE + 1024;
const DAY: i64 = 24 * 60 * 60;
/// The most allow words or feature words read from one hello (Ghostship's
/// lists grow with the container work, so there is room to spare).
pub const MAX_WORDS: usize = 64;

/// One machine, as the pages show it.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    pub id: String,
    pub name: String,
    pub paired: bool,
    pub hostname: String,
    pub version: String,
    pub os: String,
    pub arch: String,
    pub allowed: Vec<String>,
    pub made_at: i64,
    pub paired_at: Option<i64>,
    pub last_seen: Option<i64>,
    pub containers: Vec<Container>,
    pub containers_at: Option<i64>,
    /// Why Ghostship couldn't read the containers the last time it tried;
    /// `containers` is then the last good list, and old.
    pub containers_problem: Option<String>,
    /// Until when its Ghostship lets Bottleship change what it allows.
    pub unlocked_until: Option<i64>,
    /// This machine tells the owner when Bottleship stops answering (step
    /// 44f).
    pub watcher: bool,
    /// The address the admin gave for reaching this machine's apps (a host
    /// name or number); empty means its own name.
    pub reach: String,
    /// The feature words its Ghostship sent in its last hello (what that
    /// build can do beyond the first version's); empty for an older one.
    pub features: Vec<String>,
}

impl Machine {
    /// Whether the machine allows `action` and its Ghostship can read it
    /// (the C5 actions only go to one that lists `more_actions`).
    pub fn can_act(&self, action: ContainerAction) -> bool {
        self.allowed.iter().any(|word| word == action.allow_word())
            && (!action.is_new()
                || self
                    .features
                    .iter()
                    .any(|feature| feature == ghostship_proto::FEATURE_MORE_ACTIONS))
    }

    /// Whether the machine allows a rename or remove (`word`) and its
    /// Ghostship can read the request.
    pub fn can_change(&self, word: &str) -> bool {
        self.allowed.iter().any(|allowed| allowed == word)
            && self
                .features
                .iter()
                .any(|feature| feature == ghostship_proto::FEATURE_MORE_ACTIONS)
    }
}

/// One stored reading.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub at: i64,
    pub cpu: f64,
    pub memory_used: i64,
    pub memory_total: i64,
    pub load1: f64,
    pub uptime: i64,
    pub disks: Vec<Disk>,
    pub temperatures: Vec<Temperature>,
    pub gpus: Vec<Gpu>,
    /// Drive health from SMART (step 49d-3).
    pub drives: Vec<Drive>,
    pub swap_used: i64,
    pub swap_total: i64,
    /// Bytes a second, per network interface.
    pub network: Vec<NetworkRate>,
    /// Bytes a second, per physical disk.
    pub disk_io: Vec<DiskRate>,
    /// Each running container's use.
    pub container_usage: Vec<ContainerUsage>,
    /// Each core's busy share, in core order.
    pub cpu_cores: Vec<f32>,
    pub fans: Vec<ghostship_proto::Fan>,
    pub batteries: Vec<ghostship_proto::Battery>,
    pub pools: Vec<ghostship_proto::Pool>,
    pub checks: Vec<ghostship_proto::Check>,
    /// Package updates waiting, when the machine says.
    pub updates: Option<ghostship_proto::Updates>,
}

/// One day's summary.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub day: i64,
    pub cpu_avg: f64,
    pub cpu_max: f64,
    /// Shares, 0 to 1.
    pub memory_avg: f64,
    pub disk_max: f64,
    pub temp_max: Option<f64>,
    /// The hottest graphics card that day.
    pub gpu_temp_max: Option<f64>,
}

/// Why a machine couldn't be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddRefused {
    NameMissing,
    NameTooLong,
    TooMany,
}

// ------------------------------------------------------------- the database

fn new_id() -> Result<String, rusqlite::Error> {
    crate::auth::new_token()
        .map(|token| {
            token
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(16)
                .collect()
        })
        .map_err(|_| rusqlite::Error::InvalidQuery)
}

fn new_code() -> Result<PairingCode, rusqlite::Error> {
    let random = crate::auth::random_bytes::<10>().map_err(|_| rusqlite::Error::InvalidQuery)?;
    Ok(PairingCode::from_random(&random))
}

/// A fresh code for a machine, replacing any it had. The code's id part
/// must be unused among waiting codes: tried a few times.
fn issue_code(db: &Connection, machine: &str, now: i64) -> rusqlite::Result<PairingCode> {
    db.execute(
        "DELETE FROM machine_codes WHERE machine_id = ?1 OR expires_at <= ?2",
        (machine, now),
    )?;
    for _ in 0..20 {
        let code = new_code()?;
        let inserted = db.execute(
            "INSERT OR IGNORE INTO machine_codes (code_id, machine_id, psk, expires_at)
             VALUES (?1, ?2, ?3, ?4)",
            (
                code.id(),
                machine,
                code.psk()
                    .map_err(|_| rusqlite::Error::InvalidQuery)?
                    .to_vec(),
                now + CODE_MINUTES * 60,
            ),
        )?;
        if inserted == 1 {
            return Ok(code);
        }
    }
    Err(rusqlite::Error::InvalidQuery)
}

/// Adds a machine waiting to pair, with no maker on record (counted as the
/// Admin's; see [`made_by_owner`]); gives its id and pairing code (shown
/// once).
pub fn add(
    db: &Connection,
    name: &str,
    now: i64,
) -> rusqlite::Result<Result<(String, PairingCode), AddRefused>> {
    add_by(db, name, None, now)
}

/// `bottleship machine-add` (#513): like [`add_by`], for nobody signed in.
pub fn add_from_server_shell(
    db: &Connection,
    name: &str,
    now: i64,
) -> rusqlite::Result<Result<PairingCode, AddRefused>> {
    let made = add_by(db, name, None, now)?;
    if made.is_ok() {
        crate::auth::record_system_change(
            db,
            now,
            crate::auth::Event::SettingChanged,
            words::LOG_SUBJECT,
            ("", name.trim()),
            None,
        )?;
    }
    Ok(made.map(|(_, code)| code))
}

/// Adds a machine waiting to pair, made (and so paired) by this admin;
/// gives its id and pairing code (shown once). Pairing it again later keeps
/// who made it.
pub fn add_by(
    db: &Connection,
    name: &str,
    made_by: Option<crate::auth::AccountId>,
    now: i64,
) -> rusqlite::Result<Result<(String, PairingCode), AddRefused>> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(Err(AddRefused::NameMissing));
    }
    if name.chars().count() > 60 {
        return Ok(Err(AddRefused::NameTooLong));
    }
    let count: i64 = db.query_row("SELECT COUNT(*) FROM machines", [], |row| row.get(0))?;
    if count >= MAX_MACHINES {
        return Ok(Err(AddRefused::TooMany));
    }
    let id = new_id()?;
    db.execute(
        "INSERT INTO machines (id, name, made_at, made_by) VALUES (?1, ?2, ?3, ?4)",
        (&id, name, now, made_by.map(crate::auth::AccountId::get)),
    )?;
    let code = issue_code(db, &id, now)?;
    Ok(Ok((id, code)))
}

/// A new pairing code for a machine (to pair again, say after Bottleship
/// was reinstalled). `None` if there is no such machine.
pub fn new_pairing_code(
    db: &Connection,
    machine: &str,
    now: i64,
) -> rusqlite::Result<Option<PairingCode>> {
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM machines WHERE id = ?1)",
        [machine],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(None);
    }
    issue_code(db, machine, now).map(Some)
}

/// The waiting code with this id: its machine and pre-shared key.
fn waiting_code(
    db: &Connection,
    code_id: &str,
    now: i64,
) -> rusqlite::Result<Option<(String, [u8; 32])>> {
    let found: Option<(String, Vec<u8>)> = db
        .query_row(
            "SELECT machine_id, psk FROM machine_codes
              WHERE code_id = ?1 AND expires_at > ?2 AND tries < ?3",
            (code_id, now, CODE_TRIES),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found.and_then(|(machine, psk)| {
        <[u8; 32]>::try_from(psk.as_slice())
            .ok()
            .map(|psk| (machine, psk))
    }))
}

fn wrong_try(db: &Connection, code_id: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE machine_codes SET tries = tries + 1 WHERE code_id = ?1",
        [code_id],
    )?;
    Ok(())
}

/// Text from a Ghostship, made safe to show: no control characters and no
/// invisible formatting ones (like right-to-left overrides, which could make
/// one container's name look like another's).
/// The most characters of a machine's stored allow list (migration 0167).
pub const MAX_ALLOWED_CHARS: usize = 2000;

/// Words joined with commas, whole words only: one that would not fit is
/// left out with those after it, never cut in two (a cut word could read as
/// another).
pub fn join_words(words: &[String], most: usize) -> String {
    let mut joined = String::new();
    for word in words.iter().filter(|word| !word.is_empty()) {
        let extra = word.chars().count() + usize::from(!joined.is_empty());
        if joined.chars().count() + extra > most {
            break;
        }
        if !joined.is_empty() {
            joined.push(',');
        }
        joined.push_str(word);
    }
    joined
}

fn clean(text: &str, most: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !ghostship_proto::invisible(*c))
        .take(most)
        .collect()
}

/// A log line made safe to show: [`clean`], but tabs kept.
fn clean_log_line(text: &str) -> String {
    text.split('\t')
        .map(|piece| clean(piece, ghostship_proto::MAX_LOG_LINE))
        .collect::<Vec<_>>()
        .join("\t")
        .chars()
        .take(ghostship_proto::MAX_LOG_LINE)
        .collect()
}

/// Pairing done: the code is used up and the machine's key kept, together,
/// only if the code is still waiting for that machine (two pairings with one
/// code can't both succeed, nor one with a code replaced or a machine
/// removed meanwhile), and no other machine has that key. False otherwise.
fn paired(
    db: &mut Connection,
    code_id: &str,
    machine: &str,
    intro: &ghostship_proto::GhostshipIntro,
    now: i64,
    from: Option<std::net::IpAddr>,
) -> rusqlite::Result<bool> {
    let transaction = db.transaction()?;
    let used = transaction.execute(
        "DELETE FROM machine_codes
          WHERE code_id = ?1 AND machine_id = ?2 AND expires_at > ?3 AND tries < ?4",
        (code_id, machine, now, CODE_TRIES),
    )?;
    let taken: bool = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM machines WHERE ghostship_key = ?1 AND id != ?2)",
        (&intro.public_key, machine),
        |row| row.get(0),
    )?;
    if used != 1 || taken {
        return Ok(false);
    }
    let changed = transaction.execute(
        "UPDATE machines SET ghostship_key = ?2, hostname = ?3, version = ?4, paired_at = ?5,
                last_seen = NULL, containers = NULL, containers_at = NULL, containers_problem = NULL, unlocked_until = NULL,
                watcher = 0
          WHERE id = ?1",
        (
            machine,
            &intro.public_key,
            clean(&intro.hostname, 60),
            clean(&intro.version, 40),
            now,
        ),
    )?;
    if changed != 1 {
        return Ok(false);
    }
    transaction.execute("DELETE FROM machine_codes WHERE machine_id = ?1", [machine])?;
    // A new pairing may be a new host: it is never the watcher until an admin
    // makes it one again, so it gets no copy of the notification settings
    // (#125). What the old one was known to have
    // (and marked expected) doesn't carry over (step 51c).
    hostwatch::forget(&transaction, machine)?;
    inventory::forget(&transaction, machine)?;
    crate::stacks::store::forget(&transaction, machine)?;
    crate::network::ports::forget(&transaction, machine)?;
    // In the activity log: which machine, and the host name it gave.
    let name: String = transaction.query_row(
        "SELECT name FROM machines WHERE id = ?1",
        [machine],
        |row| row.get(0),
    )?;
    crate::auth::record_system_change(
        &transaction,
        now,
        crate::auth::Event::SettingChanged,
        words::LOG_SUBJECT,
        (&name, &words::paired_log(&clean(&intro.hostname, 60))),
        from,
    )?;
    transaction.commit()?;
    Ok(true)
}

fn key_of(db: &Connection, machine: &str) -> rusqlite::Result<Option<[u8; KEY_LEN]>> {
    let key: Option<Option<Vec<u8>>> = db
        .query_row(
            "SELECT ghostship_key FROM machines WHERE id = ?1",
            [machine],
            |row| row.get(0),
        )
        .optional()?;
    Ok(key
        .flatten()
        .and_then(|key| <[u8; KEY_LEN]>::try_from(key.as_slice()).ok()))
}

/// What a Ghostship said in its first message. False if the machine no
/// longer exists with that key.
fn hello(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    message: &FromGhostship,
    now: i64,
) -> rusqlite::Result<bool> {
    let FromGhostship::Hello {
        version,
        hostname,
        os,
        arch,
        allowed,
        features,
        seat,
    } = message
    else {
        return seen(db, machine, key, now);
    };
    // Commas separate the words when stored, so none inside one.
    let allowed: Vec<String> = allowed
        .iter()
        .take(MAX_WORDS)
        .map(|word| clean(word, 30).replace(',', ""))
        .collect();
    let features: Vec<String> = features
        .iter()
        .take(MAX_WORDS)
        .map(|word| clean(word, 30).replace(',', ""))
        .filter(|word| !word.is_empty())
        .collect();
    let transaction = db.unchecked_transaction()?;
    let stored = transaction.execute(
        "UPDATE machines SET version = ?3, hostname = ?4, os = ?5, arch = ?6, allowed = ?7, last_seen = ?8, features = ?9
          WHERE id = ?1 AND ghostship_key = ?2",
        (
            machine,
            key.as_slice(),
            clean(version, 40),
            clean(hostname, 60),
            clean(os, 100),
            clean(arch, 20),
            join_words(&allowed, MAX_ALLOWED_CHARS),
            now,
            join_words(&features, 1000),
        ),
    )? == 1;
    // No longer allowed while it was away: its inventory goes (step 51).
    if stored && !allowed.iter().any(|word| word == "containers") {
        inventory::forget(&transaction, machine)?;
        crate::stacks::store::forget(&transaction, machine)?;
    }
    // C3: which machine and account it runs as (none from an older one).
    if stored {
        crate::stacks::store::store_seat(&transaction, machine, seat.as_ref())?;
    }
    // No longer watched: turned on again, it starts from a new baseline.
    if stored && !allowed.iter().any(|word| word == "hostwatch") {
        host_watch_off(&transaction, machine, now)?;
    }
    // No longer checking services: what it found goes (step 52).
    if stored && !allowed.iter().any(|word| word == "services") {
        crate::network::ports::forget(&transaction, machine)?;
    }
    // No longer reading lldpd: where it was plugged in goes (Scanopy P5).
    if stored && !allowed.iter().any(|word| word == "lldp") {
        transaction.execute("DELETE FROM machine_lldp WHERE machine = ?1", [machine])?;
    }
    // No longer asking app ports: which app answered goes (Scanopy P3b).
    if stored && !allowed.iter().any(|word| word == "identify") {
        crate::network::ports::forget_identified(&transaction, machine)?;
    }
    // No longer reading services: what it reported goes (step 49d-2).
    if stored && !allowed.iter().any(|word| word == "units") {
        units::forget(&transaction, machine)?;
    }
    transaction.commit()?;
    Ok(stored)
}

/// Host watch turned off on the machine: forgotten, and told if it was on
/// (only someone on the machine can turn it off, which is worth knowing).
fn host_watch_off(db: &Connection, machine: &str, now: i64) -> rusqlite::Result<()> {
    if hostwatch::forget(db, machine)? {
        let name = machine_name(db, machine)?;
        // Within the machine's hourly share, so turning host watch on and
        // off again can't use up the alerts for everything else (#218).
        conditions::alert(
            db,
            machine,
            &name,
            crate::events::EventKind::MachineWarning,
            &words::host_watch_off(&name),
            now,
        )?;
    }
    Ok(())
}

/// One host watch report per machine a minute, kept across reconnections
/// (#218: reconnecting doesn't start the minute again).
fn take_host_watch(machine: &str) -> bool {
    static LAST: std::sync::Mutex<Option<HashMap<String, Instant>>> = std::sync::Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let last = last.get_or_insert_with(HashMap::new);
    last.retain(|_, at| at.elapsed() < Duration::from_secs(60));
    if last.contains_key(machine) {
        return false;
    }
    last.insert(machine.to_string(), Instant::now());
    true
}

/// Notes the machine was heard from. False if it no longer exists with the
/// key this connection proved (removed, or paired again meanwhile): the
/// connection then ends.
fn seen(db: &Connection, machine: &str, key: &[u8; KEY_LEN], now: i64) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE machines SET last_seen = ?3 WHERE id = ?1 AND ghostship_key = ?2",
        (machine, key.as_slice(), now),
    )? == 1)
}

/// One device list per machine every [`DEVICES_EVERY`] seconds, kept
/// across reconnections (review, 2026-11-19: a Ghostship reconnecting can't
/// write a thousand rows a time over and over).
fn take_devices(machine: &str) -> bool {
    static LAST: std::sync::Mutex<Option<HashMap<String, Instant>>> = std::sync::Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let last = last.get_or_insert_with(HashMap::new);
    last.retain(|_, at| at.elapsed() < Duration::from_secs(DEVICES_EVERY));
    if last.contains_key(machine) {
        return false;
    }
    last.insert(machine.to_string(), Instant::now());
    true
}

/// Whether a Hello says its Ghostship can send device names (step 52), so
/// it may be sent [`ToGhostship::NamesWanted`].
pub fn names_understood(hello: &FromGhostship) -> bool {
    matches!(hello, FromGhostship::Hello { features, .. }
        if features.iter().take(crate::machines::MAX_WORDS).any(|word| word == ghostship_proto::FEATURE_NAMES))
}

/// The name a machine found for a device, and how (step 52): the one the
/// device gives itself over multicast DNS first, else its reverse name. Each
/// must still be a plain host name ([`ghostship_proto::device_name`]).
fn names_for(
    neighbour: &ghostship_proto::Neighbour,
) -> (
    Option<String>,
    Option<crate::integrations::devices::NameFrom>,
) {
    use crate::integrations::devices::NameFrom;
    [
        (neighbour.mdns.as_deref(), NameFrom::Mdns),
        (neighbour.ptr.as_deref(), NameFrom::Ptr),
    ]
    .into_iter()
    .find_map(|(name, from)| Some((ghostship_proto::device_name(name?)?, from)))
    .map_or((None, None), |(name, from)| (Some(name), Some(from)))
}

/// The devices a machine's neighbour table shows (step 44): kept as a
/// source on the Network page, only if this machine allows `devices` (a
/// Ghostship can't send them otherwise) and only for the key this
/// connection proved. Each is checked like a router's.
fn record_devices(
    db: &mut Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    neighbours: &[ghostship_proto::Neighbour],
    now: i64,
) -> rusqlite::Result<bool> {
    let allowed: Option<String> = db
        .query_row(
            "SELECT allowed FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| row.get(0),
        )
        .optional()?;
    let Some(allowed) = allowed else {
        return Ok(false);
    };
    if !allowed.split(',').any(|word| word == "devices") {
        return seen(db, machine, key, now);
    }
    let sweeps = allowed.split(',').any(|word| word == "sweep");
    let mut devices: Vec<crate::integrations::devices::Device> = Vec::new();
    for neighbour in neighbours.iter().take(ghostship_proto::MAX_NEIGHBOURS) {
        let Some(mac) = crate::integrations::devices::mac(&neighbour.mac) else {
            continue;
        };
        // IPv4, or (step 52, f151) IPv6 for a device the machine also sees
        // over IPv4; link-local IPv6 says nothing new and is left out.
        let ips = neighbour
            .ip
            .parse::<std::net::IpAddr>()
            .ok()
            // Only home addresses: a neighbour table holds nothing else,
            // and a public address (or one only another network has) could
            // be used to mute alerts about it (#216).
            .filter(home_neighbour_address);
        // Names come only from a sweep (step 52), so only from a machine
        // that sweeps, only for a home IPv4 address, and checked again here.
        let (name, name_from) = match ips {
            Some(std::net::IpAddr::V4(ip)) if sweeps && ip.is_private() => names_for(neighbour),
            _ => (None, None),
        };
        // Kinds likewise come only from a sweep, and only known words.
        let announced = match ips {
            Some(std::net::IpAddr::V4(ip)) if sweeps && ip.is_private() => {
                ghostship_proto::kinds::clean_kinds(&neighbour.kinds)
            }
            _ => Vec::new(),
        };
        crate::integrations::devices::merge(
            &mut devices,
            crate::integrations::devices::Device {
                mac,
                name,
                ips: ips.into_iter().collect(),
                kind: None,
                uplink: None,
                signal: None,
                maker: None,
                name_from,
                announced,
                now: Default::default(),
            },
        );
    }
    // IPv4 first, then at most a few IPv6 addresses (phones make new ones
    // every day), so a device's addresses always fit.
    for device in &mut devices {
        device.ips.sort_by_key(std::net::IpAddr::is_ipv6);
        device.ips.truncate(MAX_ADDRESSES);
    }
    // One machine can't fill the whole list with made-up devices (#216):
    // the ones it already reports, then new ones up to its share.
    let source = crate::network::machine_source(machine);
    let reported: std::collections::HashSet<String> = db
        .prepare("SELECT mac FROM network_seen WHERE source = ?1")?
        .query_map([&source], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut room = MAX_DEVICES_PER_MACHINE.saturating_sub(reported.len());
    devices.retain(|device| {
        if reported.contains(&device.mac) {
            return true;
        }
        let fits = room > 0;
        room = room.saturating_sub(1);
        fits
    });
    crate::network::record(db, &source, &devices, now)?;
    seen(db, machine, key, now)
}

/// The most devices one machine's neighbour table keeps on the network map
/// (#216). A home has far fewer; the whole map keeps
/// [`crate::network::MAX_KEPT`].
pub const MAX_DEVICES_PER_MACHINE: usize = 512;

/// A neighbour's address worth keeping: a home one (#216). IPv4 private or
/// shared (CGNAT, 100.64.0.0/10) addresses; IPv6 unique local ones
/// (fc00::/7), or global ones (a home's IPv6 is often global), but never
/// loopback, multicast, link-local or unspecified ones. A global one is only
/// shown on the map: `security::names` never lets it name a device for
/// muting alerts (#216).
fn home_neighbour_address(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_private() || (a == 100 && (64..128).contains(&b))
        }
        std::net::IpAddr::V6(ip) => {
            !ip.is_unspecified()
                && !ip.is_loopback()
                && !ip.is_multicast()
                && !ip.is_unicast_link_local()
        }
    }
}

/// The most addresses kept for one device from one machine: one or two
/// IPv4 and a few IPv6 (at most 39 characters each, within the 400 kept).
const MAX_ADDRESSES: usize = 6;

/// What tells a Ghostship this Bottleship knows Suricata's messages (step
/// 50), once a session: only to one whose Hello lists
/// [`ghostship_proto::FEATURE_SECURITY`] (an older Ghostship would end the
/// connection on a message it doesn't know).
fn security_wanted(hello: &FromGhostship, now: i64) -> Option<ToGhostship> {
    let listed = matches!(hello, FromGhostship::Hello { features, .. }
        if features.iter().take(crate::machines::MAX_WORDS).any(|word| word == ghostship_proto::FEATURE_SECURITY));
    listed.then_some(ToGhostship::SecurityWanted(Ping { at: now }))
}

/// Reports of Suricata's alerts accepted a minute from one machine (its
/// Ghostship sends one every 10 seconds at most).
const SECURITY_REPORTS_A_MINUTE: usize = 8;
/// How far from Bottleship's clock Suricata's own time for an alert may be
/// (it may be wrong): kept within a month before and an hour after.
const EVENT_AT_PAST: i64 = 31 * 24 * 60 * 60;
const EVENT_AT_AHEAD: i64 = 60 * 60;
/// How long Suricata's alerts are kept (then only counts, step 50b).
#[cfg(test)]
const SECURITY_KEEP_SECONDS: i64 = crate::security::KEEP_SECONDS;

/// Whether a report of Suricata's alerts may be stored now: at most
/// [`SECURITY_REPORTS_A_MINUTE`] a minute per machine, kept across
/// reconnections (a Ghostship reconnecting can't flood the table).
fn take_security(machine: &str) -> bool {
    static LAST: std::sync::LazyLock<Mutex<HashMap<String, VecDeque<Instant>>>> =
        std::sync::LazyLock::new(Mutex::default);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    last.retain(|_, times| {
        times.retain(|at| at.elapsed() < Duration::from_secs(60));
        !times.is_empty()
    });
    let times = last.entry(machine.to_string()).or_default();
    if times.len() >= SECURITY_REPORTS_A_MINUTE {
        return false;
    }
    times.push_back(Instant::now());
    true
}

/// Whether the machine allows Suricata's alerts, as it last said. `None`:
/// not this machine with this key.
fn allows_suricata(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
) -> rusqlite::Result<Option<bool>> {
    let allowed: Option<String> = db
        .query_row(
            "SELECT allowed FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| row.get(0),
        )
        .optional()?;
    Ok(allowed.map(|allowed| allowed.split(',').any(|word| word == "suricata")))
}

/// An address as Rust writes it, or NULL.
fn security_ip(text: &str) -> Option<String> {
    text.parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| ip.to_string())
}

fn security_kind(kind: ghostship_proto::SecurityKind) -> &'static str {
    match kind {
        ghostship_proto::SecurityKind::Alert => "alert",
        ghostship_proto::SecurityKind::Anomaly => "anomaly",
    }
}

/// Suricata's alerts and health from a machine's Ghostship (step 50a,
/// `f143`): kept for the Security page, only if the machine allows
/// `suricata` and only for the key this connection proved. Every text is
/// cleaned again and capped (Ghostship did too; it is still untrusted).
/// Repeats add to the latest row of their rule and address. Alerts go after
/// 30 days.
fn record_security(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    report: &ghostship_proto::SecurityReport,
    now: i64,
) -> rusqlite::Result<bool> {
    use ghostship_proto::{MAX_SECURITY_EVENTS, MAX_SECURITY_REPEATS, MAX_SECURITY_TEXT};
    let transaction = db.unchecked_transaction()?;
    match allows_suricata(&transaction, machine, key)? {
        None => return Ok(false),
        Some(false) => {
            // Only the machine's last sight is kept, and it is kept: a
            // dropped transaction would roll it back (review of #301).
            let found = seen(&transaction, machine, key, now)?;
            transaction.commit()?;
            return Ok(found);
        }
        Some(true) => {}
    }
    // Intrusion alerts switched off (#301): nothing is kept, as if the
    // machine did not allow them, except its last sight.
    if !crate::features::Features::read(&transaction)?.security {
        let found = seen(&transaction, machine, key, now)?;
        transaction.commit()?;
        return Ok(found);
    }
    let before = crate::security::before(&transaction, machine)?;
    let text = |text: &str| clean(text, MAX_SECURITY_TEXT);
    let number = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    // Repeats first: they belong to rows from before this report, never
    // to a new hour's first alert in the same report (review of 50b).
    for repeat in report.repeats.iter().take(MAX_SECURITY_REPEATS) {
        transaction.execute(
            "UPDATE security_alerts SET times = min(times + ?5, 1000000000), last_at = ?6
             WHERE id = (SELECT id FROM security_alerts
                         WHERE machine_id = ?1 AND kind = ?2 AND signature_id = ?3
                           AND src_ip IS ?4 AND while_away = 0
                           AND (?3 != 0 OR signature = ?7)
                         ORDER BY id DESC LIMIT 1)",
            rusqlite::params![
                machine,
                security_kind(repeat.kind),
                number(repeat.signature_id),
                security_ip(&repeat.src_ip),
                repeat.times.min(1_000_000),
                now,
                text(&repeat.signature),
            ],
        )?;
    }
    for event in report.events.iter().take(MAX_SECURITY_EVENTS) {
        transaction.execute(
            "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at, times,
                 signature_id, signature, category, severity, proto, src_ip, src_port, dest_ip,
                 dest_port, in_iface)
             VALUES (?1, ?2, ?3, ?4, ?4, 1, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            rusqlite::params![
                machine,
                security_kind(event.kind),
                event.at.clamp(now - EVENT_AT_PAST, now + EVENT_AT_AHEAD),
                now,
                number(event.signature_id),
                text(&event.signature),
                text(&event.category),
                event.severity,
                text(&event.proto),
                security_ip(&event.src_ip),
                event.src_port,
                security_ip(&event.dest_ip),
                event.dest_port,
                text(&event.in_iface),
            ],
        )?;
    }
    if let Some(health) = &report.health {
        transaction.execute(
            "INSERT INTO suricata_health (machine_id, at, stopped, quiet_seconds, uptime, packets,
                 kernel_drops, capture_drops, rules_loaded, rules_age, skipped_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT (machine_id) DO UPDATE SET at = ?2, stopped = ?3, quiet_seconds = ?4,
                 uptime = ?5, packets = ?6, kernel_drops = ?7, capture_drops = ?8,
                 rules_loaded = ?9, rules_age = ?10, skipped_bytes = ?11",
            rusqlite::params![
                machine,
                now,
                health.stopped,
                health.quiet_seconds.max(0),
                health.uptime.map(number),
                number(health.packets),
                number(health.kernel_drops),
                number(health.capture_drops),
                health.rules_loaded.map(number),
                health.rules_age.map(|age| age.max(0)),
                number(health.skipped_bytes),
            ],
        )?;
    }
    if report.more > 0 || report.refused > 0 {
        transaction.execute(
            "INSERT INTO suricata_health (machine_id, at, stopped, quiet_seconds, packets,
                 kernel_drops, capture_drops, more, refused)
             VALUES (?1, ?2, 0, 0, 0, 0, 0, ?3, ?4)
             ON CONFLICT (machine_id) DO UPDATE SET more = min(more + ?3, 1000000000),
                 refused = min(refused + ?4, 1000000000)",
            (machine, now, report.more, report.refused),
        )?;
    }
    // Step 50b: repeats counted, alerts sent, old ones folded into counts.
    crate::security::after_report(&transaction, machine, &before, now)?;
    let alive = seen(&transaction, machine, key, now)?;
    transaction.commit()?;
    Ok(alive)
}

/// An update's outcome: in the activity log, and if it was put back, an
/// alert. Only for the machine whose key this connection proved.
fn record_update(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    container: &str,
    outcome: ghostship_proto::UpdateOutcome,
    message: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    if !seen(&transaction, machine, key, now)? {
        return Ok(false);
    }
    let name: String = transaction.query_row(
        "SELECT name FROM machines WHERE id = ?1",
        [machine],
        |row| row.get(0),
    )?;
    let container = clean(container, 128);
    let message = clean(message, 300);
    crate::auth::record_system_change(
        &transaction,
        now,
        crate::auth::Event::SettingChanged,
        words::LOG_SUBJECT,
        (&name, &message),
        None,
    )?;
    let alert = match outcome {
        ghostship_proto::UpdateOutcome::PutBack => Some(crate::events::EventKind::UpdatePutBack),
        ghostship_proto::UpdateOutcome::Broken => Some(crate::events::EventKind::UpdateBroken),
        _ => None,
    };
    if let Some(alert) = alert {
        // Within the machine's hourly share of alerts (#218).
        conditions::alert(
            &transaction,
            machine,
            &name,
            alert,
            &words::update_subject(&container, &name),
            now,
        )?;
    }
    transaction.commit()?;
    Ok(true)
}

/// How often one machine's summary of time away is accepted.
const AWAY_EVERY: Duration = Duration::from_secs(10 * 60);

/// Per machine: when a summary was last stored, and the ids lately stored.
type Aways = HashMap<String, (Instant, VecDeque<u64>)>;
static AWAYS: std::sync::LazyLock<Mutex<Aways>> = std::sync::LazyLock::new(Mutex::default);

enum AwayGate {
    Store,
    AlreadyStored,
    TooSoon,
}

/// Whether to store a summary: once per id, at most one every few minutes
/// per machine. Storing takes the place at once (under the lock), so
/// several connections at the same moment can't all pass.
fn away_gate(machine: &str, id: u64) -> AwayGate {
    let mut aways = AWAYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match aways.get(machine) {
        Some((_, ids)) if ids.contains(&id) => AwayGate::AlreadyStored,
        Some((at, _)) if at.elapsed() < AWAY_EVERY => AwayGate::TooSoon,
        _ => {
            aways
                .entry(machine.to_string())
                .or_insert_with(|| (Instant::now(), VecDeque::new()))
                .0 = Instant::now();
            AwayGate::Store
        }
    }
}

fn away_stored(machine: &str, id: u64) {
    let mut aways = AWAYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (at, ids) = aways
        .entry(machine.to_string())
        .or_insert_with(|| (Instant::now(), VecDeque::new()));
    *at = Instant::now();
    ids.push_back(id);
    while ids.len() > 10 {
        ids.pop_front();
    }
}

/// What happened while a machine's Ghostship couldn't reach Bottleship
/// (step 44e): one activity entry for the whole time, in Bottleship's words
/// from Ghostship's facts, and one alert if anything is still wrong or got
/// critical (within the machine's hourly limit). Updates that finished
/// meanwhile are in the same entry; their alerts go out only for updates
/// Bottleship asked for, like live ones. Only for the machine whose key this
/// connection proved.
fn record_away(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    summary: &ghostship_proto::AwaySummary,
    now: i64,
) -> rusqlite::Result<bool> {
    use ghostship_proto::{AwayKind, conditions::Level};
    let transaction = db.unchecked_transaction()?;
    if !seen(&transaction, machine, key, now)? {
        return Ok(false);
    }
    let name = machine_name(&transaction, machine)?;
    // Not while intrusion alerts are switched off (#301).
    let suricata = allows_suricata(&transaction, machine, key)?.unwrap_or(false)
        && crate::features::Features::read(&transaction)?.security;
    // #73: host watch's lines only from a machine whose host allows it.
    let host_watch = transaction
        .query_row(
            "SELECT allowed FROM machines WHERE id = ?1",
            [machine],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .is_some_and(|allowed| allowed.split(',').any(|word| word == "hostwatch"));
    let mut lines: Vec<words::AwayLine> = Vec::new();
    // Suricata's alerts are one count in the words (no rule names: the
    // words go in the activity log and, as an alert's subject, to tokens
    // and webhooks); the rules are only on the Security page.
    let (mut intrusions, mut intrusion_level) = (0u32, Level::Warning);
    for item in summary.items.iter().take(ghostship_proto::MAX_AWAY_ITEMS) {
        let detail = match item.kind {
            AwayKind::Container { trouble } => {
                if !words::container_name_ok(&item.subject) {
                    continue;
                }
                words::away_trouble(&item.subject, trouble)
            }
            AwayKind::Disk { percent } if percent.is_finite() => {
                words::away_disk(&clean(&item.subject, 60), percent.clamp(0.0, 100.0))
            }
            AwayKind::Temperature { celsius } if celsius.is_finite() => {
                words::away_hot(&clean(&item.subject, 60), celsius.clamp(-50.0, 200.0))
            }
            // Step 50: only from a machine that allows Suricata's alerts.
            AwayKind::Intrusion {
                kind,
                signature_id,
                severity,
            } if suricata => {
                let times = item.times.clamp(1, 1_000_000);
                let longest = 366 * 24 * 60 * 60;
                transaction.execute(
                    "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
                         times, signature_id, signature, category, severity, proto, in_iface,
                         while_away)
                     VALUES (?1, ?8, ?2, ?2, ?3, ?4, ?5, ?6, '', ?7, '', '', 1)",
                    rusqlite::params![
                        machine,
                        now - item.first_ago.clamp(0, longest),
                        now - item.last_ago.clamp(0, longest),
                        times,
                        i64::try_from(signature_id).unwrap_or(i64::MAX),
                        clean(&item.subject, ghostship_proto::MAX_SECURITY_TEXT),
                        severity,
                        security_kind(kind),
                    ],
                )?;
                intrusions = intrusions.saturating_add(times);
                intrusion_level = intrusion_level.max(item.worst);
                continue;
            }
            AwayKind::SuricataStopped if suricata => words::AWAY_SURICATA_STOPPED.to_string(),
            AwayKind::HostWatch { what } if host_watch => {
                words::away_host_watch(what, &clean(&item.subject, 128))
            }
            _ => continue,
        };
        lines.push(words::AwayLine {
            detail,
            level: item.worst,
            times: item.times.min(10_000),
            still: item.still,
        });
    }
    if intrusions > 0 {
        lines.push(words::AwayLine {
            detail: words::away_intrusions(intrusions),
            level: intrusion_level,
            times: 1,
            still: false,
        });
    }
    let updates: Vec<&ghostship_proto::AwayUpdate> = summary
        .updates
        .iter()
        .take(ghostship_proto::MAX_AWAY_UPDATES)
        .filter(|update| words::container_name_ok(&update.container))
        .collect();
    // In Bottleship's words, from the outcome and the checked name.
    let update_words: Vec<String> = updates
        .iter()
        .map(|update| words::away_update(&update.container, update.outcome))
        .collect();
    if lines.is_empty() && update_words.is_empty() {
        transaction.commit()?;
        return Ok(true);
    }
    // Times from Bottleship's clock: a Ghostship's may be wrong.
    let seconds = summary.seconds.clamp(0, 366 * 24 * 60 * 60);
    let text = words::away_summary(&name, seconds, now, &lines, &update_words);
    crate::auth::record_system_change(
        &transaction,
        now,
        crate::auth::Event::SettingChanged,
        words::LOG_SUBJECT,
        (&name, &text),
        None,
    )?;
    // Something still wrong, critical, or an update put back or broken:
    // one alert for the whole summary.
    let worth_an_alert = lines
        .iter()
        .any(|line| line.still || line.level == Level::Critical)
        || updates.iter().any(|update| {
            matches!(
                update.outcome,
                ghostship_proto::UpdateOutcome::PutBack | ghostship_proto::UpdateOutcome::Broken
            )
        });
    if worth_an_alert {
        conditions::alert(
            &transaction,
            machine,
            &name,
            crate::events::EventKind::MachineWarning,
            &text,
            now,
        )?;
    }
    transaction.commit()?;
    Ok(true)
}

/// Keeps one reading. Times come from Bottleship's clock (a Ghostship's may
/// be wrong); lists are capped.
fn record_stats(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    stats: &Stats,
    now: i64,
) -> rusqlite::Result<bool> {
    if !seen(db, machine, key, now)? {
        return Ok(false);
    }
    // At most one reading every few seconds per machine, however often it
    // connects: the rest are dropped.
    let recent: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM machine_stats WHERE machine_id = ?1 AND at > ?2 AND at <= ?3)",
        (machine, now - i64::try_from(READINGS_EVERY).unwrap_or(10), now),
        |row| row.get(0),
    )?;
    if recent {
        return Ok(true);
    }
    let disks: Vec<Disk> = stats
        .disks
        .iter()
        .take(32)
        .map(|disk| Disk {
            name: clean(&disk.name, 60),
            used: disk.used.min(disk.total),
            total: disk.total,
        })
        .collect();
    let temperatures: Vec<Temperature> = stats
        .temperatures
        .iter()
        .take(32)
        .filter(|t| t.celsius.is_finite())
        .map(|t| Temperature {
            name: clean(&t.name, 60),
            celsius: t.celsius.clamp(-50.0, 200.0),
        })
        .collect();
    let gpus: Vec<Gpu> = stats.gpus.iter().take(16).map(clean_gpu).collect();
    let drives: Vec<Drive> = stats.drives.iter().take(32).map(clean_drive).collect();
    let number = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    let network: Vec<NetworkRate> = stats
        .network
        .iter()
        .take(ghostship_proto::MAX_RATES)
        .map(|rate| NetworkRate {
            name: clean(&rate.name, 30),
            receive: rate.receive,
            send: rate.send,
        })
        .collect();
    let disk_io: Vec<DiskRate> = stats
        .disk_io
        .iter()
        .take(ghostship_proto::MAX_RATES)
        .map(|rate| DiskRate {
            name: clean(&rate.name, 30),
            read: rate.read,
            write: rate.write,
        })
        .collect();
    let container_usage: Vec<ContainerUsage> = stats
        .container_usage
        .iter()
        .take(ghostship_proto::MAX_USAGE)
        .map(|usage| ContainerUsage {
            name: clean(&usage.name, 100),
            cpu_percent: if usage.cpu_percent.is_finite() {
                usage.cpu_percent.clamp(0.0, 100_000.0)
            } else {
                0.0
            },
            memory_used: usage.memory_used,
            memory_limit: usage.memory_limit,
            receive: usage.receive,
            send: usage.send,
        })
        .collect();
    let fans: Vec<ghostship_proto::Fan> = stats
        .fans
        .iter()
        .take(ghostship_proto::MAX_FANS)
        .map(|fan| ghostship_proto::Fan {
            name: clean(&fan.name, 60),
            rpm: fan.rpm.min(100_000),
        })
        .collect();
    let batteries: Vec<ghostship_proto::Battery> = stats
        .batteries
        .iter()
        .take(ghostship_proto::MAX_FANS)
        .map(|battery| ghostship_proto::Battery {
            name: clean(&battery.name, 60),
            percent: if battery.percent.is_finite() {
                battery.percent.clamp(0.0, 100.0)
            } else {
                0.0
            },
            state: clean(&battery.state, 20),
        })
        .collect();
    let pools: Vec<ghostship_proto::Pool> = stats
        .pools
        .iter()
        .take(ghostship_proto::MAX_POOLS)
        .map(|pool| ghostship_proto::Pool {
            name: clean(&pool.name, 60),
            kind: match pool.kind.as_str() {
                "btrfs" => "btrfs",
                "md" => "md",
                _ => "zfs",
            }
            .into(),
            health: clean(&pool.health, 20).to_uppercase(),
            used: pool.used.min(pool.total),
            total: pool.total,
            errors: pool.errors,
        })
        .collect();
    let checks: Vec<ghostship_proto::Check> = stats
        .checks
        .iter()
        .take(ghostship_proto::MAX_CHECKS)
        .map(|check| ghostship_proto::Check {
            name: clean(&check.name, 40),
            kind: match check.kind.as_str() {
                "http" => "http",
                "dns" => "dns",
                _ => "tcp",
            }
            .into(),
            ok: check.ok,
            millis: check.millis.min(600_000),
            detail: clean(&check.detail, 100),
            failures: check.failures.min(1_000_000),
        })
        .collect();
    // One share for each core, each held to 0..100 and a number.
    let cpu_cores: Vec<f32> = stats
        .cpu_cores
        .iter()
        .take(ghostship_proto::MAX_CORES)
        .map(|share| {
            if share.is_finite() {
                share.clamp(0.0, 100.0)
            } else {
                0.0
            }
        })
        .collect();
    let cpu = if stats.cpu_percent.is_finite() {
        stats.cpu_percent.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let load = if stats.load[0].is_finite() {
        stats.load[0].max(0.0)
    } else {
        0.0
    };
    db.execute(
        "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures, gpus, drives, swap_used, swap_total, network, disk_io, container_usage, cores, cpu_cores, fans, batteries, pools, checks, updates_count, updates_security)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
        rusqlite::params![
            machine,
            now,
            f64::from(cpu),
            number(stats.memory_used.min(stats.memory_total)),
            number(stats.memory_total),
            f64::from(load),
            number(stats.uptime_seconds),
            serde_json::to_string(&disks).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&temperatures).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&gpus).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&drives).unwrap_or_else(|_| "[]".into()),
            number(stats.swap_used.min(stats.swap_total)),
            number(stats.swap_total),
            serde_json::to_string(&network).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&disk_io).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&container_usage).unwrap_or_else(|_| "[]".into()),
            i64::from(stats.cores.min(4096)),
            serde_json::to_string(&cpu_cores).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&fans).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&batteries).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&pools).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&checks).unwrap_or_else(|_| "[]".into()),
            stats
                .updates
                .map_or(-1, |updates| i64::from(updates.count.min(100_000))),
            stats
                .updates
                .map_or(0, |updates| i64::from(updates.security.min(updates.count).min(100_000))),
        ],
    )?;
    usage::add(db, machine, now, &container_usage)?;
    // Its own addresses (#81), kept only when they change.
    let addresses: String = stats
        .addresses
        .iter()
        .filter_map(|address| address.parse::<std::net::IpAddr>().ok())
        .take(ghostship_proto::MAX_OWN_ADDRESSES)
        .map(|address| address.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    db.execute(
        "UPDATE machines SET own_addresses = ?2 WHERE id = ?1 AND own_addresses != ?2",
        (machine, &addresses),
    )?;
    // A battery that is discharging has a level worth watching; one that
    // reports no number has nothing to say.
    let running_down: Vec<(String, f64)> = stats
        .batteries
        .iter()
        .take(ghostship_proto::MAX_FANS)
        .filter(|battery| battery.percent.is_finite())
        .filter(|battery| battery.state.to_lowercase().starts_with("discharging"))
        .map(|battery| (clean(&battery.name, 60), f64::from(battery.percent)))
        .collect();
    check_readings(
        db,
        machine,
        &Latest {
            disks: &disks,
            drives: &drives,
            running_down: &running_down,
            pools: &pools,
            checks: &checks,
        },
        now,
    )?;
    Ok(true)
}

/// One graphics card as kept: the name cleaned, every number held to what a
/// real card could say, and nothing a number can't be (not a number, or
/// memory used above the total).
fn clean_gpu(gpu: &Gpu) -> Gpu {
    let within = |n: Option<f32>, low: f32, high: f32| {
        n.filter(|n| n.is_finite()).map(|n| n.clamp(low, high))
    };
    let memory_total = gpu.memory_total;
    Gpu {
        name: clean(&gpu.name, 80),
        temperature: within(gpu.temperature, -50.0, 200.0),
        busy_percent: within(gpu.busy_percent, 0.0, 100.0),
        memory_used: match (gpu.memory_used, memory_total) {
            (Some(used), Some(total)) => Some(used.min(total)),
            (used, _) => used,
        },
        memory_total,
        power_watts: within(gpu.power_watts, 0.0, 2000.0),
    }
}

/// One drive as kept: names cleaned, numbers held to what a drive could say.
fn clean_drive(drive: &Drive) -> Drive {
    Drive {
        device: clean(&drive.device, 60),
        model: clean(&drive.model, 80),
        temperature: drive
            .temperature
            .filter(|n| n.is_finite())
            .map(|n| n.clamp(-50.0, 200.0)),
        available_spare: drive.available_spare.map(|n| n.min(100)),
        ..drive.clone()
    }
}

/// What is wrong with a drive, if anything: SMART's own "failing", an NVMe
/// critical warning, or sectors it can't read. Reallocated sectors alone
/// are only shown on the page: many old drives have a few and run for years.
pub fn drive_trouble(drive: &Drive) -> Option<(conditions::Level, String)> {
    use conditions::Level;
    let name = if drive.model.is_empty() {
        drive.device.clone()
    } else {
        format!("{} ({})", drive.device, drive.model)
    };
    if drive.passed == Some(false) {
        return Some((Level::Critical, words::condition_drive_failing(&name)));
    }
    if drive.critical_warning.is_some_and(|bits| bits != 0) {
        return Some((Level::Critical, words::condition_drive_warning(&name)));
    }
    // Saturating: numbers come from the machine, and a wrapped sum would
    // hide the alert (#186).
    let unreadable = drive
        .pending
        .unwrap_or(0)
        .saturating_add(drive.uncorrectable.unwrap_or(0));
    if unreadable > 0 {
        return Some((
            Level::Warning,
            words::condition_drive_sectors(&name, unreadable),
        ));
    }
    if drive.media_errors.is_some_and(|errors| errors > 0) {
        return Some((Level::Warning, words::condition_drive_errors(&name)));
    }
    None
}

/// Whether this machine counts as the Admin's (the owner's) for the rank
/// rule: made by the Admin, or with no maker on record (added before makers
/// were kept, or that account is gone), which is read the narrowest way.
/// `None` if there is no such machine.
pub fn made_by_owner(db: &Connection, machine: &str) -> rusqlite::Result<Option<bool>> {
    db.query_row(
        "SELECT m.made_by IS NULL OR a.id IS NULL OR a.owner = 1
           FROM machines m LEFT JOIN accounts a ON a.id = m.made_by
          WHERE m.id = ?1",
        [machine],
        |row| row.get(0),
    )
    .optional()
}

/// Makes a machine the watcher (and no other), or stops it watching. The
/// machines whose watching changed, to tell them.
/// The longest address kept for reaching a machine's apps.
pub const MAX_REACH: usize = 253;

/// Whether `text` is a host name or number an app's address may start with:
/// letters, digits, dots and hyphens, or an IPv4 number. Nothing else (no
/// scheme, port, path, space or colon).
pub fn reach_ok(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_REACH
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
        && !text.starts_with(['.', '-'])
}

/// Keeps the address to reach a machine's apps (empty: forget it). False when
/// it isn't one, or the machine is gone.
pub fn set_reach(db: &Connection, machine: &str, reach: &str) -> rusqlite::Result<bool> {
    let reach = reach.trim().to_lowercase();
    if !reach.is_empty() && !reach_ok(&reach) {
        return Ok(false);
    }
    Ok(db.execute(
        "UPDATE machines SET reach = ?2 WHERE id = ?1",
        (machine, reach),
    )? == 1)
}

pub fn set_watcher(db: &Connection, machine: &str, on: bool) -> rusqlite::Result<Vec<String>> {
    let mut changed: Vec<String> = db
        .prepare("SELECT id FROM machines WHERE watcher = 1 AND id != ?1")?
        .query_map([machine], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if on {
        db.execute("UPDATE machines SET watcher = 0 WHERE id != ?1", [machine])?;
        db.execute(
            "UPDATE machines SET watcher = 1, watched = 1 WHERE id = ?1",
            [machine],
        )?;
    } else {
        changed.clear();
        db.execute("UPDATE machines SET watcher = 0 WHERE id = ?1", [machine])?;
    }
    changed.push(machine.to_string());
    Ok(changed)
}

/// Whether a machine may hold the watcher's copy: it is the watcher, or was.
pub fn watch_known(db: &Connection, machine: &str) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT watcher = 1 OR watched = 1 FROM machines WHERE id = ?1",
            [machine],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// The current watcher, if there is one.
pub fn watcher(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT id FROM machines WHERE watcher = 1", [], |row| {
        row.get(0)
    })
    .optional()
}

/// The watcher's copy: the words and the notification services that ticked
/// "Bottleship itself stops answering" (not email: that needs Bottleship).
/// No services if this machine isn't the watcher or doesn't allow `watch`:
/// it then drops any copy it has.
pub fn watch_request(
    db: &Connection,
    sealer: &crate::auth::GitSealer,
    machine: &str,
    now: i64,
) -> rusqlite::Result<ghostship_proto::WatchRequest> {
    use ghostship_proto::{WatchTo, WatchWords};
    let mut request = ghostship_proto::WatchRequest {
        at: now,
        down: WatchWords::default(),
        back: WatchWords::default(),
        to: Vec::new(),
    };
    let Some(found) = get(db, machine)? else {
        return Ok(request);
    };
    if !found.watcher || !found.allowed.iter().any(|word| word == "watch") {
        return Ok(request);
    }
    request.down = WatchWords {
        title: words::WATCH_DOWN_TITLE.to_string(),
        message: words::watch_down(&found.name),
    };
    request.back = WatchWords {
        title: words::WATCH_BACK_TITLE.to_string(),
        message: words::watch_back(&found.name),
    };
    let key = crate::events::EventKind::BottleshipDown.key();
    for saved in crate::alerts::list(db)? {
        if !saved.kinds.iter().any(|kind| kind == key) {
            continue;
        }
        let place = match crate::alerts::opened(db, sealer, saved.id)? {
            Some(crate::alerts::Destination::Ntfy { base, topic, token }) => {
                WatchTo::Ntfy { base, topic, token }
            }
            Some(crate::alerts::Destination::Gotify { base, token }) => {
                WatchTo::Gotify { base, token }
            }
            Some(crate::alerts::Destination::Discord { id, token }) => {
                WatchTo::Discord { id, token }
            }
            Some(
                crate::alerts::Destination::Email { .. }
                | crate::alerts::Destination::Matrix { .. }
                | crate::alerts::Destination::Slack { .. }
                | crate::alerts::Destination::Webhook { .. },
            )
            | None => continue,
        };
        // What the watcher would refuse (a service under a sub-path, say)
        // is left out, rather than the whole copy refused.
        if !ghostship_proto::watch_place_ok(&place) {
            continue;
        }
        request.to.push(place);
        if request.to.len() >= ghostship_proto::MAX_WATCH_PLACES {
            break;
        }
    }
    Ok(request)
}

/// A machine's name, for alerts about it.
pub(crate) fn name_of(db: &Connection, machine: &str) -> rusqlite::Result<String> {
    machine_name(db, machine)
}

/// The machine's name, for alerts (empty if it is gone).
fn machine_name(db: &Connection, machine: &str) -> rusqlite::Result<String> {
    Ok(db
        .query_row(
            "SELECT name FROM machines WHERE id = ?1",
            [machine],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// What the newest reading says that conditions are made from.
struct Latest<'a> {
    disks: &'a [Disk],
    drives: &'a [Drive],
    /// Batteries that are discharging, with their charge.
    running_down: &'a [(String, f64)],
    pools: &'a [ghostship_proto::Pool],
    checks: &'a [ghostship_proto::Check],
}

fn check_readings(
    db: &Connection,
    machine: &str,
    latest: &Latest<'_>,
    now: i64,
) -> rusqlite::Result<()> {
    use conditions::{Found, Kind};
    let Latest {
        disks,
        drives,
        running_down,
        pools,
        checks,
    } = *latest;
    let transaction = db.unchecked_transaction()?;
    let name = machine_name(&transaction, machine)?;
    let limits = limits::get(&transaction, machine)?;
    let disk_levels = conditions::levels(&transaction, machine, Kind::Disk)?;
    let found: Vec<Found> = disks
        .iter()
        .filter(|disk| disk.total > 0)
        .filter_map(|disk| {
            #[allow(clippy::cast_precision_loss)]
            let percent = disk.used as f64 * 100.0 / disk.total as f64;
            let level = ghostship_proto::conditions::disk_level_with(
                percent,
                disk_levels.get(&disk.name).copied(),
                limits.disk.warning,
                limits.disk.critical,
            )?;
            Some(Found {
                subject: disk.name.clone(),
                level,
                detail: words::condition_disk(&disk.name, percent),
            })
        })
        .collect();
    let disk_names: Vec<String> = disks.iter().map(|disk| disk.name.clone()).collect();
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Disk,
        &found,
        Some(&disk_names),
        now,
    )?;
    // Pools that are not healthy: ZFS's own word, or btrfs's missing device
    // or counted errors. Faulted, unavailable and the like are critical.
    let pool_found: Vec<Found> = pools
        .iter()
        .filter(|pool| pool.health != "ONLINE")
        .map(|pool| Found {
            subject: pool.name.clone(),
            level: if matches!(
                pool.health.as_str(),
                "FAULTED" | "UNAVAIL" | "SUSPENDED" | "REMOVED"
            ) {
                conditions::Level::Critical
            } else {
                conditions::Level::Warning
            },
            detail: words::condition_pool(&pool.name, &pool.kind, &pool.health, pool.errors),
        })
        .collect();
    let pool_names: Vec<String> = pools.iter().map(|pool| pool.name.clone()).collect();
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Pool,
        &pool_found,
        Some(&pool_names),
        now,
    )?;
    // A network check that has failed three runs in a row (three minutes);
    // ten runs is critical. One that works clears it, after the quiet minutes.
    let check_found: Vec<Found> = checks
        .iter()
        .filter(|check| !check.ok && check.failures >= 3)
        .map(|check| Found {
            subject: check.name.clone(),
            level: if check.failures >= 10 {
                conditions::Level::Critical
            } else {
                conditions::Level::Warning
            },
            detail: words::condition_check(&check.name, &check.kind, &check.detail, check.failures),
        })
        .collect();
    let check_names: Vec<String> = checks.iter().map(|check| check.name.clone()).collect();
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Check,
        &check_found,
        Some(&check_names),
        now,
    )?;
    // Drive health (step 49d-3): only the drives this report covered.
    let drive_found: Vec<Found> = drives
        .iter()
        .filter_map(|drive| {
            let (level, detail) = drive_trouble(drive)?;
            Some(Found {
                subject: drive.device.clone(),
                level,
                detail,
            })
        })
        .collect();
    let drive_names: Vec<String> = drives.iter().map(|drive| drive.device.clone()).collect();
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Drive,
        &drive_found,
        Some(&drive_names),
        now,
    )?;
    // Each sensor over the last few minutes, oldest first.
    let mut readings: HashMap<String, Vec<(i64, f32)>> = HashMap::new();
    {
        let mut statement = transaction.prepare(
            "SELECT at, temperatures FROM machine_stats
              WHERE machine_id = ?1 AND at >= ?2 AND at <= ?3 ORDER BY at",
        )?;
        let rows = statement.query_map(
            (
                machine,
                now - i64::from(limits.minutes(limits::Kind::Hot)) * 60,
                now,
            ),
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )?;
        for row in rows {
            let (at, json) = row?;
            let sensors: Vec<Temperature> = serde_json::from_str(&json).unwrap_or_default();
            for sensor in sensors {
                readings
                    .entry(sensor.name)
                    .or_default()
                    .push((at, sensor.celsius));
            }
        }
    }
    let hot_levels = conditions::levels(&transaction, machine, Kind::Temperature)?;
    let mut found: Vec<Found> = readings
        .iter()
        .filter_map(|(sensor, readings)| {
            let level = ghostship_proto::conditions::hot_level_with(
                readings,
                now,
                hot_levels.get(sensor).copied(),
                limits.hot.warning as f32,
                limits.hot.critical as f32,
                i64::from(limits.minutes(limits::Kind::Hot)) * 60,
            )?;
            let latest = readings.last().map_or(0.0, |(_, celsius)| *celsius);
            Some(Found {
                subject: sensor.clone(),
                level,
                detail: words::condition_hot(sensor, latest),
            })
        })
        .collect();
    found.sort_by(|a, b| a.subject.cmp(&b.subject));
    let sensor_names: Vec<String> = readings.keys().cloned().collect();
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Temperature,
        &found,
        Some(&sensor_names),
        now,
    )?;
    // Processor and memory over the last ten minutes, oldest first.
    let mut cpu: Vec<(i64, f64)> = Vec::new();
    let mut memory: Vec<(i64, f64)> = Vec::new();
    let mut load: Vec<(i64, f64)> = Vec::new();
    let mut traffic: Vec<(i64, f64)> = Vec::new();
    // Each kind is held its own number of minutes; read back as far as the longest.
    let held = |kind: limits::Kind| i64::from(limits.minutes(kind)) * 60;
    let widest = [
        limits::Kind::Cpu,
        limits::Kind::Memory,
        limits::Kind::Load,
        limits::Kind::Network,
    ]
    .into_iter()
    .map(held)
    .max()
    .unwrap_or(conditions::BUSY_SECONDS);
    {
        let mut statement = transaction.prepare(
            "SELECT at, cpu, memory_used, memory_total, load1, cores, network FROM machine_stats
              WHERE machine_id = ?1 AND at >= ?2 AND at <= ?3 ORDER BY at",
        )?;
        let rows = statement.query_map((machine, now - widest, now), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, f64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        for row in rows {
            let (at, share, used, total, load1, cores, network) = row?;
            cpu.push((at, share));
            // A machine that reports no cores has no load to tell.
            if cores > 0 {
                #[allow(clippy::cast_precision_loss)]
                load.push((at, load1 * 100.0 / cores as f64));
            }
            // What went in and out, over every interface, in megabytes.
            if let Ok(rates) = serde_json::from_str::<Vec<ghostship_proto::NetworkRate>>(&network)
                && !rates.is_empty()
            {
                #[allow(clippy::cast_precision_loss)]
                let bytes: f64 = rates
                    .iter()
                    .map(|rate| rate.receive as f64 + rate.send as f64)
                    .sum();
                traffic.push((at, bytes / f64::from(1_u32 << 20)));
            }
            // A machine that reports no memory has nothing to alert about.
            if total > 0 {
                #[allow(clippy::cast_precision_loss)]
                memory.push((at, used as f64 * 100.0 / total as f64));
            }
        }
    }
    // Batteries running down: warning at 20 %, critical at 10 %, and each
    // stays until it is 3 points above its level.
    let battery_levels = conditions::levels(&transaction, machine, Kind::Battery)?;
    let battery_found: Vec<Found> = running_down
        .iter()
        .filter_map(|(battery, percent)| {
            let kept = battery_levels.get(battery).copied();
            // A level already raised holds until the battery is 3 points clear of it.
            let clear = |level: conditions::Level| {
                if kept == Some(level) { 3.0 } else { 0.0 }
            };
            let level = if *percent <= 10.0 + clear(conditions::Level::Critical) {
                conditions::Level::Critical
            } else if *percent <= 20.0 + clear(conditions::Level::Warning) {
                conditions::Level::Warning
            } else {
                return None;
            };
            Some(Found {
                subject: battery.clone(),
                level,
                detail: words::condition_battery(battery, *percent),
            })
        })
        .collect();
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Battery,
        &battery_found,
        None,
        now,
    )?;
    let busy_levels = conditions::levels(&transaction, machine, Kind::Busy)?;
    let mut busy_found = Vec::new();
    for (subject, series, kind) in [
        ("cpu", &cpu, limits::Kind::Cpu),
        ("memory", &memory, limits::Kind::Memory),
        ("load", &load, limits::Kind::Load),
        ("network", &traffic, limits::Kind::Network),
    ] {
        let pair = limits.get(kind);
        let seconds = held(kind);
        // Only the readings inside this kind's own time.
        let start = series.partition_point(|(at, _)| *at < now - seconds);
        if let Some(level) = ghostship_proto::conditions::busy_level_with(
            &series[start..],
            now,
            busy_levels.get(subject).copied(),
            pair.warning,
            pair.critical,
            seconds,
        ) {
            let latest = series.last().map_or(0.0, |(_, share)| *share);
            busy_found.push(Found {
                subject: subject.to_string(),
                level,
                detail: words::condition_busy(
                    subject,
                    latest,
                    pair.warning,
                    pair.critical,
                    limits.minutes(kind),
                ),
            });
        }
    }
    let covered: Vec<String> = ["cpu", "memory", "load", "network"]
        .map(String::from)
        .to_vec();
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Busy,
        &busy_found,
        Some(&covered),
        now,
    )?;
    transaction.commit()
}

/// Ghostship couldn't read its containers: the last good list stays (marked
/// old by its time) and the page says why (#520).
fn record_container_problem(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    why: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE machines SET containers_problem = ?3, last_seen = ?4
          WHERE id = ?1 AND ghostship_key = ?2",
        (machine, key.as_slice(), clean(why, 300), now),
    )? == 1)
}

fn record_containers(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    containers: &[Container],
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    let before: Vec<Container> = transaction
        .query_row(
            "SELECT containers FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let kept: Vec<Container> = containers
        .iter()
        .take(200)
        .map(|c| Container {
            protected: false,
            labels: Vec::new(),
            name: clean(&c.name, 100),
            image: clean(&c.image, 200),
            state: clean(&c.state, 20),
            status: clean(&c.status, 60),
            health: c.health.as_deref().map(|h| clean(h, 20)),
            ports: c.ports.iter().take(20).map(|p| clean(p, 60)).collect(),
        })
        .collect();
    let stored = transaction.execute(
        "UPDATE machines SET containers = ?3, containers_at = ?4, last_seen = ?4,
                containers_problem = NULL
          WHERE id = ?1 AND ghostship_key = ?2",
        (
            machine,
            key.as_slice(),
            serde_json::to_string(&kept).unwrap_or_else(|_| "[]".into()),
            now,
        ),
    )? == 1;
    if stored {
        // Containers in trouble (step 44e).
        let already = conditions::levels(&transaction, machine, conditions::Kind::Container)?;
        let mut found: Vec<conditions::Found> = kept
            .iter()
            .filter_map(|container| {
                let earlier = before.iter().find(|c| c.name == container.name);
                conditions::container_trouble(
                    earlier,
                    container,
                    already.contains_key(&container.name),
                )
            })
            .collect();
        let name = machine_name(&transaction, machine)?;
        let mut container_names: Vec<String> = kept.iter().map(|c| c.name.clone()).collect();
        // The watchdog (step 44e): only while online, when the gate matters.
        let online = transaction
            .query_row(
                "SELECT value FROM settings WHERE key = 'exposure'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .is_some_and(|exposure| exposure == "online");
        if online {
            let apps: Vec<conditions::GatedApp> = transaction
                .prepare("SELECT name, address, upstream FROM apps WHERE upstream != '' AND visibility != 'everyone'")?
                .query_map([], |row| {
                    Ok(conditions::GatedApp {
                        name: row.get(0)?,
                        address: row.get(1)?,
                        upstream: row.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let hostname: String = transaction.query_row(
                "SELECT hostname FROM machines WHERE id = ?1",
                [machine],
                |row| row.get(0),
            )?;
            // Only what the watchdog looked at this round is covered: one no
            // longer found is told as fixed; one no longer looked at (an app
            // deleted or opened to everyone) is dropped quietly.
            let watched = conditions::watchdog(&kept, true, &apps, &hostname);
            found.extend(watched.found);
            container_names.extend(watched.looked_at);
        }
        conditions::apply(
            &transaction,
            machine,
            &name,
            conditions::Kind::Container,
            &found,
            Some(&container_names),
            now,
        )?;
    }
    transaction.commit()?;
    Ok(stored)
}

/// What a Ghostship says it allows now, and until when it may be changed.
fn record_allowed(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    allowed: &[String],
    unlocked_until: Option<i64>,
    now: i64,
) -> rusqlite::Result<bool> {
    let allowed: Vec<String> = allowed
        .iter()
        .take(MAX_WORDS)
        .map(|word| clean(word, 30).replace(',', ""))
        .collect();
    let transaction = db.unchecked_transaction()?;
    let stored = transaction.execute(
        "UPDATE machines SET allowed = ?3, unlocked_until = ?4, last_seen = ?5
          WHERE id = ?1 AND ghostship_key = ?2",
        (
            machine,
            key.as_slice(),
            join_words(&allowed, MAX_ALLOWED_CHARS),
            unlocked_until,
            now,
        ),
    )? == 1;
    // Only this machine's own Ghostship (its key matched) can make its
    // inventory go (step 51).
    if stored && !allowed.iter().any(|word| word == "containers") {
        inventory::forget(&transaction, machine)?;
        crate::stacks::store::forget(&transaction, machine)?;
    }
    if stored && !allowed.iter().any(|word| word == "hostwatch") {
        host_watch_off(&transaction, machine, now)?;
    }
    // No longer checking services: what it found goes (step 52).
    if stored && !allowed.iter().any(|word| word == "services") {
        crate::network::ports::forget(&transaction, machine)?;
    }
    // No longer reading lldpd: where it was plugged in goes (Scanopy P5).
    if stored && !allowed.iter().any(|word| word == "lldp") {
        transaction.execute("DELETE FROM machine_lldp WHERE machine = ?1", [machine])?;
    }
    // No longer asking app ports: which app answered goes (Scanopy P3b).
    if stored && !allowed.iter().any(|word| word == "identify") {
        crate::network::ports::forget_identified(&transaction, machine)?;
    }
    if stored && !allowed.iter().any(|word| word == "units") {
        units::forget(&transaction, machine)?;
    }
    transaction.commit()?;
    Ok(stored)
}

fn machine_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Machine> {
    let allowed: String = row.get(7)?;
    let containers: Option<String> = row.get(11)?;
    let features: String = row.get(17)?;
    Ok(Machine {
        id: row.get(0)?,
        name: row.get(1)?,
        paired: row.get::<_, Option<Vec<u8>>>(2)?.is_some(),
        hostname: row.get(3)?,
        version: row.get(4)?,
        os: row.get(5)?,
        arch: row.get(6)?,
        allowed: allowed
            .split(',')
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect(),
        made_at: row.get(8)?,
        paired_at: row.get(9)?,
        last_seen: row.get(10)?,
        containers: containers
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default(),
        containers_at: row.get(12)?,
        unlocked_until: row.get(13)?,
        watcher: row.get(14)?,
        containers_problem: row.get(15)?,
        reach: row.get(16)?,
        features: features
            .split(',')
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

const MACHINE_COLUMNS: &str = "id, name, ghostship_key, hostname, version, os, arch, allowed, made_at, paired_at, last_seen, containers, containers_at, unlocked_until, watcher, containers_problem, reach, features";

pub fn list(db: &Connection) -> rusqlite::Result<Vec<Machine>> {
    db.prepare(&format!(
        "SELECT {MACHINE_COLUMNS} FROM machines ORDER BY name COLLATE NOCASE, id"
    ))?
    .query_map([], machine_from)?
    .collect()
}

pub fn get(db: &Connection, id: &str) -> rusqlite::Result<Option<Machine>> {
    db.query_row(
        &format!("SELECT {MACHINE_COLUMNS} FROM machines WHERE id = ?1"),
        [id],
        machine_from,
    )
    .optional()
}

/// Readings since `since`, oldest first.
pub fn readings(db: &Connection, machine: &str, since: i64) -> rusqlite::Result<Vec<Reading>> {
    readings_where(db, machine, since, "")
}

/// [`readings`] with more to ask of each row (a condition starting `AND`).
fn readings_where(
    db: &Connection,
    machine: &str,
    since: i64,
    more: &str,
) -> rusqlite::Result<Vec<Reading>> {
    db.prepare(&format!(
        "SELECT at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures, gpus, drives, swap_used, swap_total, network, disk_io, container_usage, cpu_cores, fans, batteries, pools, checks, updates_count, updates_security
           FROM machine_stats WHERE machine_id = ?1 AND at >= ?2 {more} ORDER BY at"
    ))?
    .query_map((machine, since), |row| {
        let disks: String = row.get(6)?;
        let temperatures: String = row.get(7)?;
        let gpus: String = row.get(8)?;
        let drives: String = row.get(9)?;
        let network: String = row.get(12)?;
        let disk_io: String = row.get(13)?;
        let container_usage: String = row.get(14)?;
        let cpu_cores: String = row.get(15)?;
        let fans: String = row.get(16)?;
        let batteries: String = row.get(17)?;
        let pools: String = row.get(18)?;
        let checks: String = row.get(19)?;
        let updates_count: i64 = row.get(20)?;
        let updates_security: i64 = row.get(21)?;
        Ok(Reading {
            at: row.get(0)?,
            cpu: row.get(1)?,
            memory_used: row.get(2)?,
            memory_total: row.get(3)?,
            load1: row.get(4)?,
            uptime: row.get(5)?,
            disks: serde_json::from_str(&disks).unwrap_or_default(),
            temperatures: serde_json::from_str(&temperatures).unwrap_or_default(),
            gpus: serde_json::from_str(&gpus).unwrap_or_default(),
            drives: serde_json::from_str(&drives).unwrap_or_default(),
            swap_used: row.get(10)?,
            swap_total: row.get(11)?,
            network: serde_json::from_str(&network).unwrap_or_default(),
            disk_io: serde_json::from_str(&disk_io).unwrap_or_default(),
            container_usage: serde_json::from_str(&container_usage).unwrap_or_default(),
            cpu_cores: serde_json::from_str(&cpu_cores).unwrap_or_default(),
            fans: serde_json::from_str(&fans).unwrap_or_default(),
            batteries: serde_json::from_str(&batteries).unwrap_or_default(),
            pools: serde_json::from_str(&pools).unwrap_or_default(),
            checks: serde_json::from_str(&checks).unwrap_or_default(),
            updates: u32::try_from(updates_count)
                .ok()
                .map(|count| ghostship_proto::Updates {
                    count,
                    security: u32::try_from(updates_security).unwrap_or(0),
                }),
        })
    })?
    .collect()
}

/// Readings since `since`, thinned to the first of each `bucket` seconds
/// (and always the newest), oldest first. A bucket of 1 keeps every reading.
pub fn readings_thinned(
    db: &Connection,
    machine: &str,
    since: i64,
    bucket: i64,
) -> rusqlite::Result<Vec<Reading>> {
    readings_between(db, machine, since, i64::MAX, bucket)
}

/// What a graph shows for each stretch of time it is thinned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pick {
    /// The stretch's average: a steady line (the usual).
    #[default]
    Average,
    /// The stretch's highest: a short spike still shows.
    Highest,
}

impl Pick {
    pub fn key(self) -> &'static str {
        match self {
            Pick::Average => "average",
            Pick::Highest => "highest",
        }
    }

    /// Anything not understood is the average.
    pub fn from_key(key: &str) -> Self {
        if key == "highest" {
            Pick::Highest
        } else {
            Pick::Average
        }
    }
}

/// [`readings_between`] with each stretch's processor, memory and load
/// replaced by that stretch's average or highest, instead of whichever
/// reading came first (which lost short spikes). The rest of each reading
/// (disks, temperatures) stays as that first reading had it.
pub fn readings_picked(
    db: &Connection,
    machine: &str,
    since: i64,
    until: i64,
    bucket: i64,
    pick: Pick,
) -> rusqlite::Result<Vec<Reading>> {
    let mut readings = readings_between(db, machine, since, until, bucket)?;
    let bucket = bucket.max(1);
    if bucket == 1 {
        return Ok(readings);
    }
    let (cpu, memory, load) = match pick {
        Pick::Average => ("AVG(cpu)", "AVG(memory_used)", "AVG(load1)"),
        Pick::Highest => ("MAX(cpu)", "MAX(memory_used)", "MAX(load1)"),
    };
    let rows: HashMap<i64, (f64, i64, f64)> = db
        .prepare(&format!(
            "SELECT at / ?3, {cpu}, CAST({memory} AS INTEGER), {load} FROM machine_stats
              WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4 GROUP BY at / ?3"
        ))?
        .query_map((machine, since, bucket, until), |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for reading in &mut readings {
        if let Some((cpu, memory, load)) = rows.get(&(reading.at / bucket)) {
            reading.cpu = *cpu;
            reading.memory_used = *memory;
            reading.load1 = *load;
        }
    }
    Ok(readings)
}

/// Like [`readings_thinned`], but only up to `until` (a window the viewer
/// picked).
pub fn readings_between(
    db: &Connection,
    machine: &str,
    since: i64,
    until: i64,
    bucket: i64,
) -> rusqlite::Result<Vec<Reading>> {
    let bucket = bucket.max(1);
    let at: Vec<i64> = db
        .prepare(
            "SELECT MIN(at) FROM machine_stats WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4
              GROUP BY at / ?3
             UNION
             SELECT MAX(at) FROM machine_stats WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4",
        )?
        .query_map((machine, since, bucket, until), |row| {
            row.get::<_, Option<i64>>(0)
        })?
        .filter_map(Result::transpose)
        .collect::<rusqlite::Result<_>>()?;
    if at.is_empty() {
        return Ok(Vec::new());
    }
    // The times are whole numbers from the database, so safe to list.
    let list = at.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    readings_where(db, machine, since, &format!("AND at IN ({list})"))
}

pub fn latest(db: &Connection, machine: &str) -> rusqlite::Result<Option<Reading>> {
    let at: Option<i64> = db.query_row(
        "SELECT MAX(at) FROM machine_stats WHERE machine_id = ?1",
        [machine],
        |row| row.get(0),
    )?;
    match at {
        Some(at) => Ok(readings(db, machine, at)?.into_iter().last()),
        None => Ok(None),
    }
}

pub fn days(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Day>> {
    db.prepare(
        "SELECT day, cpu_avg, cpu_max, memory_avg, disk_max, temp_max, gpu_temp_max FROM machine_stats_daily
          WHERE machine_id = ?1 ORDER BY day",
    )?
    .query_map([machine], |row| {
        Ok(Day {
            day: row.get(0)?,
            cpu_avg: row.get(1)?,
            cpu_max: row.get(2)?,
            memory_avg: row.get(3)?,
            disk_max: row.get(4)?,
            temp_max: row.get(5)?,
            gpu_temp_max: row.get(6)?,
        })
    })?
    .collect()
}

/// Removes a machine and everything kept about it. The name, for the log.
pub fn remove(db: &Connection, id: &str) -> rusqlite::Result<Option<String>> {
    let name: Option<String> = db
        .query_row("SELECT name FROM machines WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    if name.is_some() {
        // Its update rows go with it (ON DELETE CASCADE); its registry list
        // is only in memory.
        db.execute("DELETE FROM machines WHERE id = ?1", [id])?;
        registries::forget(id);
    }
    Ok(name)
}

/// Daily summaries for every finished day with readings, then readings older
/// than [`READINGS_DAYS`] and summaries older than [`SUMMARY_DAYS`] go.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let today = now - now.rem_euclid(DAY);
    type Row = (String, i64, f64, i64, i64, String, String, String);
    let rows: Vec<Row> = db
        .prepare(
            "SELECT machine_id, at, cpu, memory_used, memory_total, disks, temperatures, gpus
               FROM machine_stats WHERE at < ?1",
        )?
        .query_map([today], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    /// CPU total and high, memory share total, disk high, temperature high, GPU temperature high, readings.
    type Sums = (f64, f64, f64, f64, Option<f64>, Option<f64>, i64);
    let mut sums: HashMap<(String, i64), Sums> = HashMap::new();
    for (machine, at, cpu, used, total, disks, temperatures, gpus) in rows {
        let day = at - at.rem_euclid(DAY);
        let entry = sums
            .entry((machine, day))
            .or_insert((0.0, 0.0, 0.0, 0.0, None, None, 0));
        entry.0 += cpu;
        entry.1 = entry.1.max(cpu);
        #[allow(clippy::cast_precision_loss)]
        let memory = if total > 0 {
            used as f64 / total as f64
        } else {
            0.0
        };
        entry.2 += memory;
        let disks: Vec<Disk> = serde_json::from_str(&disks).unwrap_or_default();
        for disk in disks {
            if disk.total > 0 {
                #[allow(clippy::cast_precision_loss)]
                let share = disk.used as f64 / disk.total as f64;
                entry.3 = entry.3.max(share);
            }
        }
        let temperatures: Vec<Temperature> =
            serde_json::from_str(&temperatures).unwrap_or_default();
        for temperature in temperatures {
            let celsius = f64::from(temperature.celsius);
            entry.4 = Some(entry.4.map_or(celsius, |most| most.max(celsius)));
        }
        let gpus: Vec<Gpu> = serde_json::from_str(&gpus).unwrap_or_default();
        for celsius in gpus.iter().filter_map(|gpu| gpu.temperature) {
            let celsius = f64::from(celsius);
            entry.5 = Some(entry.5.map_or(celsius, |most| most.max(celsius)));
        }
        entry.6 += 1;
    }
    for ((machine, day), (cpu_sum, cpu_max, memory_sum, disk_max, temp_max, gpu_temp_max, count)) in
        sums
    {
        #[allow(clippy::cast_precision_loss)]
        let n = count.max(1) as f64;
        // A day is summed once, when it is over and all its readings are
        // still kept. Later runs leave it: by then the week's limit may have
        // deleted the start of that day, and summing the rest would replace
        // a right summary with a wrong one (#187).
        db.execute(
            "INSERT OR IGNORE INTO machine_stats_daily
                 (machine_id, day, cpu_avg, cpu_max, memory_avg, disk_max, temp_max, gpu_temp_max, readings)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            (
                machine,
                day,
                cpu_sum / n,
                cpu_max,
                memory_sum / n,
                disk_max,
                temp_max,
                gpu_temp_max,
                count,
            ),
        )?;
    }
    db.execute(
        "DELETE FROM machine_stats WHERE at < ?1",
        [now - READINGS_DAYS * DAY],
    )?;
    db.execute(
        "DELETE FROM machine_stats_daily WHERE day < ?1",
        [now - SUMMARY_DAYS * DAY],
    )?;
    usage::tidy(db, now)?;
    db.execute("DELETE FROM machine_codes WHERE expires_at <= ?1", [now])?;
    // Step 50b: Suricata's alerts past 30 days become counts, for every
    // machine (not only those that still report).
    crate::security::tidy(db, now)?;
    Ok(())
}

/// Every minute, machines not heard from for a while are noted (and
/// cleared once they answer). Starts a few minutes after Bottleship does, so
/// machines have time to connect again after a restart.
pub async fn watch_offline(db: Db) {
    tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    let mut minutely = tokio::time::interval(Duration::from_secs(60));
    minutely.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        minutely.tick().await;
        let now = crate::web::now();
        if let Err(error) = db.call(move |db| check_offline(db, now)).await {
            eprintln!("Bottleship couldn't check which machines answer: {error}");
        }
    }
}

/// Notes or clears "offline" for every paired machine.
pub fn check_offline(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let machines: Vec<(String, String, Option<i64>)> = {
        let mut statement =
            // Just paired: counted from then, not as never heard from.
            db.prepare("SELECT id, name, COALESCE(last_seen, paired_at) FROM machines WHERE ghostship_key IS NOT NULL")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, name, last_seen) in machines {
        let quiet = last_seen.is_none_or(|seen| seen < now - conditions::OFFLINE_SECONDS);
        let found = if quiet {
            vec![conditions::Found {
                subject: "machine".to_string(),
                level: conditions::Level::Critical,
                detail: words::CONDITION_OFFLINE.to_string(),
            }]
        } else {
            Vec::new()
        };
        let transaction = db.unchecked_transaction()?;
        conditions::apply(
            &transaction,
            &id,
            &name,
            conditions::Kind::Offline,
            &found,
            None,
            now,
        )?;
        transaction.commit()?;
    }
    Ok(())
}

/// Summarises and tidies once an hour, for as long as Bottleship runs.
pub async fn keep_tidy(db: Db) {
    let mut hourly = tokio::time::interval(Duration::from_secs(60 * 60));
    hourly.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        hourly.tick().await;
        let now = crate::web::now();
        if let Err(error) = db.call(move |db| tidy(db, now)).await {
            eprintln!("Bottleship couldn't tidy machines' stats: {error}");
        }
    }
}

mod live;
pub use live::*;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
