//! Intrusion alerts, Bottleship's side (step 50b, `f144`): what the Security
//! page shows, and which of Suricata's alerts go out as notifications.
//!
//! Ghostship's reports are stored by `crate::machines` (50a). After each,
//! [`after_report`] decides what is sent: an alert at or above the admin's
//! floor (high only by default), not muted, and not a repeat of the same
//! rule from the same source within the hour (that is counted on the first
//! one's row instead). At most [`PER_HOUR`] go out an hour in all. Suricata
//! stopping or coming back is told too. After [`KEEP_SECONDS`], alerts are
//! folded into counts per machine, rule and source address.
//!
//! Every text here came from Suricata's log through Ghostship: plain, capped,
//! but untrusted. Screens escape it (maud does); alerts defang it
//! (`crate::alerts::defanged`). None of it is for plugins, the API or tokens
//! ([`EventKind::is_admins_only`]).

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension};

use crate::events::{self, EventKind};

/// How long each alert is kept; after that, only counts.
pub const KEEP_SECONDS: i64 = 30 * 24 * 60 * 60;
/// The same rule from the same source within this long is a repeat:
/// counted, not sent again.
pub const REPEAT_SECONDS: i64 = 60 * 60;
/// Intrusion alerts sent an hour in all; the rest are only listed.
pub const PER_HOUR: i64 = 10;
/// Added to the hour's last intrusion alert.
pub const HELD_NOTE: &str = " (10 intrusion alerts this hour: more are only listed on the page)";
/// Packets dropped past this share (percent) is a warning.
pub const DROPS_WARNING_PERCENT: f64 = 1.0;
/// Rules older than this are a warning (the daily update isn't working).
pub const RULES_OLD_SECONDS: i64 = 7 * 24 * 60 * 60;
/// The longest reason for a mute.
pub const MAX_REASON_CHARS: usize = 200;
/// Alerts kept per machine at most; past that the oldest become counts
/// (a noisy network can't fill the database).
pub const MAX_ROWS: i64 = 100_000;
/// Counts kept per machine at most; past that the oldest lose their
/// address (they are added to the rule's count with no address).
pub const MAX_COUNT_ROWS: i64 = 20_000;
/// How long counts are kept.
pub const COUNTS_KEEP_SECONDS: i64 = 365 * 24 * 60 * 60;
/// A report this long after its Suricata stopped saying anything is stale.
pub const STALE_SECONDS: i64 = 10 * 60;
/// Ghostship's hour and Bottleship's can differ a little (when the report
/// went, the network): a first alert this close to an hour after the last
/// is a new hour's, not a repeat.
const REPEAT_SLACK: i64 = 60;
/// Rows a list on the page shows at most.
pub const SHOWN: i64 = 200;
/// The activity log's subject for changes on the Security page.
pub const LOG_SUBJECT: &str = "security";

/// From which of Suricata's severities alerts are sent (1 is the most
/// serious). Everything is listed on the page whatever the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Floor {
    /// Severity 1 only: the default, because Emerging Threats Open is noisy.
    High,
    /// 1 and 2.
    Medium,
    /// 1 to 3.
    Low,
    /// Every alert, with or without a severity.
    Everything,
}

impl Floor {
    pub const ALL: [Self; 4] = [Self::High, Self::Medium, Self::Low, Self::Everything];

    /// How a form sends it.
    pub fn key(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::Everything => "everything",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|floor| floor.key() == key)
    }

    fn stored(self) -> i64 {
        match self {
            Self::High => 1,
            Self::Medium => 2,
            Self::Low => 3,
            Self::Everything => 0,
        }
    }

    fn from_stored(stored: i64) -> Self {
        match stored {
            0 => Self::Everything,
            2 => Self::Medium,
            3 => Self::Low,
            _ => Self::High,
        }
    }

    /// Whether an alert of this severity is sent.
    pub fn includes(self, severity: i64) -> bool {
        match self {
            Self::Everything => true,
            floor => (1..=floor.stored()).contains(&severity),
        }
    }
}

/// The alert floor now.
pub fn floor(db: &Connection) -> rusqlite::Result<Floor> {
    let stored: Option<i64> = db
        .query_row(
            "SELECT floor FROM security_settings WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.map_or(Floor::High, Floor::from_stored))
}

pub fn set_floor(db: &Connection, floor: Floor) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO security_settings (id, floor) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET floor = excluded.floor",
        [floor.stored()],
    )?;
    Ok(())
}

/// What a mute is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuteWhat {
    /// One rule, by its number, from anywhere.
    Rule,
    /// A device on the network map, by its hardware address: every
    /// address it has.
    Device,
    /// An address the network map doesn't know.
    Address,
}

impl MuteWhat {
    pub fn key(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Device => "device",
            Self::Address => "address",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        [Self::Rule, Self::Device, Self::Address]
            .into_iter()
            .find(|what| what.key() == key)
    }
}

/// How long a mute lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuteFor {
    Day,
    Week,
    Good,
}

impl MuteFor {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Good];

    pub fn key(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Good => "good",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|length| length.key() == key)
    }

    /// When it ends; `None`: never.
    pub fn until(self, now: i64) -> Option<i64> {
        match self {
            Self::Day => Some(now + 24 * 60 * 60),
            Self::Week => Some(now + 7 * 24 * 60 * 60),
            Self::Good => None,
        }
    }
}

/// One mute in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mute {
    pub id: i64,
    pub what: MuteWhat,
    pub target: String,
    pub label: String,
    pub until: Option<i64>,
    pub reason: String,
    pub made_at: i64,
}

type MuteRow = (i64, String, String, String, Option<i64>, String, i64);

/// The mutes still in effect, newest first.
pub fn mutes(db: &Connection, now: i64) -> rusqlite::Result<Vec<Mute>> {
    let rows: Vec<MuteRow> = db
        .prepare(
            "SELECT id, what, target, label, until, reason, made_at FROM security_mutes
              WHERE until IS NULL OR until > ?1
              ORDER BY made_at DESC, id DESC",
        )?
        .query_map([now], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, what, target, label, until, reason, made_at)| {
            Some(Mute {
                id,
                what: MuteWhat::parse(&what)?,
                target,
                label,
                until,
                reason,
                made_at,
            })
        })
        .collect())
}

/// Mutes a rule, device or address (again, if it was: the new length and
/// reason replace the old). `false`: a target or reason that doesn't fit.
pub fn mute(
    db: &Connection,
    what: MuteWhat,
    target: &str,
    label: &str,
    length: MuteFor,
    reason: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let fits =
        !target.is_empty() && target.len() <= 64 && reason.chars().count() <= MAX_REASON_CHARS;
    if !fits {
        return Ok(false);
    }
    let label: String = label.chars().take(256).collect();
    db.execute(
        "INSERT INTO security_mutes (what, target, label, until, reason, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (what, target) DO UPDATE SET label = excluded.label,
             until = excluded.until, reason = excluded.reason, made_at = excluded.made_at",
        (what.key(), target, label, length.until(now), reason, now),
    )?;
    Ok(true)
}

/// Ends a mute. What it was, if there was one.
pub fn unmute(db: &Connection, id: i64, now: i64) -> rusqlite::Result<Option<Mute>> {
    let found = mutes(db, now)?.into_iter().find(|mute| mute.id == id);
    db.execute("DELETE FROM security_mutes WHERE id = ?1", [id])?;
    Ok(found)
}

/// Before an anomaly's name in a rule mute.
pub const ANOMALY_PREFIX: &str = "anomaly:";

/// What a rule is muted by: its number, or for an anomaly (they all have
/// number 0) `anomaly:` and its name.
pub fn rule_key(signature_id: i64, signature: &str) -> String {
    if signature_id == 0 {
        let name: String = signature.chars().take(56).collect();
        [ANOMALY_PREFIX, &name].concat()
    } else {
        signature_id.to_string()
    }
}

/// Whether an alert is muted now: its rule, or a device or address at
/// either end (`ends`: source and destination, with the device the network
/// map has for each).
pub fn muted(
    db: &Connection,
    rule: &str,
    ends: [(Option<&str>, Option<&str>); 2],
    now: i64,
) -> rusqlite::Result<bool> {
    let [(src_ip, src_device), (dest_ip, dest_device)] = ends;
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM security_mutes
                         WHERE (until IS NULL OR until > ?1)
                           AND ((what = 'rule' AND target = ?2)
                             OR (what = 'address' AND (target = ?3 OR target = ?4))
                             OR (what = 'device' AND (target = ?5 OR target = ?6))))",
        rusqlite::params![now, rule, src_ip, dest_ip, src_device, dest_device],
        |row| row.get(0),
    )
}

/// A device on the network map, as an alert names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub mac: String,
    /// The admin's name for it, else what its sources call it.
    pub name: Option<String>,
    /// Another device claims this address too. A muted device then mutes
    /// nothing at it: one machine could otherwise claim a muted device has
    /// another's address and silence alerts about it (#216).
    pub contested: bool,
}

/// Each address the network map knows, with its device: the Network page's
/// own list and names (`crate::network::list`, `Listed::shown_name`). The
/// newest device wins an address two have had. Only home addresses (private,
/// shared, unique local, link-local, or in the admin's home networks) name a
/// device: a global one can be claimed by anyone, so it never mutes (#216).
pub fn names(db: &Connection) -> rusqlite::Result<HashMap<String, Named>> {
    let mut found = HashMap::new();
    let mut devices = crate::network::list(db, None)?;
    devices.sort_by_key(|device| device.last_seen);
    for device in devices {
        for ip in &device.ips {
            let home = ip
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| crate::net::is_home_address(ip, crate::fetch::home_networks()));
            if !home {
                continue;
            }
            let contested = found
                .get(ip)
                .is_some_and(|before: &Named| before.contested || before.mac != device.mac);
            found.insert(
                ip.clone(),
                Named {
                    mac: device.mac.clone(),
                    name: device.shown_name().map(str::to_string),
                    contested,
                },
            );
        }
    }
    Ok(found)
}

/// What Bottleship knew before storing a report: the newest alert row, and
/// whether Suricata was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Before {
    last_id: i64,
    stopped: Option<bool>,
    /// The machine's alerts kept.
    rows: i64,
}

pub fn before(db: &Connection, machine: &str) -> rusqlite::Result<Before> {
    let last_id: i64 = db.query_row(
        "SELECT coalesce(max(id), 0) FROM security_alerts",
        [],
        |row| row.get(0),
    )?;
    Ok(Before {
        last_id,
        stopped: stopped(db, machine)?,
        rows: machine_rows(db, machine)?,
    })
}

fn stopped(db: &Connection, machine: &str) -> rusqlite::Result<Option<bool>> {
    db.query_row(
        "SELECT stopped FROM suricata_health WHERE machine_id = ?1",
        [machine],
        |row| row.get::<_, i64>(0).map(|stopped| stopped == 1),
    )
    .optional()
}

/// A row the report just added: id, kind, rule number and name, severity,
/// addresses, and times.
type NewRow = (
    i64,
    String,
    i64,
    String,
    i64,
    Option<String>,
    Option<String>,
    i64,
);

/// How an alert's severity is said in a notification.
fn severity_words(severity: i64) -> &'static str {
    match severity {
        1 => "a high-severity alert",
        2 => "a medium-severity alert",
        3 => "a low-severity alert",
        0 => "an alert with no severity",
        _ => "an information alert",
    }
}

/// After a machine's report is stored (in the same transaction): repeats
/// within the hour counted on the first one's row, alerts at or above the
/// floor sent (not muted, at most [`PER_HOUR`] an hour), Suricata stopping
/// or coming back told, and at most [`MAX_ROWS`] kept for the machine.
/// Alerts past 30 days are folded by [`tidy`], for every machine.
pub fn after_report(
    db: &Connection,
    machine: &str,
    before: &Before,
    now: i64,
) -> rusqlite::Result<()> {
    let fresh: Vec<NewRow> = db
        .prepare(
            "SELECT id, kind, signature_id, signature, severity, src_ip, dest_ip, times
               FROM security_alerts
              WHERE machine_id = ?1 AND id > ?2 AND while_away = 0
              ORDER BY id",
        )?
        .query_map((machine, before.last_id), |row| {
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
        .collect::<Result<_, _>>()?;
    let machine_name: String = db
        .query_row(
            "SELECT name FROM machines WHERE id = ?1",
            [machine],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default();
    if !fresh.is_empty() {
        let floor = floor(db)?;
        let names = names(db)?;
        for (id, kind, signature_id, signature, severity, src_ip, dest_ip, times) in fresh {
            // Ghostship groups repeats too, but one restarting forgets: the
            // first row of the hour keeps the count. Anomalies (all rule 0)
            // match by name. Only a first alert from this hour, never one
            // "from the future" (a clock stepped back).
            let earlier: Option<i64> = db
                .query_row(
                    "SELECT id FROM security_alerts
                      WHERE machine_id = ?1 AND kind = ?2 AND signature_id = ?3
                        AND (?3 != 0 OR signature = ?4)
                        AND src_ip IS ?5 AND while_away = 0 AND id < ?6
                        AND first_at > ?7 AND first_at <= ?8
                      ORDER BY id DESC LIMIT 1",
                    rusqlite::params![
                        machine,
                        kind,
                        signature_id,
                        signature,
                        src_ip,
                        id,
                        now - REPEAT_SECONDS + REPEAT_SLACK,
                        now,
                    ],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(earlier) = earlier {
                db.execute(
                    "UPDATE security_alerts SET times = min(times + ?3, 1000000000),
                         last_at = max(last_at, ?2)
                      WHERE id = ?1",
                    (earlier, now, times),
                )?;
                db.execute("DELETE FROM security_alerts WHERE id = ?1", [id])?;
                continue;
            }
            let mac = |ip: &Option<String>| {
                ip.as_deref()
                    .and_then(|ip| names.get(ip))
                    .filter(|device| !device.contested)
                    .map(|device| device.mac.as_str())
            };
            let is_muted = muted(
                db,
                &rule_key(signature_id, &signature),
                [
                    (src_ip.as_deref(), mac(&src_ip)),
                    (dest_ip.as_deref(), mac(&dest_ip)),
                ],
                now,
            )?;
            if !floor.includes(severity) || is_muted {
                continue;
            }
            // One machine can't use more than half of the hour's allowance
            // (#218): the rest is for the others.
            if !machine_has_room(machine, now) {
                continue;
            }
            let Some(room) = take_hour(db, now)? else {
                continue;
            };
            let machine_full = machine_took_one(machine, now) >= PER_MACHINE_HOUR;
            // No rule name or address in the subject: it is untrusted text,
            // and an alert service is outside Bottleship (review of 50a).
            // The page has the rest.
            let mut subject = format!(
                "Suricata flagged {} on {machine_name}. See Settings, Security.",
                severity_words(severity)
            );
            // The last one this hour, or this machine's last: say more are
            // held back (review of #225: the machine's cap was silent).
            let note = if room == Room::Last {
                Some(HELD_NOTE)
            } else if machine_full {
                Some(MACHINE_HELD_NOTE)
            } else {
                None
            };
            if let Some(note) = note {
                let keep = 200 - note.chars().count();
                subject = subject.chars().take(keep).collect::<String>() + note;
            }
            events::record(db, EventKind::IntrusionAlert, &subject, now)?;
        }
    }
    let after = stopped(db, machine)?;
    let told = match (before.stopped, after) {
        (Some(true), Some(false)) => Some(EventKind::SuricataBack),
        (Some(false) | None, Some(true)) => Some(EventKind::SuricataStopped),
        _ => None,
    };
    if let Some(kind) = told {
        events::record(db, kind, &machine_name, now)?;
    }
    // At most MAX_ROWS kept per machine: past that the oldest become
    // counts. Told once, when it is first reached.
    let kept = machine_rows(db, machine)?;
    if kept > MAX_ROWS {
        fold_matching(
            db,
            "SELECT id FROM security_alerts WHERE machine_id = ?1
              ORDER BY last_at, id LIMIT ?2",
            rusqlite::params![machine, kept - MAX_ROWS],
        )?;
    }
    if before.rows < MAX_ROWS && kept >= MAX_ROWS {
        let subject = format!(
            "Suricata's alerts on {machine_name} reached {MAX_ROWS}: the oldest are kept only as counts. See Settings, Security."
        );
        events::record(db, EventKind::IntrusionAlert, &subject, now)?;
    }
    Ok(())
}

/// How many alerts are kept for one machine.
fn machine_rows(db: &Connection, machine: &str) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT count(*) FROM security_alerts WHERE machine_id = ?1",
        [machine],
        |row| row.get(0),
    )
}

/// The machines whose alerts are at [`MAX_ROWS`], by name (the page says so).
pub fn full(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare(
        "SELECT m.name FROM machines m
          WHERE (SELECT count(*) FROM security_alerts a WHERE a.machine_id = m.id) >= ?1
          ORDER BY m.name",
    )?
    .query_map([MAX_ROWS], |row| row.get(0))?
    .collect()
}

/// Once an hour (`crate::machines::tidy`), for every machine: alerts older
/// than [`KEEP_SECONDS`] become counts, and mutes that ended go.
/// Counts older than a year go, and past [`MAX_COUNT_ROWS`] for a machine
/// the oldest lose their address. All in one transaction: a crash between
/// adding a count and deleting what it came from can't count twice.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let transaction = db.unchecked_transaction()?;
    fold(&transaction, now)?;
    transaction.execute(
        "DELETE FROM security_alert_counts WHERE last_at < ?1",
        [now - COUNTS_KEEP_SECONDS],
    )?;
    let crowded: Vec<(String, i64)> = transaction
        .prepare(
            "SELECT machine_id, count(*) FROM security_alert_counts
              GROUP BY machine_id HAVING count(*) > ?1",
        )?
        .query_map([MAX_COUNT_ROWS], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (machine, kept) in crowded {
        let oldest = "SELECT rowid FROM security_alert_counts
                       WHERE machine_id = ?1 AND src_ip != ''
                       ORDER BY last_at, rowid LIMIT ?2";
        // One more than over: room for the count with no address.
        let params = rusqlite::params![machine, kept - MAX_COUNT_ROWS + 1];
        transaction.execute(
            &format!(
                "INSERT INTO security_alert_counts (machine_id, signature_id, name_key, signature,
                     severity, src_ip, times, first_at, last_at)
                 SELECT machine_id, signature_id, name_key, signature, severity, '', times,
                        first_at, last_at
                   FROM security_alert_counts WHERE rowid IN ({oldest})
                 ON CONFLICT (machine_id, signature_id, name_key, src_ip) DO UPDATE SET
                     times = min(times + excluded.times, 1000000000000),
                     first_at = min(first_at, excluded.first_at),
                     last_at = max(last_at, excluded.last_at)"
            ),
            params,
        )?;
        transaction.execute(
            &format!("DELETE FROM security_alert_counts WHERE rowid IN ({oldest})"),
            params,
        )?;
    }
    transaction.execute(
        "DELETE FROM security_mutes WHERE until IS NOT NULL AND until <= ?1",
        [now],
    )?;
    transaction.commit()
}

/// Whether there is room for one more intrusion alert this hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Room {
    Yes,
    /// The last one this hour.
    Last,
}

/// The most intrusion alerts one machine may send in an hour: half of
/// [`PER_HOUR`].
const PER_MACHINE_HOUR: i64 = PER_HOUR / 2;

/// Per machine: when its hour began, and the alerts sent since.
type MachineHours = std::collections::HashMap<String, (i64, i64)>;
static MACHINE_HOURS: std::sync::LazyLock<std::sync::Mutex<MachineHours>> =
    std::sync::LazyLock::new(Default::default);

/// The machine's count of alerts this hour: (start, count), a fresh hour
/// when the old one is over or the clock stepped back.
fn machine_hour(hours: &MachineHours, machine: &str, now: i64) -> (i64, i64) {
    match hours.get(machine) {
        Some((start, told)) if now >= *start && now - start < 60 * 60 => (*start, *told),
        _ => (now, 0),
    }
}

/// Whether this machine may send another alert this hour.
fn machine_has_room(machine: &str, now: i64) -> bool {
    let hours = MACHINE_HOURS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    machine_hour(&hours, machine, now).1 < PER_MACHINE_HOUR
}

/// How many machines' hours are kept before the ended ones are let go.
/// There is one entry per machine (a handful), so this is only a guard.
const MACHINE_HOURS_KEPT: usize = 256;

/// Counts an alert the machine sent; gives its count this hour. Ended hours
/// are let go only once the map is large: tidying on every call let one
/// caller's clock wipe another machine's count, which broke tests that run
/// side by side with far-apart clocks (#343).
fn machine_took_one(machine: &str, now: i64) -> i64 {
    let mut hours = MACHINE_HOURS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (start, told) = machine_hour(&hours, machine, now);
    if hours.len() > MACHINE_HOURS_KEPT {
        hours.retain(|_, (began, _)| now >= *began && now - *began < 60 * 60);
    }
    hours.insert(machine.to_string(), (start, told + 1));
    told + 1
}

/// Said with a machine's last intrusion alert this hour.
const MACHINE_HELD_NOTE: &str =
    " More from this machine are held back until the hour is over (they are on the page).";

/// Counts one intrusion alert against the hour, if there is room. Like the
/// number rules' hour: the clock stepping back keeps the count.
fn take_hour(db: &Connection, now: i64) -> rusqlite::Result<Option<Room>> {
    let found: Option<(i64, i64)> = db
        .query_row(
            "SELECT hour_start, told FROM security_settings WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (start, told) = match found {
        Some((start, told)) if now < start => (now, told),
        Some((start, told)) if now - start < 60 * 60 => (start, told),
        _ => (now, 0),
    };
    if told >= PER_HOUR {
        db.execute(
            "UPDATE security_settings SET hour_start = ?1 WHERE id = 1",
            [start],
        )?;
        return Ok(None);
    }
    db.execute(
        "INSERT INTO security_settings (id, hour_start, told) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET hour_start = excluded.hour_start, told = excluded.told",
        (start, told + 1),
    )?;
    Ok(Some(if told + 1 == PER_HOUR {
        Room::Last
    } else {
        Room::Yes
    }))
}

/// Alerts older than [`KEEP_SECONDS`] become counts per machine, rule and
/// source address, then go.
pub fn fold(db: &Connection, now: i64) -> rusqlite::Result<()> {
    fold_matching(
        db,
        "SELECT id FROM security_alerts WHERE last_at < ?1",
        [now - KEEP_SECONDS],
    )
}

/// Folds the alerts whose ids `chosen` selects into counts, then deletes
/// them. `chosen` is one of this module's own queries, never typed text.
fn fold_matching(
    db: &Connection,
    chosen: &'static str,
    params: impl rusqlite::Params + Copy,
) -> rusqlite::Result<()> {
    // One count per machine, rule (anomalies by name) and source address,
    // with the name and severity of the newest alert.
    db.execute(
        &format!(
            "INSERT INTO security_alert_counts (machine_id, signature_id, name_key, signature,
                 severity, src_ip, times, first_at, last_at)
             SELECT machine_id, signature_id, name_key, signature, severity, src, times,
                    first_at, last_at FROM (
                 SELECT machine_id, signature_id,
                        CASE WHEN signature_id = 0 THEN signature ELSE '' END AS name_key,
                        signature, severity, coalesce(src_ip, '') AS src,
                        min(sum(times) OVER whole, 1000000000000) AS times,
                        min(first_at) OVER whole AS first_at,
                        max(last_at) OVER whole AS last_at,
                        row_number() OVER (whole ORDER BY last_at DESC, id DESC) AS newest
                   FROM security_alerts WHERE id IN ({chosen})
                 WINDOW whole AS (PARTITION BY machine_id, signature_id,
                     CASE WHEN signature_id = 0 THEN signature ELSE '' END,
                     coalesce(src_ip, '')))
              WHERE newest = 1
             ON CONFLICT (machine_id, signature_id, name_key, src_ip) DO UPDATE SET
                 times = min(times + excluded.times, 1000000000000),
                 first_at = min(first_at, excluded.first_at),
                 last_at = max(last_at, excluded.last_at),
                 signature = CASE WHEN excluded.last_at >= last_at
                                  THEN excluded.signature ELSE signature END,
                 severity = CASE WHEN excluded.last_at >= last_at
                                 THEN excluded.severity ELSE severity END"
        ),
        params,
    )?;
    db.execute(
        &format!("DELETE FROM security_alerts WHERE id IN ({chosen})"),
        params,
    )?;
    Ok(())
}

/// One alert as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    pub machine: String,
    pub anomaly: bool,
    pub first_at: i64,
    pub last_at: i64,
    pub times: i64,
    pub signature_id: i64,
    pub signature: String,
    pub category: String,
    pub severity: i64,
    pub proto: String,
    pub src_ip: Option<String>,
    pub src_port: Option<i64>,
    pub dest_ip: Option<String>,
    pub dest_port: Option<i64>,
    pub while_away: bool,
}

/// The newest alerts, last seen first; with `port`, only those to that
/// port (#75).
pub fn recent(db: &Connection, port: Option<u16>) -> rusqlite::Result<Vec<Recent>> {
    db.prepare(
        "SELECT m.name, a.kind, a.first_at, a.last_at, a.times, a.signature_id, a.signature,
                a.category, a.severity, a.proto, a.src_ip, a.src_port, a.dest_ip, a.dest_port,
                a.while_away
           FROM security_alerts a JOIN machines m ON m.id = a.machine_id
          WHERE ?2 IS NULL OR a.dest_port = ?2
          ORDER BY a.last_at DESC, a.id DESC LIMIT ?1",
    )?
    .query_map(rusqlite::params![SHOWN, port], |row| {
        Ok(Recent {
            machine: row.get(0)?,
            anomaly: row.get::<_, String>(1)? == "anomaly",
            first_at: row.get(2)?,
            last_at: row.get(3)?,
            times: row.get(4)?,
            signature_id: row.get(5)?,
            signature: row.get(6)?,
            category: row.get(7)?,
            severity: row.get(8)?,
            proto: row.get(9)?,
            src_ip: row.get(10)?,
            src_port: row.get(11)?,
            dest_ip: row.get(12)?,
            dest_port: row.get(13)?,
            while_away: row.get::<_, i64>(14)? == 1,
        })
    })?
    .collect()
}

/// One rule, over every alert kept and every count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByRule {
    pub signature_id: i64,
    /// Its name, as last seen.
    pub signature: String,
    pub severity: i64,
    pub times: i64,
    pub last_at: i64,
}

/// With `port`, only the alerts kept to that port: counts have no port,
/// so they are left out (#75).
pub fn by_rule(db: &Connection, port: Option<u16>) -> rusqlite::Result<Vec<ByRule>> {
    db.prepare(
        "SELECT signature_id, signature, severity, sum(times), max(last_at) FROM (
             SELECT signature_id,
                    CASE WHEN signature_id = 0 THEN signature ELSE '' END AS name_key,
                    signature, severity, times, last_at FROM security_alerts
              WHERE ?2 IS NULL OR dest_port = ?2
             UNION ALL
             SELECT signature_id, name_key, signature, severity, times, last_at
               FROM security_alert_counts WHERE ?2 IS NULL)
          GROUP BY signature_id, name_key
          ORDER BY max(last_at) DESC, signature_id, name_key LIMIT ?1",
    )?
    .query_map(rusqlite::params![SHOWN, port], |row| {
        Ok(ByRule {
            signature_id: row.get(0)?,
            signature: row.get(1)?,
            severity: row.get(2)?,
            times: row.get(3)?,
            last_at: row.get(4)?,
        })
    })?
    .collect()
}

/// One source address, over every alert kept and every count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByDevice {
    /// `None`: alerts with no address (from a summary of time away).
    pub src_ip: Option<String>,
    pub rules: i64,
    pub times: i64,
    pub last_at: i64,
}

/// With `port`, only the alerts kept to that port (as [`by_rule`]).
pub fn by_device(db: &Connection, port: Option<u16>) -> rusqlite::Result<Vec<ByDevice>> {
    db.prepare(
        "SELECT src_ip, count(DISTINCT signature_id), sum(times), max(last_at) FROM (
             SELECT coalesce(src_ip, '') AS src_ip, signature_id, times, last_at
               FROM security_alerts WHERE ?2 IS NULL OR dest_port = ?2
             UNION ALL
             SELECT src_ip, signature_id, times, last_at FROM security_alert_counts
              WHERE ?2 IS NULL)
          GROUP BY src_ip ORDER BY max(last_at) DESC, src_ip LIMIT ?1",
    )?
    .query_map(rusqlite::params![SHOWN, port], |row| {
        let ip: String = row.get(0)?;
        Ok(ByDevice {
            src_ip: (!ip.is_empty()).then_some(ip),
            rules: row.get(1)?,
            times: row.get(2)?,
            last_at: row.get(3)?,
        })
    })?
    .collect()
}

/// A port as the Security page's `port=` takes it: a whole number from 1
/// to 65535, else nothing (#75).
pub fn parse_port(typed: &str) -> Option<u16> {
    typed.trim().parse::<u16>().ok().filter(|port| *port != 0)
}

/// Devices an open door's summary names at most.
pub const DOOR_TOP: usize = 3;

/// One device in an open door's summary: its address, its name from the
/// network map if it has one, and how many alerts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoorDevice {
    pub ip: String,
    pub name: Option<String>,
    pub times: i64,
}

/// "Did anyone use an open door?" (#75, `f144`): what Suricata flagged on
/// one machine aimed at one port, over the alerts kept (the last
/// [`KEEP_SECONDS`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDoor {
    /// Alerts, with their repeats.
    pub times: i64,
    /// Devices they came from (by the network map's device, else address).
    pub devices: usize,
    /// The busiest few, most alerts first.
    pub top: Vec<DoorDevice>,
    pub last_at: Option<i64>,
}

/// What Suricata flagged to `port` as seen by `machine`'s own Ghostship in
/// the last 30 days, or `None` if Suricata never reported from that
/// machine. Matched by port and machine only: Bottleship doesn't know a
/// machine's own addresses, and an app published on every address can be
/// reached on any of them.
///
/// Only alerts count: Bottleship keeps no record of connections (that is
/// the privacy rule of step 50), so a connection no rule flagged isn't
/// here. Alerts folded into counts (after 30 days, or early on a machine
/// with 100,000 kept) have no port, so they aren't either.
pub fn open_door(
    db: &Connection,
    machine: &str,
    port: u16,
    names: &HashMap<String, Named>,
    now: i64,
) -> rusqlite::Result<Option<OpenDoor>> {
    let watched: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM suricata_health WHERE machine_id = ?1)",
        [machine],
        |row| row.get(0),
    )?;
    if !watched {
        return Ok(None);
    }
    // The machine's own addresses, when its Ghostship says them (#81): only
    // alerts aimed at one of them count, never those it sent itself (its
    // own outgoing connections to the same port number, or, on a mirror
    // port, other devices' traffic). Without them, every alert counts.
    let own: Vec<String> = db
        .query_row(
            "SELECT own_addresses FROM machines WHERE id = ?1",
            [machine],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    let rows: Vec<(Option<String>, Option<String>, i64, i64)> = db
        .prepare(
            "SELECT src_ip, dest_ip, min(sum(times), 1000000000000), max(last_at)
               FROM security_alerts
              WHERE machine_id = ?1 AND dest_port = ?2 AND last_at >= ?3
              GROUP BY src_ip, dest_ip",
        )?
        .query_map(
            rusqlite::params![machine, port, now - KEEP_SECONDS],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?
        .collect::<Result<_, _>>()?;
    let is_own = |ip: &Option<String>| ip.as_ref().is_some_and(|ip| own.contains(ip));
    let rows: Vec<(Option<String>, i64, i64)> = rows
        .into_iter()
        .filter(|(src, dest, _, _)| own.is_empty() || (is_own(dest) && !is_own(src)))
        .map(|(src, _, times, last_at)| (src, times, last_at))
        .collect();
    let mut door = OpenDoor {
        times: 0,
        devices: 0,
        top: Vec::new(),
        last_at: None,
    };
    // One entry per device: the network map's (by hardware address) when
    // it knows the address, else the address itself.
    let mut by_device: HashMap<String, (DoorDevice, i64)> = HashMap::new();
    for (ip, times, last_at) in rows {
        door.times = door.times.saturating_add(times);
        door.last_at = door.last_at.max(Some(last_at));
        let Some(ip) = ip else { continue };
        let named = names.get(&ip);
        let key = named.map_or_else(|| ip.clone(), |named| named.mac.clone());
        let entry = by_device.entry(key).or_insert_with(|| {
            (
                DoorDevice {
                    ip: ip.clone(),
                    name: named.and_then(|named| named.name.clone()),
                    times: 0,
                },
                last_at,
            )
        });
        entry.0.times = entry.0.times.saturating_add(times);
        entry.1 = entry.1.max(last_at);
    }
    door.devices = by_device.len();
    let mut devices: Vec<(DoorDevice, i64)> = by_device.into_values().collect();
    // Most alerts first, then the latest, then by address (steady order).
    devices.sort_by(|(a, a_last), (b, b_last)| {
        b.times
            .cmp(&a.times)
            .then(b_last.cmp(a_last))
            .then(a.ip.cmp(&b.ip))
    });
    door.top = devices
        .into_iter()
        .take(DOOR_TOP)
        .map(|(device, _)| device)
        .collect();
    Ok(Some(door))
}

/// A rule's name as last seen, for the mute form: looked up directly, not
/// only among the rules the page shows.
pub fn rule_name(db: &Connection, signature_id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT signature FROM (
             SELECT signature, last_at FROM security_alerts WHERE signature_id = ?1
             UNION ALL
             SELECT signature, last_at FROM security_alert_counts WHERE signature_id = ?1)
          ORDER BY last_at DESC LIMIT 1",
        [signature_id],
        |row| row.get(0),
    )
    .optional()
}

/// Suricata's health on one machine, from its latest report.
#[derive(Debug, Clone, PartialEq)]
pub struct Health {
    pub machine: String,
    pub at: i64,
    pub stopped: bool,
    /// No report for over [`STALE_SECONDS`]: its state isn't known.
    pub stale: bool,
    pub packets: u64,
    pub dropped_percent: f64,
    pub rules_loaded: Option<i64>,
    /// How old the rules are now, in seconds, if Suricata said.
    pub rules_age: Option<i64>,
    pub more: i64,
    pub refused: i64,
}

impl Health {
    pub fn drops_warning(&self) -> bool {
        self.dropped_percent > DROPS_WARNING_PERCENT
    }

    pub fn rules_warning(&self) -> bool {
        self.rules_age.is_some_and(|age| age > RULES_OLD_SECONDS)
    }
}

type HealthRow = (
    String,
    i64,
    i64,
    i64,
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    i64,
    i64,
);

/// Each machine Suricata reported from, by name, as of `now`.
pub fn health(db: &Connection, now: i64) -> rusqlite::Result<Vec<Health>> {
    let rows: Vec<HealthRow> = db
        .prepare(
            "SELECT m.name, h.at, h.stopped, h.packets, h.kernel_drops, h.capture_drops,
                    h.rules_loaded, h.rules_age, h.more, h.refused
               FROM suricata_health h JOIN machines m ON m.id = h.machine_id
              ORDER BY m.name",
        )?
        .query_map([], |row| {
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
            ))
        })?
        .collect::<Result<_, _>>()?;
    let count = |n: i64| u64::try_from(n).unwrap_or(0);
    Ok(rows
        .into_iter()
        .map(
            |(machine, at, stopped, packets, kernel, capture, loaded, age, more, refused)| {
                let reported = ghostship_proto::SuricataHealth {
                    packets: count(packets),
                    kernel_drops: count(kernel),
                    capture_drops: count(capture),
                    ..ghostship_proto::SuricataHealth::default()
                };
                Health {
                    machine,
                    at,
                    stopped: stopped == 1,
                    stale: now - at > STALE_SECONDS,
                    packets: reported.packets,
                    dropped_percent: reported.dropped_percent(),
                    rules_loaded: loaded,
                    rules_age: age.map(|age| age.saturating_add((now - at).max(0))),
                    more,
                    refused,
                }
            },
        )
        .collect())
}

/// A reason as typed, without control characters or space around it.
pub fn clean_reason(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| !ghostship_proto::invisible(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// The activity log's words for a change on the page.
pub fn floor_log(floor: Floor) -> String {
    ["alert floor set to ", floor.key()].concat()
}

pub fn mute_log(
    mute: MuteWhat,
    label: &str,
    target: &str,
    length: MuteFor,
    reason: &str,
) -> String {
    let length = match length {
        MuteFor::Day => "for a day",
        MuteFor::Week => "for a week",
        MuteFor::Good => "for good",
    };
    format!(
        "muted {} {label} ({target}) {length}; reason: {reason}",
        mute.key()
    )
}

pub fn unmute_log(mute: &Mute) -> String {
    format!(
        "unmuted {} {} ({})",
        mute.what.key(),
        mute.label,
        mute.target
    )
}

/// What a Co-Admin did, in a few words for the Admin's alert: no rule,
/// device, address or reason (an alert, and a program token that hears
/// `co_admin_action`, are outside Bottleship). The activity log has the rest.
pub fn mute_action(what: MuteWhat, length: MuteFor) -> String {
    let what = match what {
        MuteWhat::Rule => "a rule",
        MuteWhat::Device | MuteWhat::Address => "a device",
    };
    let length = match length {
        MuteFor::Day => "for a day",
        MuteFor::Week => "for a week",
        MuteFor::Good => "for good",
    };
    format!("muted {what} {length}")
}

pub fn unmute_action(what: MuteWhat) -> &'static str {
    match what {
        MuteWhat::Rule => "unmuted a rule",
        MuteWhat::Device | MuteWhat::Address => "unmuted a device",
    }
}

pub fn floor_action(floor: Floor) -> String {
    ["set the alert floor to ", floor.key()].concat()
}

pub fn co_admin_words(co_admin: &str, action: &str) -> String {
    format!("{co_admin} changed the Security page ({action}). See the activity log.")
}

#[cfg(test)]
mod tests;
