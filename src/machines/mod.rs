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
pub mod crypt;
pub mod drive_attributes;
pub mod drive_limits;
pub mod drive_notes;
pub mod drives;
mod filling;
pub mod host_details;
pub mod host_file;
pub mod host_live;
pub mod hostwatch;
pub mod hours;
pub mod inventory;
pub mod limits;
pub mod links;
pub mod map;
pub mod notes;
pub mod own_update;
pub mod own_update_run;
pub mod own_update_words;
pub mod portainer;
pub mod portainer_words;
pub mod progress;
pub mod range;
pub mod reach;
pub mod registries;
pub mod system_words;
pub mod table;
mod told;
pub mod units;
pub mod update_window;
pub mod updates;
pub mod usage;
pub mod waiting_limits;
pub mod words;

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use ghostship_proto::drives::{DrivesRead, FileState, MAX_DRIVES};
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
/// The most allow words read from one hello (Ghostship's list grows with the
/// container work, so there is room to spare).
pub const MAX_WORDS: usize = 64;
pub use ghostship_proto::MAX_FEATURES;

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
    /// What Ghostship found at a socket it may not open (#549), as the JSON it
    /// sent after the reason; kept apart so the sentence stays short.
    pub containers_problem_facts: Option<String>,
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

    /// Whether its Ghostship said that it runs with an old file, to be
    /// replaced by the one Bottleship shows.
    pub fn old_file(&self) -> bool {
        self.features
            .iter()
            .any(|feature| feature == ghostship_proto::FEATURE_OLD_FILE)
    }

    /// Whether AppArmor keeps its Ghostship off the system bus (#683): it
    /// said so at its Hello, or a refusal did since.
    pub fn bus_blocked(&self) -> bool {
        self.features
            .iter()
            .any(|feature| feature == ghostship_proto::FEATURE_BUS_BLOCKED)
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
    /// The 5 and 15 minute load averages; `None` in a reading made before they
    /// were kept.
    pub load5: Option<f64>,
    pub load15: Option<f64>,
    /// File cache and buffers in bytes; `None` when Ghostship did not say.
    pub memory_cache: Option<i64>,
    pub uptime: i64,
    pub disks: Vec<Disk>,
    pub temperatures: Vec<Temperature>,
    pub gpus: Vec<Gpu>,
    /// Drive health from SMART (step 49d-3).
    pub drives: Vec<Drive>,
    /// How the file they come from was; `None` from an older Ghostship, or
    /// when the host gives no drive health. When it was not read, `drives`
    /// are the ones last read.
    pub drives_read: Option<DrivesRead>,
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
    /// A thinned stretch's whole-host traffic and disk speed, summed per
    /// reading first and then averaged or maxed, so a total never shows a
    /// speed that did not happen ([`readings_picked`] only).
    pub totals: Option<RateTotals>,
}

/// Bytes a second across every interface and every disk.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RateTotals {
    pub receive: f64,
    pub send: f64,
    pub read: f64,
    pub write: f64,
}

impl Reading {
    /// Disk bytes read and written a second across every disk.
    pub fn disk_total(&self) -> Option<(f64, f64)> {
        self.totals.map(|t| (t.read, t.write)).or_else(|| {
            (!self.disk_io.is_empty()).then(|| {
                self.disk_io.iter().fold((0.0, 0.0), |(r, w), d| {
                    (r + d.read as f64, w + d.write as f64)
                })
            })
        })
    }

    /// Traffic in and out across every interface: the picked totals when
    /// this reading stands for a stretch, else this reading's own sum.
    pub fn network_total(&self) -> Option<(f64, f64)> {
        self.totals.map(|t| (t.receive, t.send)).or_else(|| {
            (!self.network.is_empty()).then(|| {
                self.network.iter().fold((0.0, 0.0), |(i, o), n| {
                    (i + n.receive as f64, o + n.send as f64)
                })
            })
        })
    }

    /// Read and write speed across every disk, the same way.
    pub fn disk_io_total(&self) -> Option<(f64, f64)> {
        self.totals.map(|t| (t.read, t.write)).or_else(|| {
            (!self.disk_io.is_empty()).then(|| {
                self.disk_io.iter().fold((0.0, 0.0), |(r, w), d| {
                    (r + d.read as f64, w + d.write as f64)
                })
            })
        })
    }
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
    waiting_limits::take(db, &id, name, now)?;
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

/// A refusal in AppArmor's words says what a Ghostship older than this check
/// didn't (#683). Kept with the host's features, so its next Hello, after the
/// line is added, takes it away again.
pub fn note_bus_blocked(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE machines SET features = CASE WHEN features = '' THEN ?2 ELSE features || ',' || ?2 END
          WHERE id = ?1 AND instr(',' || features || ',', ',' || ?2 || ',') = 0",
        (machine, ghostship_proto::FEATURE_BUS_BLOCKED),
    )?;
    Ok(())
}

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
                last_seen = NULL, containers = NULL, containers_at = NULL, containers_problem = NULL, containers_problem_facts = NULL, unlocked_until = NULL,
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
    waiting_limits::take(&transaction, machine, &clean(&intro.hostname, 60), now)?;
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
        details,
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
        .take(MAX_FEATURES)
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
            join_words(&features, ghostship_proto::MAX_FEATURES_LENGTH),
        ),
    )? == 1;
    // No longer allowed while it was away: its inventory goes (step 51).
    if stored && !allowed.iter().any(|word| word == "containers") {
        inventory::forget(&transaction, machine)?;
        crate::stacks::store::forget(&transaction, machine)?;
        forget_container_list(&transaction, machine)?;
    }
    // What kind of machine it is (nothing from an older one: the old stays).
    if stored && let Some(details) = details {
        transaction.execute(
            "UPDATE machines SET details = ?2 WHERE id = ?1",
            (machine, host_details::to_text(details)),
        )?;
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
    // No longer listing virtual machines: the list goes (S4).
    if stored && !allowed.iter().any(|word| word == "vms") {
        transaction.execute("DELETE FROM machine_vms WHERE machine = ?1", [machine])?;
    }
    // No longer reading switches: which port each device was on goes (S2).
    if stored && !allowed.iter().any(|word| word == "snmp") {
        crate::network::switches::forget(&transaction, machine)?;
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
        if features.iter().take(crate::machines::MAX_FEATURES).any(|word| word == ghostship_proto::FEATURE_NAMES))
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
                seen_ago: Some(0),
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
        if features.iter().take(crate::machines::MAX_FEATURES).any(|word| word == ghostship_proto::FEATURE_SECURITY));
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

/// An alert, or repeats of one, as the Map counts it.
#[derive(Debug, PartialEq, Eq)]
struct Attack {
    /// Its ends that aren't the machine itself, the source first.
    ends: Vec<std::net::IpAddr>,
    what: String,
    times: i64,
}

/// Every alert and repeat of a report. A repeat names only its source, so the
/// destination comes from the row it adds to.
fn attacks(
    db: &Connection,
    machine: &str,
    report: &ghostship_proto::SecurityReport,
) -> rusqlite::Result<Vec<Attack>> {
    use ghostship_proto::{MAX_SECURITY_EVENTS, MAX_SECURITY_REPEATS, MAX_SECURITY_TEXT};
    // The machine's own addresses: a public one is not where an alert came from.
    let own: Vec<std::net::IpAddr> = crate::uptime::on_host::own_addresses(db, machine)?
        .lines()
        .filter_map(|line| line.parse::<std::net::IpAddr>().ok())
        .map(|address| address.to_canonical())
        .collect();
    let ends = |texts: [&str; 2]| -> Vec<std::net::IpAddr> {
        texts
            .into_iter()
            .filter_map(|text| text.parse::<std::net::IpAddr>().ok())
            .map(|address| address.to_canonical())
            .filter(|address| !own.contains(address))
            .collect()
    };
    let mut found = Vec::new();
    for repeat in report.repeats.iter().take(MAX_SECURITY_REPEATS) {
        let destination: Option<String> = db
            .query_row(
                "SELECT dest_ip FROM security_alerts
                 WHERE machine_id = ?1 AND kind = ?2 AND signature_id = ?3
                   AND src_ip IS ?4 AND while_away = 0
                   AND (?3 != 0 OR signature = ?5)
                 ORDER BY id DESC LIMIT 1",
                rusqlite::params![
                    machine,
                    security_kind(repeat.kind),
                    i64::try_from(repeat.signature_id).unwrap_or(i64::MAX),
                    security_ip(&repeat.src_ip),
                    clean(&repeat.signature, MAX_SECURITY_TEXT),
                ],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        found.push(Attack {
            ends: ends([&repeat.src_ip, destination.as_deref().unwrap_or_default()]),
            what: repeat.signature.clone(),
            times: i64::from(repeat.times.min(1_000_000)),
        });
    }
    for event in report.events.iter().take(MAX_SECURITY_EVENTS) {
        found.push(Attack {
            ends: ends([&event.src_ip, &event.dest_ip]),
            what: event.signature.clone(),
            times: 1,
        });
    }
    Ok(found)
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
    // For the Map's Attacks (#517), read before this report adds its rows.
    for attack in attacks(&transaction, machine, report)? {
        crate::streams::events::note_ends(
            crate::streams::events::Kind::Attack,
            &attack.ends,
            &attack.what,
            attack.times,
        );
    }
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
// One argument for each part of the message, and the database and clock.
#[allow(clippy::too_many_arguments)]
fn record_update(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    update: &ghostship_proto::AwayUpdate,
    keeps_mark: bool,
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    if !seen(&transaction, machine, key, now)? {
        return Ok(false);
    }
    // Sent again (a dropped link leaves a Ghostship unsure it arrived).
    if already_recorded(db, machine, update.request) {
        transaction.commit()?;
        return Ok(true);
    }
    let outcome = update.outcome;
    let name: String = transaction.query_row(
        "SELECT name FROM machines WHERE id = ?1",
        [machine],
        |row| row.get(0),
    )?;
    let container = clean(&update.container, 128);
    let message = clean(&update.message, 300);
    crate::auth::record_system_change(
        &transaction,
        now,
        crate::auth::Event::SettingChanged,
        words::LOG_SUBJECT,
        (&name, &message),
        None,
    )?;
    // Made current: nothing newer waits until a check says so again, which
    // may be a day away. Not when it was made again on the image it had.
    if !keeps_mark
        && matches!(
            outcome,
            ghostship_proto::UpdateOutcome::Updated | ghostship_proto::UpdateOutcome::UpToDate
        )
    {
        transaction.execute(
            "UPDATE container_updates SET state = 'current' WHERE machine_id = ?1 AND container = ?2",
            (machine, &container),
        )?;
    }
    let remade = update
        .request
        .is_some_and(|request| was_remake(machine, request));
    updates::note_outcome(
        &transaction,
        machine,
        &container,
        outcome,
        remade,
        keeps_mark,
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
    recorded(db, machine, update.request);
    Ok(true)
}

/// The requests lately sent that make a container again rather than update
/// it (a Recreate, an Edit), by machine.
static REMAKES: std::sync::LazyLock<Mutex<VecDeque<(String, u64)>>> =
    std::sync::LazyLock::new(Mutex::default);

fn note_remake(machine: &str, request: u64) {
    let mut remakes = REMAKES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    remakes.push_back((machine.to_string(), request));
    while remakes.len() > 200 {
        remakes.pop_front();
    }
}

fn was_remake(machine: &str, request: u64) -> bool {
    REMAKES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|(of, id)| of == machine && *id == request)
}

/// The request ids of the update results lately written down, by database
/// and machine.
type Recorded = HashMap<(std::path::PathBuf, String), VecDeque<u64>>;
static RECORDED: std::sync::LazyLock<Mutex<Recorded>> = std::sync::LazyLock::new(Mutex::default);

fn already_recorded(db: &Connection, machine: &str, request: Option<u64>) -> bool {
    let (Some(request), Some(path)) = (request, db.path()) else {
        return false;
    };
    RECORDED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&(path.into(), machine.to_string()))
        .is_some_and(|ids| ids.contains(&request))
}

fn recorded(db: &Connection, machine: &str, request: Option<u64>) {
    let (Some(request), Some(path)) = (request, db.path()) else {
        return;
    };
    let mut recorded = RECORDED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let ids = recorded
        .entry((path.into(), machine.to_string()))
        .or_default();
    ids.push_back(request);
    while ids.len() > 100 {
        ids.pop_front();
    }
}

/// A machine's summaries of time away are accepted [`AWAY_MOST`] times in
/// this long: the one after a reconnection, and what settled just after it.
const AWAY_EVERY: Duration = Duration::from_secs(10 * 60);
const AWAY_MOST: usize = 3;

/// Per machine: the summaries taken lately (when, which), and the ids lately
/// stored.
type Aways = HashMap<String, (VecDeque<(Instant, u64)>, VecDeque<u64>)>;
static AWAYS: std::sync::LazyLock<Mutex<Aways>> = std::sync::LazyLock::new(Mutex::default);

enum AwayGate {
    Store,
    AlreadyStored,
    TooSoon,
}

/// Whether to store a summary: once per id, and only so many in a while per
/// machine. Storing takes a place at once (under the lock), so several
/// connections at the same moment can't all pass.
fn away_gate(machine: &str, id: u64) -> AwayGate {
    let mut aways = AWAYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (taken, stored) = aways.entry(machine.to_string()).or_default();
    if stored.contains(&id) {
        return AwayGate::AlreadyStored;
    }
    taken.retain(|(at, _)| at.elapsed() < AWAY_EVERY);
    // The same one, still being stored, or too many.
    if taken.len() >= AWAY_MOST || taken.iter().any(|(_, one)| *one == id) {
        return AwayGate::TooSoon;
    }
    taken.push_back((Instant::now(), id));
    AwayGate::Store
}

fn away_stored(machine: &str, id: u64) {
    let mut aways = AWAYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_, ids) = aways.entry(machine.to_string()).or_default();
    ids.push_back(id);
    while ids.len() > 10 {
        ids.pop_front();
    }
}

/// A disk, sensor or container in an away summary, set against what
/// Bottleship has already told of it.
struct AwayCondition {
    kind: conditions::Kind,
    /// As the live readings keep it, with how bad it is by this machine's own
    /// limits. `None`: under them, so not a problem here.
    found: Option<conditions::Found>,
    /// The level already told, if it was.
    kept: Option<conditions::Level>,
}

impl AwayCondition {
    /// Not told before, or worse than what was.
    fn news(&self) -> Option<&conditions::Found> {
        self.found
            .as_ref()
            .filter(|found| self.kept.is_none_or(|kept| found.level > kept))
    }
}

/// The condition an away item is about. `None`: not one Bottleship keeps
/// (host watch, Suricata).
fn away_condition(
    db: &Connection,
    machine: &str,
    limits: &limits::Limits,
    item: &ghostship_proto::AwayItem,
) -> rusqlite::Result<Option<AwayCondition>> {
    use conditions::{Found, Kind, Level};
    use ghostship_proto::AwayKind;
    let (kind, subject) = match item.kind {
        AwayKind::Disk { .. } => (Kind::Disk, clean(&item.subject, 60)),
        AwayKind::Temperature { .. } => (Kind::Temperature, clean(&item.subject, 60)),
        AwayKind::Container { .. } => (Kind::Container, clean(&item.subject, 100)),
        _ => return Ok(None),
    };
    let kept = conditions::levels(db, machine, kind)?
        .get(&subject)
        .copied();
    let judged = match item.kind {
        AwayKind::Disk { percent } => ghostship_proto::conditions::disk_level_with(
            percent,
            kept,
            limits.disk.warning,
            limits.disk.critical,
        )
        .map(|level| (level, words::condition_disk(&subject, percent))),
        AwayKind::Temperature { celsius } => {
            // The host already saw it held; here only the limits differ.
            let margin = if kept.is_some() {
                f64::from(ghostship_proto::conditions::HOT_MARGIN)
            } else {
                0.0
            };
            let reading = f64::from(celsius);
            if reading >= limits.hot.critical {
                Some(Level::Critical)
            } else if reading >= limits.hot.warning - margin {
                Some(Level::Warning)
            } else {
                None
            }
            .map(|level| (level, words::condition_hot(&subject, celsius)))
        }
        AwayKind::Container { trouble } => {
            Some((item.worst, words::condition_trouble(&subject, trouble)))
        }
        _ => None,
    };
    Ok(Some(AwayCondition {
        kind,
        found: judged.map(|(level, detail)| Found {
            subject,
            level,
            detail,
        }),
        kept,
    }))
}

/// What happened while a machine's Ghostship couldn't reach Bottleship
/// (step 44e): one activity entry for the whole time, in Bottleship's words
/// from Ghostship's facts, and one alert (within the machine's hourly limit)
/// for what is news. A disk, sensor or container already told of, and no
/// worse, stays out of it; a new or worse one is in it if it is still so or
/// got critical (a warning that came and went is only in the activity log).
/// Anything else is in the alert, which goes out if something is still wrong
/// or got critical. Updates that finished meanwhile are in the same entry; their
/// alerts go out only for updates Bottleship asked for, like live ones. Only
/// for the machine whose key this connection proved.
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
    let limits = limits::get(&transaction, machine)?;
    let longest = 366 * 24 * 60 * 60;
    let mut lines: Vec<words::AwayLine> = Vec::new();
    // What the alert says, whether that is worth one, and the conditions it
    // tells of as still so (with when each began).
    let mut news: Vec<words::AwayLine> = Vec::new();
    let mut worth_an_alert = false;
    let mut still_so: Vec<(conditions::Kind, conditions::Found, i64)> = Vec::new();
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
        let mut line = words::AwayLine {
            detail,
            level: item.worst,
            times: item.times.min(10_000),
            still: item.still,
        };
        match away_condition(&transaction, machine, &limits, item)? {
            Some(condition) => {
                if let Some(found) = &condition.found {
                    line.level = found.level;
                }
                // One that is over again is worth it only if it got critical.
                if let Some(found) = condition.news()
                    && (item.still || found.level == Level::Critical)
                {
                    worth_an_alert = true;
                    news.push(line.clone());
                    if item.still {
                        let began = now - item.first_ago.clamp(0, longest);
                        still_so.push((condition.kind, found.clone(), began));
                    }
                }
            }
            None => {
                worth_an_alert |= line.still || line.level == Level::Critical;
                news.push(line.clone());
            }
        }
        lines.push(line);
    }
    if intrusions > 0 {
        let line = words::AwayLine {
            detail: words::away_intrusions(intrusions),
            level: intrusion_level,
            times: 1,
            still: false,
        };
        worth_an_alert |= line.level == Level::Critical;
        news.push(line.clone());
        lines.push(line);
    }
    let updates: Vec<&ghostship_proto::AwayUpdate> = summary
        .updates
        .iter()
        .take(ghostship_proto::MAX_AWAY_UPDATES)
        .filter(|update| words::container_name_ok(&update.container))
        // One already written down as it happened isn't again.
        .filter(|update| !already_recorded(db, machine, update.request))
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
    // News, or an update put back or broken: one alert for the whole summary.
    worth_an_alert |= updates.iter().any(|update| {
        matches!(
            update.outcome,
            ghostship_proto::UpdateOutcome::PutBack | ghostship_proto::UpdateOutcome::Broken
        )
    });
    if worth_an_alert {
        // About one ongoing problem and nothing else: its later "fixed" is
        // matched to it, as for one told as it happened. Otherwise the host
        // alone, which the alert then opens.
        let about = match still_so.as_slice() {
            [(kind, found, _)] if news.len() == 1 && update_words.is_empty() => {
                conditions::thing(machine, *kind, &found.subject)
            }
            _ => [crate::events::HOST, machine].concat(),
        };
        conditions::alert_as(
            &transaction,
            machine,
            &name,
            crate::events::EventKind::MachineWarning,
            &words::away_summary(&name, seconds, now, &news, &update_words),
            &about,
            false,
            now,
        )?;
        for (kind, found, began) in &still_so {
            conditions::told(&transaction, machine, *kind, found, *began, now)?;
        }
    }
    transaction.commit()?;
    for update in &updates {
        recorded(db, machine, update.request);
    }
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
    let mut drives: Vec<Drive> = stats
        .drives
        .iter()
        .take(MAX_DRIVES)
        .map(clean_drive)
        .collect();
    // However many a report says, only so many attributes are kept.
    let mut room = ghostship_proto::MAX_ATTRIBUTES_TOTAL;
    for drive in &mut drives {
        drive.attributes.truncate(room);
        room -= drive.attributes.len();
    }
    let drives_read = stats.drives_read;
    if drives_read.is_some_and(|read| read.state != FileState::Read) {
        carry_over(db, machine, &mut drives, now)?;
    }
    // The attribute tables go to their own table, an hour apart; a reading
    // keeps only what it always did.
    // (Only the rows that are failed or to watch stay in the reading, so a
    // drive's verdict can name its reason everywhere without the table.)
    let stored: Vec<Drive> = drives
        .iter()
        .map(|drive| Drive {
            attributes: drive
                .attributes
                .iter()
                .filter(|row| drive_attributes::tells(row))
                .cloned()
                .collect(),
            partial: false,
            ..drive.clone()
        })
        .collect();
    let number = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    let network: Vec<NetworkRate> = stats
        .network
        .iter()
        .take(ghostship_proto::MAX_RATES)
        .map(|rate| NetworkRate {
            name: clean(&rate.name, 30),
            receive: rate.receive,
            send: rate.send,
            signal: rate.signal.filter(|dbm| (-120..=0).contains(dbm)),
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
            busy: rate
                .busy
                .filter(|busy| busy.is_finite())
                .map(|busy| busy.clamp(0.0, 100.0)),
            wait: rate
                .wait
                .filter(|wait| wait.is_finite())
                .map(|wait| wait.clamp(0.0, 3_600_000.0)),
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
            network_missing: usage.network_missing,
            disk_read: usage.disk_read,
            disk_write: usage.disk_write,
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
    // The longer averages are kept only when they are real numbers.
    let longer = |at: usize| {
        stats
            .load
            .get(at)
            .copied()
            .filter(|load| load.is_finite())
            .map(|load| f64::from(load.max(0.0)))
    };
    let (load5, load15) = (longer(1), longer(2));
    let memory_cache = stats
        .memory_cache
        .map(|cache| number(cache.min(stats.memory_total)));
    let before = told::last_reading(db, machine)?;
    db.execute(
        "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures, gpus, drives, swap_used, swap_total, network, disk_io, container_usage, cores, cpu_cores, fans, batteries, pools, checks, updates_count, updates_security, load5, load15, memory_cache, drives_read)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28)",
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
            serde_json::to_string(&stored).unwrap_or_else(|_| "[]".into()),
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
            load5,
            load15,
            memory_cache,
            drives_read.and_then(|read| serde_json::to_string(&read).ok()),
        ],
    )?;
    told::tell_restart(db, machine, before, number(stats.uptime_seconds), now)?;
    told::tell_security(db, machine, stats.updates, now)?;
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
    for drive in &drives {
        drive_attributes::keep(db, machine, drive, now)?;
    }
    check_readings(
        db,
        machine,
        &Latest {
            disks: &disks,
            drives: &drives,
            drives_read,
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

/// While the host's drive reader gives nothing new, the drives stay as they
/// were last read: a failing drive must not drop off the page and out of the
/// alerts because the reader stopped too. Their age says how old that is, and
/// their temperature is left out (it would draw a line that was not
/// measured). `drives` are the ones this report has all the same (eMMC).
fn carry_over(
    db: &Connection,
    machine: &str,
    drives: &mut Vec<Drive>,
    now: i64,
) -> rusqlite::Result<()> {
    let last: Option<(i64, String)> = db
        .query_row(
            "SELECT at, drives FROM machine_stats WHERE machine_id = ?1 ORDER BY at DESC LIMIT 1",
            [machine],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((at, json)) = last else {
        return Ok(());
    };
    let since = u64::try_from(now.saturating_sub(at)).unwrap_or(0);
    for drive in serde_json::from_str::<Vec<Drive>>(&json).unwrap_or_default() {
        if drives.len() < MAX_DRIVES && !drives.iter().any(|now| now.device == drive.device) {
            drives.push(Drive {
                temperature: None,
                age: Some(drive.age.unwrap_or(0).saturating_add(since)),
                // Not a table of this hour.
                partial: true,
                ..drive
            });
        }
    }
    Ok(())
}

/// How long the host's drive reader must have failed before it is told: its
/// timer runs hourly, and a host that was off overnight has an old file until
/// the first run.
const READER_FAILED_SECONDS: i64 = 90 * 60;

/// Whether the host's drive reader has failed for [`READER_FAILED_SECONDS`],
/// by the readings kept (this one too). Once told, it stays until it works.
fn reader_failed(
    db: &Connection,
    machine: &str,
    read: Option<DrivesRead>,
    now: i64,
) -> rusqlite::Result<bool> {
    if read.is_none_or(|read| read.state == FileState::Read) {
        return Ok(false);
    }
    if conditions::levels(db, machine, conditions::Kind::Drive)?
        .contains_key(conditions::DRIVE_READER)
    {
        return Ok(true);
    }
    // A little further back, so a reading that old is there to be found.
    let (first, worked): (Option<i64>, bool) = db.query_row(
        "SELECT MIN(at), COALESCE(MAX(json_extract(drives_read, '$.state') = 'read'), 0)
           FROM machine_stats
          WHERE machine_id = ?1 AND at >= ?2 AND at <= ?3 AND drives_read IS NOT NULL",
        (machine, now - READER_FAILED_SECONDS - 10 * 60, now),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(!worked && first.is_some_and(|first| first <= now - READER_FAILED_SECONDS))
}

/// One drive as kept: names cleaned, numbers held to what a drive could say.
fn clean_drive(drive: &Drive) -> Drive {
    let short = |text: &Option<String>| {
        text.as_deref()
            .map(|text| clean(text, 40))
            .filter(|text| !text.is_empty())
    };
    Drive {
        device: clean(&drive.device, 60),
        model: clean(&drive.model, 80),
        firmware: short(&drive.firmware),
        form_factor: short(&drive.form_factor),
        protocol: short(&drive.protocol),
        link: short(&drive.link),
        link_most: short(&drive.link_most),
        temperature: drive
            .temperature
            .filter(|n| n.is_finite())
            .map(|n| n.clamp(-50.0, 200.0)),
        available_spare: drive.available_spare.map(|n| n.min(100)),
        attributes: drive
            .attributes
            .iter()
            .take(ghostship_proto::MAX_ATTRIBUTES)
            .map(|row| ghostship_proto::Attribute {
                name: clean(&row.name, 40),
                raw_text: row.raw_text.as_deref().map(|text| clean(text, 40)),
                ..row.clone()
            })
            .collect(),
        ..drive.clone()
    }
}

/// What is wrong with a drive, if anything: SMART's own "failing", an NVMe
/// critical warning, or sectors it can't read. Reallocated sectors alone
/// are only shown on the page: many old drives have a few and run for years.
pub fn drive_trouble(drive: &Drive) -> Option<(conditions::Level, String)> {
    drive_trouble_named(drive, None)
}

/// How an alert names a drive: its owner's name when it has one, then the
/// device and model.
fn drive_trouble_name(drive: &Drive, label: Option<&str>) -> String {
    match (
        label.filter(|label| !label.is_empty()),
        drive.model.is_empty(),
    ) {
        (Some(label), true) => format!("{label} ({})", drive.device),
        (Some(label), false) => format!("{label} ({}, {})", drive.device, drive.model),
        (None, true) => drive.device.clone(),
        (None, false) => format!("{} ({})", drive.device, drive.model),
    }
}

/// [`drive_trouble`], naming the drive the way its owner does when it has a
/// name: "Backup Disk (/dev/sdb, ST4000DM)".
pub fn drive_trouble_named(
    drive: &Drive,
    label: Option<&str>,
) -> Option<(conditions::Level, String)> {
    use conditions::Level;
    let name = drive_trouble_name(drive, label);
    if drive.passed == Some(false) {
        return Some((Level::Critical, words::condition_drive_failing(&name)));
    }
    if drive.critical_warning.is_some_and(|bits| bits != 0) {
        return Some((Level::Critical, words::condition_drive_warning(&name)));
    }
    // A failed attribute in the table (one to watch is only shown, like
    // reallocated sectors: many old drives carry a few for years).
    if let Some((row, drive_attributes::Status::Failed)) =
        drive_attributes::worst(&drive.attributes)
    {
        return Some((
            Level::Critical,
            words::condition_drive_attribute(&name, &words::attribute_reason(row)),
        ));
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
    drives_read: Option<DrivesRead>,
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
        drives_read,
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
    // An archived drive raises nothing (its old alert clears: it is still
    // among the names this report covered).
    let notes = drive_notes::all(&transaction, machine)?;
    let own_limits = drive_limits::all(&transaction, machine)?;
    let mut drive_found: Vec<Found> = drives
        .iter()
        .filter(|drive| !drive_notes::archived(&notes, drive))
        .filter_map(|drive| {
            let label = drive_notes::of(&notes, drive).map(|note| note.label.as_str());
            // Without the readings an admin's own limit still covers (#593).
            let judged = drive_limits::judge(drive, &own_limits, now);
            let trouble = drive_trouble_named(&judged.drive, label).or_else(|| {
                let (limit, count) = judged.passed.first()?;
                Some((
                    conditions::Level::Warning,
                    words::condition_drive_limit(
                        &drive_trouble_name(drive, label),
                        &words::reading_name(limit.key.id, &limit.key.name),
                        *count,
                        limit.most,
                    ),
                ))
            });
            // Else a critical count that grew over the last day is a warning
            // (a steady count, even above 0, is not; nor is one that is
            // still within its limit).
            let (level, detail) = trouble.or_else(|| {
                let (row, was) = drive_attributes::grew(&transaction, machine, drive, now, |row| {
                    judged.holds_back(row)
                })
                .ok()
                .flatten()?;
                Some((
                    conditions::Level::Warning,
                    words::condition_drive_growing(
                        &drive_trouble_name(drive, label),
                        &words::attribute_name(&row),
                        was,
                        drive_attributes::counted(&row),
                    ),
                ))
            })?;
            Some(Found {
                subject: drive.device.clone(),
                level,
                detail,
            })
        })
        .collect();
    let mut drive_names: Vec<String> = drives.iter().map(|drive| drive.device.clone()).collect();
    // The reader itself: told when it has failed for a while, else a drive
    // could go bad with nobody looking.
    if let Some(read) = drives_read {
        drive_names.push(conditions::DRIVE_READER.to_string());
        if reader_failed(&transaction, machine, drives_read, now)? {
            drive_found.push(Found {
                subject: conditions::DRIVE_READER.to_string(),
                level: conditions::Level::Warning,
                detail: words::condition_drive_reader(read.state).to_string(),
            });
        }
    }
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
    // The facts about a refused socket go in their own column: the sentence
    // alone fits its limit, and neither is cut in the middle of the facts.
    let (sentence, facts) =
        ghostship_proto::trouble::separate(&clean(why, ghostship_proto::trouble::MAX_PROBLEM));
    let facts = facts.filter(|json| json.chars().count() <= 900);
    Ok(db.execute(
        "UPDATE machines SET containers_problem = ?3, containers_problem_facts = ?5, last_seen = ?4
          WHERE id = ?1 AND ghostship_key = ?2",
        (machine, key.as_slice(), clean(&sentence, 300), now, facts),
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
            oom_killed: c.oom_killed,
            pod: c
                .pod
                .as_deref()
                .map(|pod| clean(pod, 100))
                .filter(|pod| !pod.is_empty()),
            protected: c.protected,
            labels: c
                .labels
                .iter()
                .take(ghostship_proto::labels::KEYS.len())
                .map(|(key, value)| {
                    (
                        clean(key, 20),
                        clean(value, ghostship_proto::labels::MAX_VALUE),
                    )
                })
                .collect(),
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
                containers_problem = NULL, containers_problem_facts = NULL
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
        forget_container_list(&transaction, machine)?;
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
    // No longer listing virtual machines: the list goes (S4).
    if stored && !allowed.iter().any(|word| word == "vms") {
        transaction.execute("DELETE FROM machine_vms WHERE machine = ?1", [machine])?;
    }
    // No longer reading switches: which port each device was on goes (S2).
    if stored && !allowed.iter().any(|word| word == "snmp") {
        crate::network::switches::forget(&transaction, machine)?;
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

/// The short list the host pages and the Hosts table read goes with the
/// inventory, so a switched-off host shows no containers as running (#520).
fn forget_container_list(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE machines SET containers = NULL, containers_at = NULL,
                containers_problem = NULL, containers_problem_facts = NULL
          WHERE id = ?1",
        [machine],
    )?;
    Ok(())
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
        containers_problem_facts: row.get(18)?,
        reach: row.get(16)?,
        features: features
            .split(',')
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

const MACHINE_COLUMNS: &str = "id, name, ghostship_key, hostname, version, os, arch, allowed, made_at, paired_at, last_seen, containers, containers_at, unlocked_until, watcher, containers_problem, reach, features, containers_problem_facts";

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
    let mut found: Vec<Reading> = db.prepare(&format!(
        "SELECT at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures, gpus, drives, swap_used, swap_total, network, disk_io, container_usage, cpu_cores, fans, batteries, pools, checks, updates_count, updates_security, load5, load15, memory_cache, drives_read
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
        let drives_read: Option<String> = row.get(25)?;
        let updates_count: i64 = row.get(20)?;
        let updates_security: i64 = row.get(21)?;
        Ok(Reading {
            at: row.get(0)?,
            cpu: row.get(1)?,
            memory_used: row.get(2)?,
            memory_total: row.get(3)?,
            load1: row.get(4)?,
            load5: row.get(22)?,
            load15: row.get(23)?,
            memory_cache: row.get(24)?,
            uptime: row.get(5)?,
            disks: serde_json::from_str(&disks).unwrap_or_default(),
            temperatures: serde_json::from_str(&temperatures).unwrap_or_default(),
            gpus: serde_json::from_str(&gpus).unwrap_or_default(),
            drives: serde_json::from_str(&drives).unwrap_or_default(),
            drives_read: drives_read.and_then(|json| serde_json::from_str(&json).ok()),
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
            totals: None,
        })
    })?
    .collect::<rusqlite::Result<_>>()?;
    // An archived drive is left out of every reading, so no page counts it.
    let notes = drive_notes::all(db, machine)?;
    if notes.iter().any(|note| note.archived) {
        for reading in &mut found {
            reading
                .drives
                .retain(|drive| !drive_notes::archived(&notes, drive));
        }
    }
    Ok(found)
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

/// A stretch's 5 and 15 minute load and file cache, when any reading had them.
type Longer = (Option<f64>, Option<f64>, Option<f64>);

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

    /// The SQL that picks `value` over a stretch.
    fn sql(self, value: &str) -> String {
        match self {
            Pick::Average => format!("AVG({value})"),
            Pick::Highest => format!("MAX({value})"),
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

/// The processor, memory and load of a stretch: what Status, Graphs draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Basic {
    pub at: i64,
    pub cpu: f64,
    pub memory_used: f64,
    pub memory_total: i64,
    pub load1: f64,
}

/// The averages [`readings_picked`] would give for those three, oldest first,
/// ending at the newest reading. Nothing else of a reading is read: a week of
/// every disk, sensor and container took seconds (Safari tests, 2026-12-23).
pub fn basics(
    db: &Connection,
    machine: &str,
    since: i64,
    until: i64,
    bucket: i64,
) -> rusqlite::Result<Vec<Basic>> {
    // With one MIN in the query, SQLite takes `memory_total` from that row.
    let rows: Vec<(Basic, i64)> = db
        .prepare(
            "SELECT MIN(at), AVG(cpu), AVG(memory_used), memory_total, AVG(load1),
                    (SELECT MAX(at) FROM machine_stats
                      WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4)
               FROM machine_stats
              WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4
              GROUP BY at / ?3 ORDER BY 1",
        )?
        .query_map((machine, since, bucket.max(1), until), |row| {
            let basic = Basic {
                at: row.get(0)?,
                cpu: row.get(1)?,
                memory_used: row.get(2)?,
                memory_total: row.get(3)?,
                load1: row.get(4)?,
            };
            Ok((basic, row.get(5)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let newest = rows
        .last()
        .filter(|(last, newest)| *newest > last.at)
        .map(|(last, newest)| Basic {
            at: *newest,
            ..*last
        });
    Ok(rows
        .into_iter()
        .map(|(basic, _)| basic)
        .chain(newest)
        .collect())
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
    // The longer load averages and the file cache the same way. A stretch
    // with none of them (readings from before they were kept) stays `None`.
    let more: HashMap<i64, Longer> = db
        .prepare(&format!(
            "SELECT at / ?3, {}, {}, {} FROM machine_stats
              WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4 GROUP BY at / ?3",
            pick.sql("load5"),
            pick.sql("load15"),
            pick.sql("memory_cache"),
        ))?
        .query_map((machine, since, bucket, until), |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    // Swap, and each interface, disk and sensor by name, the same way, so
    // a short burst of traffic or heat still shows on a long chart.
    let swap: HashMap<i64, i64> = db
        .prepare(&format!(
            "SELECT at / ?3, CAST({} AS INTEGER) FROM machine_stats
              WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4 GROUP BY at / ?3",
            pick.sql("swap_used")
        ))?
        .query_map((machine, since, bucket, until), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let named = |column: &str,
                 first: &str,
                 second: Option<&str>,
                 // The worst case is the low end (a battery): the lowest
                 // instead of the highest.
                 low: bool|
     -> rusqlite::Result<HashMap<(i64, String), (f64, f64)>> {
        let choose = |value: &str| match (pick, low) {
            (Pick::Highest, true) => format!("MIN({value})"),
            _ => pick.sql(value),
        };
        let one = choose(&format!("json_extract(item.value, '$.{first}')"));
        let two = second.map_or("0".to_string(), |second| {
            choose(&format!("json_extract(item.value, '$.{second}')"))
        });
        db.prepare(&format!(
            "SELECT at / ?3, json_extract(item.value, '$.name'), {one}, {two}
               FROM machine_stats, json_each(machine_stats.{column}) AS item
              WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4 AND json_valid(machine_stats.{column})
              GROUP BY 1, 2"
        ))?
        .query_map((machine, since, bucket, until), |row| {
            Ok((
                (
                    row.get(0)?,
                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                ),
                (
                    row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                    row.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                ),
            ))
        })?
        .collect()
    };
    // Whole-host totals: summed per reading first, then picked, so the
    // highest is a total that really happened.
    let sum = |column: &str, field: &str| {
        format!(
            "CASE WHEN json_valid({column}) THEN (SELECT SUM(json_extract(item.value, '$.{field}')) FROM json_each({column}) AS item) END"
        )
    };
    let totals: HashMap<i64, RateTotals> = db
        .prepare(&format!(
            "SELECT slot, {}, {}, {}, {} FROM (
                SELECT at / ?3 AS slot, {} AS receive, {} AS send, {} AS read, {} AS write
                  FROM machine_stats WHERE machine_id = ?1 AND at >= ?2 AND at <= ?4)
              GROUP BY slot",
            pick.sql("receive"),
            pick.sql("send"),
            pick.sql("read"),
            pick.sql("write"),
            sum("network", "receive"),
            sum("network", "send"),
            sum("disk_io", "read"),
            sum("disk_io", "write"),
        ))?
        .query_map((machine, since, bucket, until), |row| {
            let value = |at: usize| row.get::<_, Option<f64>>(at).map(Option::unwrap_or_default);
            Ok((
                row.get(0)?,
                RateTotals {
                    receive: value(1)?,
                    send: value(2)?,
                    read: value(3)?,
                    write: value(4)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let network = named("network", "receive", Some("send"), false)?;
    let disk_io = named("disk_io", "read", Some("write"), false)?;
    let disk_time = named("disk_io", "busy", Some("wait"), false)?;
    let heat = named("temperatures", "celsius", None, false)?;
    let graphics = named("gpus", "busy_percent", Some("temperature"), false)?;
    let graphics_more = named("gpus", "memory_used", Some("power_watts"), false)?;
    let fans = named("fans", "rpm", None, false)?;
    let batteries = named("batteries", "percent", None, true)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    for reading in &mut readings {
        let slot = reading.at / bucket;
        reading.totals = totals.get(&slot).copied();
        if let Some(used) = swap.get(&slot) {
            reading.swap_used = *used;
        }
        if let Some((load5, load15, cache)) = more.get(&slot) {
            reading.load5 = *load5;
            reading.load15 = *load15;
            reading.memory_cache = cache.map(|cache| cache as i64);
        }
        for rate in &mut reading.network {
            if let Some((receive, send)) = network.get(&(slot, rate.name.clone())) {
                rate.receive = *receive as u64;
                rate.send = *send as u64;
            }
        }
        for rate in &mut reading.disk_io {
            if let Some((read, write)) = disk_io.get(&(slot, rate.name.clone())) {
                rate.read = *read as u64;
                rate.write = *write as u64;
            }
            if let Some((busy, wait)) = disk_time.get(&(slot, rate.name.clone())) {
                rate.busy = rate.busy.map(|_| *busy as f32);
                rate.wait = rate.wait.map(|_| *wait as f32);
            }
        }
        for sensor in &mut reading.temperatures {
            if let Some((celsius, _)) = heat.get(&(slot, sensor.name.clone())) {
                sensor.celsius = *celsius as f32;
            }
        }
        for gpu in &mut reading.gpus {
            let key = (slot, gpu.name.clone());
            if let Some((busy, heat)) = graphics.get(&key) {
                gpu.busy_percent = gpu.busy_percent.map(|_| *busy as f32);
                gpu.temperature = gpu.temperature.map(|_| *heat as f32);
            }
            if let Some((memory, power)) = graphics_more.get(&key) {
                gpu.memory_used = gpu.memory_used.map(|_| *memory as u64);
                gpu.power_watts = gpu.power_watts.map(|_| *power as f32);
            }
        }
        for fan in &mut reading.fans {
            if let Some((rpm, _)) = fans.get(&(slot, fan.name.clone())) {
                fan.rpm = *rpm as u32;
            }
        }
        for battery in &mut reading.batteries {
            if let Some((percent, _)) = batteries.get(&(slot, battery.name.clone())) {
                battery.percent = *percent as f32;
            }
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
    // Before the old readings go: the month's charts are drawn from these.
    hours::tidy(db, now)?;
    filling::look(db, now)?;
    db.execute(
        "DELETE FROM machine_stats WHERE at < ?1",
        [now - READINGS_DAYS * DAY],
    )?;
    db.execute(
        "DELETE FROM machine_stats_daily WHERE day < ?1",
        [now - SUMMARY_DAYS * DAY],
    )?;
    usage::tidy(db, now)?;
    own_update::tidy(db, now)?;
    drive_attributes::tidy(db, now - SUMMARY_DAYS * DAY)?;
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
