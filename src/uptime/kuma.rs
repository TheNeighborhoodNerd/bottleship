//! Importing checks from Uptime Kuma (#486), asked for on 2026-12-06:
//! an import from Uptime Kuma, under Status.
//!
//! Kuma 2.x has no export page, so its own database file (`kuma.db`) is
//! read; Kuma 1.x's JSON backup is read too. Both are somebody's upload:
//! the database through [`crate::upload_db`] (read-only, defensive, limits),
//! the JSON into a typed list that keeps only what is read here. Kuma's
//! passwords, tokens, keys, headers and bodies are never read: only whether
//! they are set (`length(...) > 0` in SQL; a `bool` from the JSON at once).
//!
//! What each check becomes ([`plan`]):
//!
//! - an HTTP or keyword check: an app in the shared app list
//!   ([`crate::boards::apps`]), checked at its machine's front page, or at the
//!   address's own page (its health page) with the keyword as the wanted word;
//! - a port check: a TCP check, a DNS check (of the records in
//!   [`probes::Record`]): a DNS check ([`crate::uptime::probes`]);
//! - a group: nothing (a folder in Kuma);
//! - anything else, or a check Bottleship can't do the same way: left out,
//!   with the reason ([`Why`]).
//!
//! The admin sees the plan before anything is saved; [`apply`] saves it in
//! one transaction, checking every part again.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, params};
use serde::Deserialize;

use crate::boards::apps;
use crate::hub_site::HubSiteId;
use crate::uptime::health;
use crate::uptime::probes::{self, Probe};
use crate::uptime::removed::{self, Removed};
use crate::uptime::timing::{self, Timing};

/// The biggest `kuma.db` read (its history lives in the same file).
pub const MAX_DB_BYTES: u64 = 512 * 1024 * 1024;
/// The biggest JSON backup read.
pub const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
/// More checks than any Kuma has.
pub const MAX_CHECKS: usize = 1_000;
/// The longest text kept from one field (a name, an address, a keyword).
const MAX_TEXT: usize = 2_048;
/// The longest value SQLite hands over at all (Kuma's longest columns hold
/// a check's description, response or certificate).
const MAX_VALUE: i32 = 1024 * 1024;
const MAX_TIME: Duration = Duration::from_secs(20);
/// How many groups up a paused group is looked for.
const MAX_DEPTH: usize = 10;
/// The longest check name (TCP and DNS checks).
const MAX_CHECK_NAME: usize = probes::MOST_NAME_CHARS;

/// Why a file couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Neither an SQLite file nor JSON.
    NotKuma,
    /// An SQLite file, but not Uptime Kuma's (no `monitor` table).
    NotKumaDb,
    /// Kuma's database with no checks in it: copied while Kuma was running,
    /// so they are still in its `-wal` file.
    NoChecks,
    /// More than any Kuma holds, or too slow to read.
    TooMuch,
    /// A JSON file that isn't Kuma 1.x's backup.
    NotKumaJson,
    /// A JSON file bigger than any Kuma backup.
    JsonTooBig,
    /// More than [`MAX_CHECKS`] checks.
    TooManyChecks,
}

/// One Kuma check as read: only what the import uses.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct KumaCheck {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub active: bool,
    pub parent: Option<i64>,
    pub url: String,
    pub method: String,
    pub hostname: String,
    pub port: Option<i64>,
    pub keyword: String,
    pub invert_keyword: bool,
    /// Seconds.
    pub interval: f64,
    pub max_retries: i64,
    pub retry_interval: f64,
    pub upside_down: bool,
    pub accepted: Vec<String>,
    pub dns_type: String,
    pub dns_server: String,
    /// Seconds; `None` when not set.
    pub timeout: Option<f64>,
    pub resend: i64,
    pub ignore_tls: bool,
    /// A login of any kind: basic, NTLM, a client certificate, OAuth, a
    /// bearer token. Only whether there is one.
    pub has_login: bool,
    /// Headers or a body that aren't empty. Only whether.
    pub has_extras: bool,
    /// Through one of Kuma's proxies.
    pub has_proxy: bool,
    /// Kuma 2's conditions on a DNS answer.
    pub has_conditions: bool,
}

// ---------------------------------------------------------------- reading

/// Reads `kuma.db` from a temporary copy (see [`crate::upload_db`]). Call
/// off the async threads.
pub fn read_db(path: &Path) -> Result<Vec<KumaCheck>, Refused> {
    let db =
        crate::upload_db::open_upload(path, MAX_VALUE, MAX_TIME).map_err(|error| match error {
            crate::upload_db::OpenError::Sqlite(error) if crate::upload_db::hit_a_limit(&error) => {
                Refused::TooMuch
            }
            crate::upload_db::OpenError::NotADatabase => Refused::NotKuma,
            _ => Refused::NotKumaDb,
        })?;
    read_monitors(&db).map_err(|error| {
        if crate::upload_db::hit_a_limit(&error) {
            Refused::TooMuch
        } else {
            Refused::NotKumaDb
        }
    })?
}

/// The columns read, and how: text (`t`), number (`n`) or "is it set" (`s`,
/// computed in SQL so the value itself never leaves the file).
const COLUMNS: [(&str, char); 22] = [
    ("id", 'n'),
    ("name", 't'),
    ("active", 'n'),
    ("type", 't'),
    ("parent", 'n'),
    ("url", 't'),
    ("method", 't'),
    ("hostname", 't'),
    ("port", 'n'),
    ("keyword", 't'),
    ("invert_keyword", 'n'),
    ("interval", 'n'),
    ("maxretries", 'n'),
    ("retry_interval", 'n'),
    ("upside_down", 'n'),
    ("accepted_statuscodes_json", 't'),
    ("dns_resolve_type", 't'),
    ("dns_resolve_server", 't'),
    ("timeout", 'n'),
    ("resend_interval", 'n'),
    ("ignore_tls", 'n'),
    ("auth_method", 't'),
];

/// Columns whose value is a secret or may be long: only "is it set" is read.
const SET_ONLY: [&str; 12] = [
    "basic_auth_user",
    "basic_auth_pass",
    "bearer_token",
    "oauth_client_id",
    "oauth_client_secret",
    "tls_cert",
    "tls_key",
    "tls_ca",
    "headers",
    "body",
    "proxy_id",
    "conditions",
];

fn read_monitors(db: &Connection) -> rusqlite::Result<Result<Vec<KumaCheck>, Refused>> {
    if crate::upload_db::ordinary_table(db, "monitor")? != Some(true) {
        return Ok(Err(Refused::NotKumaDb));
    }
    let present: HashSet<String> = crate::upload_db::columns(db, "monitor")?
        .into_iter()
        .collect();
    for needed in ["id", "name", "type"] {
        if !present.contains(needed) {
            return Ok(Err(Refused::NotKumaDb));
        }
    }
    // Every column named here comes from the lists above, never from the
    // file; one the file doesn't have reads as nothing.
    let mut select = Vec::new();
    for (column, how) in COLUMNS {
        select.push(if !present.contains(column) {
            "NULL".to_string()
        } else if how == 't' {
            format!(
                "CASE WHEN typeof(\"{column}\") IN ('text', 'integer', 'real') \
                 THEN substr(CAST(\"{column}\" AS TEXT), 1, {MAX_TEXT}) END"
            )
        } else {
            format!(
                "CASE WHEN typeof(\"{column}\") IN ('integer', 'real') THEN \"{column}\" \
                 WHEN typeof(\"{column}\") = 'text' THEN CAST(\"{column}\" AS REAL) END"
            )
        });
    }
    for column in SET_ONLY {
        select.push(if !present.contains(column) {
            "0".to_string()
        } else {
            format!(
                "CASE WHEN \"{column}\" IS NULL THEN 0 \
                 WHEN typeof(\"{column}\") IN ('integer', 'real') THEN \"{column}\" != 0 \
                 ELSE trim(CAST(\"{column}\" AS TEXT)) NOT IN ('', '{{}}', '[]', 'null') END"
            )
        });
    }
    let count: i64 = db.query_row("SELECT count(*) FROM monitor", [], |row| row.get(0))?;
    if count as usize > MAX_CHECKS {
        return Ok(Err(Refused::TooManyChecks));
    }
    let sql = format!(
        "SELECT {} FROM monitor ORDER BY id LIMIT {}",
        select.join(", "),
        MAX_CHECKS
    );
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        let mut values = Vec::with_capacity(COLUMNS.len() + SET_ONLY.len());
        for index in 0..COLUMNS.len() + SET_ONLY.len() {
            values.push(row.get::<_, SqlValue>(index)?);
        }
        Ok(values)
    })?;
    let mut checks = Vec::new();
    for values in rows {
        let values = values?;
        let get = |index: usize| values.get(index).cloned().unwrap_or(SqlValue::Null);
        let set = |name: &str| {
            SET_ONLY
                .iter()
                .position(|column| *column == name)
                .map(|at| number(&get(COLUMNS.len() + at)).unwrap_or(0.0) != 0.0)
                .unwrap_or(false)
        };
        let auth_method = text(&get(21));
        checks.push(KumaCheck {
            id: number(&get(0)).unwrap_or(0.0) as i64,
            name: text(&get(1)),
            active: number(&get(2)).unwrap_or(1.0) != 0.0,
            kind: text(&get(3)),
            parent: number(&get(4)).map(|parent| parent as i64),
            url: text(&get(5)),
            method: text(&get(6)),
            hostname: text(&get(7)),
            port: number(&get(8)).map(|port| port as i64),
            keyword: text(&get(9)),
            invert_keyword: number(&get(10)).unwrap_or(0.0) != 0.0,
            interval: number(&get(11)).unwrap_or(60.0),
            max_retries: number(&get(12)).unwrap_or(0.0) as i64,
            retry_interval: number(&get(13)).unwrap_or(0.0),
            upside_down: number(&get(14)).unwrap_or(0.0) != 0.0,
            accepted: codes_from_json(&text(&get(15))),
            dns_type: text(&get(16)),
            dns_server: text(&get(17)),
            timeout: number(&get(18)),
            resend: number(&get(19)).unwrap_or(0.0) as i64,
            ignore_tls: number(&get(20)).unwrap_or(0.0) != 0.0,
            has_login: login(
                &auth_method,
                set("basic_auth_user") || set("basic_auth_pass"),
            ) || set("bearer_token")
                || set("oauth_client_id")
                || set("oauth_client_secret")
                || set("tls_cert")
                || set("tls_key"),
            has_extras: set("headers") || set("body"),
            has_proxy: set("proxy_id"),
            has_conditions: set("conditions"),
        });
    }
    if checks.iter().all(|check| check.kind == "group") {
        return Ok(Err(Refused::NoChecks));
    }
    Ok(Ok(checks))
}

/// Whether Kuma's login setting means one: its own name for it, or (from
/// before Kuma had the setting) a user name or password on its own.
fn login(auth_method: &str, basic_set: bool) -> bool {
    match auth_method.trim().to_ascii_lowercase().as_str() {
        "" | "null" => basic_set,
        "none" => false,
        _ => true,
    }
}

fn text(value: &SqlValue) -> String {
    let text = match value {
        SqlValue::Text(text) => text.clone(),
        SqlValue::Integer(number) => number.to_string(),
        SqlValue::Real(number) => number.to_string(),
        SqlValue::Null | SqlValue::Blob(_) => String::new(),
    };
    clip(&text, MAX_TEXT)
}

fn number(value: &SqlValue) -> Option<f64> {
    match value {
        SqlValue::Integer(number) => Some(*number as f64),
        SqlValue::Real(number) if number.is_finite() => Some(*number),
        SqlValue::Text(text) => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
        _ => None,
    }
}

/// At most `most` characters.
fn clip(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// `["200-299", "301"]` as Kuma keeps it.
fn codes_from_json(text: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(text)
        .map(|codes| {
            codes
                .into_iter()
                .take(20)
                .map(|code| clip(&code, 20))
                .collect()
        })
        .unwrap_or_default()
}

/// Kuma 1.x's backup: `{"version": …, "monitorList": [ … ]}`. Only the keys
/// named here are kept; the others (notifications, secrets) are skipped as
/// the file is read. The backup mixes Kuma's column names and its own.
#[derive(Deserialize)]
struct Backup {
    #[serde(rename = "monitorList", deserialize_with = "at_most_checks")]
    monitor_list: Vec<BackupCheck>,
}

/// The list of checks, refused as soon as it holds more than
/// [`MAX_CHECKS`]: a crafted file of 16 MB of `{}` must not become millions
/// of checks in memory.
fn at_most_checks<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<BackupCheck>, D::Error> {
    struct Checks;
    impl<'de> serde::de::Visitor<'de> for Checks {
        type Value = Vec<BackupCheck>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a list of checks")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut checks = Vec::new();
            while let Some(check) = seq.next_element::<BackupCheck>()? {
                if checks.len() >= MAX_CHECKS {
                    return Err(serde::de::Error::custom(TOO_MANY));
                }
                checks.push(check);
            }
            Ok(checks)
        }
    }
    deserializer.deserialize_seq(Checks)
}

/// The words [`at_most_checks`] stops with, so [`read_json`] can tell "too
/// many" from "not Kuma's".
const TOO_MANY: &str = "more checks than any Kuma holds";

/// A value Kuma writes as a number, a `true`/`false`, or text. Read by hand
/// (not serde's `untagged`, which copies the whole value first): text is cut
/// to [`MAX_TEXT`] as it is read, and a list or an object is passed over
/// without being kept, only counting as "set".
#[derive(Debug, Clone)]
enum Loose {
    Flag(bool),
    Number(f64),
    Text(String),
    Other,
}

impl<'de> Deserialize<'de> for Loose {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Loose;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a value")
            }
            fn visit_bool<E>(self, value: bool) -> Result<Loose, E> {
                Ok(Loose::Flag(value))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Loose, E> {
                Ok(Loose::Number(value as f64))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Loose, E> {
                Ok(Loose::Number(value as f64))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Loose, E> {
                Ok(Loose::Number(value))
            }
            fn visit_str<E>(self, value: &str) -> Result<Loose, E> {
                // Leading spaces dropped first, so a long run of them
                // can't hide a set value past the cut.
                Ok(Loose::Text(clip(value.trim_start(), MAX_TEXT)))
            }
            fn visit_unit<E>(self) -> Result<Loose, E> {
                Ok(Loose::Text(String::new()))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Loose, A::Error> {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(Loose::Other)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Loose, A::Error> {
                while map
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(Loose::Other)
            }
        }
        deserializer.deserialize_any(Visit)
    }
}

/// Kuma's accepted status codes: the first 20 kept, the rest passed over.
#[derive(Debug, Clone, Default)]
struct Codes(Vec<String>);

impl<'de> Deserialize<'de> for Codes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Codes;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a list of status codes")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Codes, A::Error> {
                let mut codes = Vec::new();
                while let Some(code) = seq.next_element::<Loose>()? {
                    if codes.len() < 20 {
                        codes.push(clip(&code.text(), 20));
                    }
                }
                Ok(Codes(codes))
            }
            // Anything else: no codes (Kuma's default).
            fn visit_bool<E>(self, _: bool) -> Result<Codes, E> {
                Ok(Codes::default())
            }
            fn visit_i64<E>(self, _: i64) -> Result<Codes, E> {
                Ok(Codes::default())
            }
            fn visit_u64<E>(self, _: u64) -> Result<Codes, E> {
                Ok(Codes::default())
            }
            fn visit_f64<E>(self, _: f64) -> Result<Codes, E> {
                Ok(Codes::default())
            }
            fn visit_str<E>(self, _: &str) -> Result<Codes, E> {
                Ok(Codes::default())
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Codes, A::Error> {
                while map
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(Codes::default())
            }
        }
        deserializer.deserialize_any(Visit)
    }
}

impl Loose {
    fn number(&self) -> Option<f64> {
        match self {
            Self::Flag(flag) => Some(f64::from(u8::from(*flag))),
            Self::Number(number) if number.is_finite() => Some(*number),
            Self::Text(text) => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
            _ => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Number(number) => number.to_string(),
            Self::Flag(flag) => flag.to_string(),
            Self::Other => String::new(),
        }
    }

    fn is_set(&self) -> bool {
        match self {
            Self::Flag(flag) => *flag,
            Self::Number(number) => *number != 0.0,
            Self::Text(text) => !matches!(text.trim(), "" | "{}" | "[]" | "null"),
            Self::Other => true,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BackupCheck {
    id: Option<Loose>,
    name: Option<Loose>,
    #[serde(rename = "type")]
    kind: Option<Loose>,
    active: Option<Loose>,
    #[serde(rename = "forceInactive")]
    force_inactive: Option<Loose>,
    parent: Option<Loose>,
    url: Option<Loose>,
    method: Option<Loose>,
    hostname: Option<Loose>,
    port: Option<Loose>,
    keyword: Option<Loose>,
    #[serde(rename = "invertKeyword")]
    invert_keyword: Option<Loose>,
    interval: Option<Loose>,
    maxretries: Option<Loose>,
    #[serde(rename = "retryInterval")]
    retry_interval: Option<Loose>,
    #[serde(rename = "upsideDown")]
    upside_down: Option<Loose>,
    accepted_statuscodes: Option<Codes>,
    dns_resolve_type: Option<Loose>,
    dns_resolve_server: Option<Loose>,
    timeout: Option<Loose>,
    #[serde(rename = "resendInterval")]
    resend_interval: Option<Loose>,
    #[serde(rename = "ignoreTls")]
    ignore_tls: Option<Loose>,
    #[serde(rename = "authMethod")]
    auth_method: Option<Loose>,
    // Secrets: read only to say whether they are set, then dropped.
    basic_auth_user: Option<Loose>,
    basic_auth_pass: Option<Loose>,
    oauth_client_id: Option<Loose>,
    oauth_client_secret: Option<Loose>,
    #[serde(rename = "tlsCert")]
    tls_cert: Option<Loose>,
    #[serde(rename = "tlsKey")]
    tls_key: Option<Loose>,
    headers: Option<Loose>,
    body: Option<Loose>,
    #[serde(rename = "proxyId")]
    proxy_id: Option<Loose>,
}

/// Reads Kuma 1.x's JSON backup.
pub fn read_json(bytes: &[u8]) -> Result<Vec<KumaCheck>, Refused> {
    if bytes.len() > MAX_JSON_BYTES {
        return Err(Refused::JsonTooBig);
    }
    let backup: Backup = serde_json::from_slice(bytes).map_err(|error| {
        if error.to_string().starts_with(TOO_MANY) {
            Refused::TooManyChecks
        } else {
            Refused::NotKumaJson
        }
    })?;
    let set = |value: &Option<Loose>| value.as_ref().is_some_and(Loose::is_set);
    let checks: Vec<KumaCheck> = backup
        .monitor_list
        .into_iter()
        .map(|check| {
            let number = |value: &Option<Loose>| value.as_ref().and_then(Loose::number);
            let text = |value: &Option<Loose>| value.as_ref().map(Loose::text).unwrap_or_default();
            KumaCheck {
                id: number(&check.id).unwrap_or(0.0) as i64,
                name: text(&check.name),
                kind: text(&check.kind),
                active: number(&check.active).unwrap_or(1.0) != 0.0 && !set(&check.force_inactive),
                parent: number(&check.parent).map(|parent| parent as i64),
                url: text(&check.url),
                method: text(&check.method),
                hostname: text(&check.hostname),
                port: number(&check.port).map(|port| port as i64),
                keyword: text(&check.keyword),
                invert_keyword: set(&check.invert_keyword),
                interval: number(&check.interval).unwrap_or(60.0),
                max_retries: number(&check.maxretries).unwrap_or(0.0) as i64,
                retry_interval: number(&check.retry_interval).unwrap_or(0.0),
                upside_down: set(&check.upside_down),
                accepted: check.accepted_statuscodes.unwrap_or_default().0,
                dns_type: text(&check.dns_resolve_type),
                dns_server: text(&check.dns_resolve_server),
                timeout: number(&check.timeout),
                resend: number(&check.resend_interval).unwrap_or(0.0) as i64,
                ignore_tls: set(&check.ignore_tls),
                has_login: login(
                    &text(&check.auth_method),
                    set(&check.basic_auth_user) || set(&check.basic_auth_pass),
                ) || set(&check.oauth_client_id)
                    || set(&check.oauth_client_secret)
                    || set(&check.tls_cert)
                    || set(&check.tls_key),
                has_extras: set(&check.headers) || set(&check.body),
                has_proxy: set(&check.proxy_id),
                has_conditions: false,
            }
        })
        .collect();
    if checks.iter().all(|check| check.kind == "group") {
        return Err(Refused::NoChecks);
    }
    Ok(checks)
}

// --------------------------------------------------------------- planning

/// What a check becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Becomes {
    /// An app in the shared app list. `address` is what a click opens;
    /// `monitor` the address uptime checks (its machine's front page).
    App {
        name: String,
        address: String,
        monitor: String,
        /// The page asked and the word wanted (`None`: the front page).
        page: Option<(String, Option<String>)>,
    },
    /// A TCP, DNS or ping check.
    Check { name: String, probe: Probe },
}

impl Becomes {
    /// The address uptime checks for it.
    pub fn monitor(&self) -> String {
        match self {
            Self::App { monitor, .. } => monitor.clone(),
            Self::Check { probe, .. } => probe.address(),
        }
    }

    /// The machine and port it contacts, for the look-up at review (port
    /// 0 for a ping, which has none).
    pub fn place(&self) -> Option<(String, u16)> {
        match self {
            Self::App { address, .. } => crate::dashboards::check::target(address),
            Self::Check { probe, .. } => {
                Some((probe.host().to_string(), probe.port().unwrap_or(0)))
            }
        }
    }
}

/// Why a check is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// A push check: its job must be pointed at a Bottleship heartbeat.
    Push,
    /// Docker containers: Ghostship watches those.
    Docker,
    /// A kind Bottleship doesn't check (Kuma's name for it).
    Kind(String),
    /// It signs in (a password, a token, a certificate).
    Login,
    /// It sends headers or a body, uses a method other than GET, or goes
    /// through a proxy.
    Extras,
    /// Its address holds a user name and password, or a key after `?`.
    SecretInAddress,
    /// Kuma's "invert keyword".
    Inverted,
    /// The keyword isn't one word Bottleship can look for.
    Word,
    /// The page's path isn't one Bottleship can ask for.
    Page,
    /// No usable address or machine.
    Address,
    /// No name (or only spaces and control characters).
    NoName,
    /// A DNS check of a record Bottleship doesn't ask for (its name).
    DnsType(String),
    /// A Kuma 2 DNS check with conditions on the answer.
    DnsConditions,
    /// Bottleship already checks this address (as the named check).
    AlreadyChecked(String),
    /// It is here already, with its check switched off (deleted, or its app
    /// is on no dashboard): nothing is made a second time.
    CheckRemoved(Removed),
    /// Another check in the file has the same address.
    SameAs(String),
    /// Bottleship's limit of TCP and DNS checks.
    TooMany,
    /// It leads where Bottleship never connects (set at review).
    Forbidden,
}

/// Something about a check that changes on the way in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// The name was shortened to fit.
    Shortened,
    /// A TCP or DNS check's name was taken: this one is the new name.
    Renamed(String),
    /// Kuma checked every this many seconds; Bottleship every so many
    /// minutes.
    Every { seconds: i64, minutes: i64 },
    /// More retries than Bottleship allows (10).
    RetriesCapped,
    /// Kuma's wait between retries isn't copied.
    RetryPace,
    /// The keyword: Bottleship looks for the whole word, any case, in the
    /// first 16 KB, and doesn't follow redirects.
    WordRules,
    /// Kuma accepted any certificate: checked at the front page only.
    AnyCertificate,
    /// Kuma's status codes couldn't be used: Bottleship's own rule.
    CodesDropped,
    /// It shares its machine's check with another app in the file.
    SharedWith(String),
    /// A public resolver (1.1.1.1, 8.8.8.8 …).
    PublicResolver,
    /// Paused in Kuma (or its group was): comes in paused.
    Paused,
}

/// One Kuma check and what happens to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub kuma_name: String,
    /// The machine (and port), never the whole address (it may hold a key).
    pub machine: String,
    pub outcome: Result<Becomes, Why>,
    pub timing: Timing,
    pub paused: bool,
    pub notes: Vec<Note>,
}

/// What Bottleship already has, for "already checked" and names.
#[derive(Debug, Clone, Default)]
pub struct Existing {
    /// Monitor address → its name.
    pub checked: HashMap<String, String>,
    /// Address → the switched-off check that stands for it, as
    /// [`crate::uptime::same_check`] spells it.
    pub off: HashMap<String, Removed>,
    /// An app's whole click address, path included, as
    /// [`crate::uptime::same_check`] spells it → its name: an app checked
    /// at another address than the one a click opens.
    pub apps: HashMap<String, String>,
    /// The same for an app whose check is switched off.
    pub apps_off: HashMap<String, Removed>,
    /// TCP and DNS check names.
    pub names: HashSet<String>,
    /// How many TCP and DNS checks there are.
    pub checks: i64,
}

impl Existing {
    pub fn read(db: &Connection) -> rusqlite::Result<Self> {
        let mut checked = HashMap::new();
        for target in crate::uptime::targets(db, true)? {
            // Websites and connections are kept as typed (`https://site`,
            // `http://x/api`); the import compares machines' front pages.
            if let Some(front) = crate::uptime::front_page(&target.address)
                && target.address.starts_with("http")
            {
                checked.entry(front).or_insert_with(|| target.name.clone());
            }
            checked.insert(target.address, target.name);
        }
        // A check that is off isn't a target, but its app is still here.
        let off: HashMap<String, Removed> = removed::list(db)?
            .into_iter()
            .map(|gone| (crate::uptime::same_check(&gone.address), gone))
            .collect();
        // An app with an address to check is also here at the one a click
        // opens, which is what an import reads: the whole address, so that
        // another app under the same name isn't taken for it.
        let here = removed::app_addresses(db)?;
        let mut apps = HashMap::new();
        for app in here.iter().filter(|app| !off.contains_key(&app.checked)) {
            if let Some(clicked) = &app.clicked {
                apps.entry(clicked.clone())
                    .or_insert_with(|| app.name.clone());
            }
        }
        let mut apps_off = HashMap::new();
        for app in &here {
            if let Some(clicked) = &app.clicked
                && !apps.contains_key(clicked)
                && let Some(gone) = off.get(&app.checked)
            {
                apps_off
                    .entry(clicked.clone())
                    .or_insert_with(|| gone.clone());
            }
        }
        let list = probes::list(db)?;
        Ok(Self {
            checked,
            off,
            apps,
            apps_off,
            names: list.iter().map(|check| check.name.clone()).collect(),
            checks: list.len() as i64,
        })
    }
}

/// Kuma's default status codes.
const KUMA_CODES: &str = "200-299";

/// Works out what every check becomes. Groups aren't listed.
pub fn plan(checks: &[KumaCheck], existing: &Existing) -> Vec<Planned> {
    let by_id: HashMap<i64, &KumaCheck> = checks.iter().map(|check| (check.id, check)).collect();
    let mut seen: HashMap<String, String> = HashMap::new();
    let mut names = existing.names.clone();
    let mut new_checks = existing.checks;
    let mut out = Vec::new();
    for check in checks.iter().filter(|check| check.kind != "group") {
        let paused = paused(check, &by_id);
        let mut notes = Vec::new();
        let (outcome, timing) = becomes(check, &mut notes);
        let outcome = match outcome {
            Ok(becomes) => {
                let monitor = becomes.monitor();
                let key = crate::uptime::same_check(&monitor);
                // An app is here only at its whole address: another path of
                // the same name is another app.
                let whole = match &becomes {
                    Becomes::App { address, .. } => Some(crate::uptime::same_check(address)),
                    Becomes::Check { .. } => None,
                };
                if let Some(gone) = existing
                    .off
                    .get(&key)
                    .or_else(|| whole.as_ref().and_then(|at| existing.apps_off.get(at)))
                {
                    Err(Why::CheckRemoved(gone.clone()))
                } else if let Some(name) = existing
                    .checked
                    .get(&monitor)
                    .or_else(|| existing.checked.get(&key))
                    .or_else(|| whole.as_ref().and_then(|at| existing.apps.get(at)))
                {
                    Err(Why::AlreadyChecked(name.clone()))
                } else if let Some(first) = seen.get(&monitor) {
                    match becomes {
                        // Another app on the same machine: still an app,
                        // sharing the first one's check.
                        Becomes::App {
                            name,
                            address,
                            monitor,
                            ..
                        } => {
                            notes.push(Note::SharedWith(first.clone()));
                            Ok(Becomes::App {
                                name,
                                address,
                                monitor,
                                page: None,
                            })
                        }
                        Becomes::Check { .. } => Err(Why::SameAs(first.clone())),
                    }
                } else {
                    seen.insert(monitor, check_name(&becomes));
                    Ok(becomes)
                }
            }
            Err(why) => Err(why),
        };
        // TCP and DNS checks: a free name, and the limit.
        let outcome = match outcome {
            Ok(Becomes::Check { name, probe }) => {
                if new_checks >= probes::MOST {
                    Err(Why::TooMany)
                } else {
                    new_checks += 1;
                    let free = free_name(&name, &names);
                    if free != name {
                        notes.push(Note::Renamed(free.clone()));
                    }
                    names.insert(free.clone());
                    Ok(Becomes::Check { name: free, probe })
                }
            }
            other => other,
        };
        if paused && outcome.is_ok() {
            notes.push(Note::Paused);
        }
        out.push(Planned {
            kuma_name: clip(&clean(&check.name), 150),
            machine: machine(check),
            outcome,
            timing,
            paused,
            notes,
        });
    }
    out
}

fn check_name(becomes: &Becomes) -> String {
    match becomes {
        Becomes::App { name, .. } | Becomes::Check { name, .. } => name.clone(),
    }
}

/// Paused itself, or any group above it (10 levels at most).
fn paused(check: &KumaCheck, by_id: &HashMap<i64, &KumaCheck>) -> bool {
    if !check.active {
        return true;
    }
    let mut parent = check.parent;
    for _ in 0..MAX_DEPTH {
        let Some(group) = parent.and_then(|id| by_id.get(&id)) else {
            return false;
        };
        if !group.active {
            return true;
        }
        parent = group.parent;
    }
    false
}

/// Control characters out, spaces trimmed.
fn clean(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// A name of at most `most` characters, with a note if shortened.
fn fitted(name: &str, most: usize, notes: &mut Vec<Note>) -> String {
    let name = clean(name);
    if name.chars().count() <= most {
        return name;
    }
    notes.push(Note::Shortened);
    let mut short: String = name.chars().take(most - 1).collect();
    short = short.trim_end().to_string();
    short.push('…');
    short
}

/// `name`, or `name (2)`, `name (3)` … if taken.
fn free_name(name: &str, taken: &HashSet<String>) -> String {
    if !taken.contains(name) {
        return name.to_string();
    }
    for n in 2..1000 {
        let suffix = format!(" ({n})");
        let room = MAX_CHECK_NAME.saturating_sub(suffix.chars().count());
        let base: String = name.chars().take(room).collect();
        let candidate = [base.trim_end(), suffix.as_str()].concat();
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
    name.to_string()
}

/// The machine to show for a check: `host:port`, never the address's path or
/// query (which may hold a key) nor a user name.
fn machine(check: &KumaCheck) -> String {
    match check.kind.as_str() {
        "http" | "keyword" | "json-query" | "real-browser" => {
            let rest = check
                .url
                .split_once("://")
                .map_or(check.url.as_str(), |(_, rest)| rest);
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            let host = authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host);
            clip(host, 120)
        }
        // A DNS check's machine is its resolver; the name it asks is not.
        kind => {
            let host = if kind == "dns" {
                check.dns_server.split(',').next().unwrap_or("").trim()
            } else {
                check.hostname.as_str()
            };
            // Never a user name or password written into the machine.
            let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
            let host = host.split(['?', '#', '/']).next().unwrap_or("");
            match check.port {
                Some(port) if !host.is_empty() => clip(&format!("{host}:{port}"), 120),
                _ => clip(host, 120),
            }
        }
    }
}

/// What one check becomes, ignoring what else exists, and its timing.
fn becomes(check: &KumaCheck, notes: &mut Vec<Note>) -> (Result<Becomes, Why>, Timing) {
    let mut timing = Timing::default();
    // Clamped first: a huge number in the file must not overflow below.
    let seconds = check.interval.round().clamp(1.0, 1e9) as i64;
    timing.every_minutes = ((seconds + 30) / 60).clamp(timing::MIN_EVERY, timing::MAX_EVERY);
    if seconds != timing.every_minutes * 60 {
        notes.push(Note::Every {
            seconds,
            minutes: timing.every_minutes,
        });
    }
    timing.retries = check.max_retries.clamp(0, timing::MAX_RETRIES);
    if check.max_retries > timing::MAX_RETRIES {
        notes.push(Note::RetriesCapped);
    }
    if check.max_retries > 0
        && check.retry_interval > 0.0
        && (check.retry_interval - check.interval).abs() >= 1.0
    {
        notes.push(Note::RetryPace);
    }
    timing.upside_down = check.upside_down;
    timing.resend_every = check.resend.clamp(0, timing::MAX_RESEND);
    let outcome = match check.kind.as_str() {
        "http" | "keyword" => web(check, &mut timing, notes),
        "port" => tcp(check, notes),
        "dns" => dns(check, notes),
        "push" => Err(Why::Push),
        "ping" => ping(check, notes),
        "docker" => Err(Why::Docker),
        other => Err(Why::Kind(clip(other, 40))),
    };
    // The wait: only one the admin chose (not Kuma's own 80 % of the
    // interval), and never for TCP (Kuma's has none).
    if check.kind != "port"
        && let Some(wait) = check.timeout.filter(|wait| *wait > 0.0)
    {
        let kuma_default = (check.interval * 0.8).min(48.0);
        if (wait - kuma_default).abs() >= 1.0 {
            timing.timeout_seconds = (wait.round() as i64).clamp(1, timing::MAX_TIMEOUT);
        }
    }
    (outcome, timing)
}

fn web(check: &KumaCheck, timing: &mut Timing, notes: &mut Vec<Note>) -> Result<Becomes, Why> {
    if check.has_login {
        return Err(Why::Login);
    }
    let method = check.method.trim();
    if check.has_extras
        || check.has_proxy
        || !(method.is_empty() || method.eq_ignore_ascii_case("get"))
    {
        return Err(Why::Extras);
    }
    let url = check.url.trim();
    let lower = url.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return Err(Why::Address);
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') || url.contains('?') {
        return Err(Why::SecretInAddress);
    }
    // The address without a `#…` part.
    let address = url.split('#').next().unwrap_or(url).to_string();
    let Ok(address) = crate::dashboards::check_address(&address) else {
        return Err(Why::Address);
    };
    let Some(monitor) = apps::check_address(&address, "") else {
        return Err(Why::Address);
    };
    let scheme_len = address.find("://").map_or(0, |at| at + 3);
    let path = address
        .get(scheme_len..)
        .and_then(|rest| rest.find('/').map(|at| rest.get(at..).unwrap_or("/")))
        .unwrap_or("")
        .to_string();
    let path = (!path.is_empty() && path != "/").then_some(path);
    let mut word = None;
    if check.kind == "keyword" {
        if check.invert_keyword {
            return Err(Why::Inverted);
        }
        let keyword = check.keyword.trim();
        if !health::expect_ok(keyword) {
            return Err(Why::Word);
        }
        word = Some(keyword.to_string());
        notes.push(Note::WordRules);
    }
    let mut page = match (path, word) {
        (None, None) => None,
        (path, word) => Some((path.unwrap_or_else(|| "/".to_string()), word)),
    };
    if let Some((path, _)) = &page
        && !health::path_ok(path)
    {
        return Err(Why::Page);
    }
    if check.ignore_tls && page.is_some() {
        notes.retain(|note| *note != Note::WordRules);
        notes.push(Note::AnyCertificate);
        page = None;
    }
    // Status codes: Kuma's default follows redirects; Bottleship's front-page
    // rule already takes them, and a page of its own gets 200-399.
    let codes: Vec<&str> = check.accepted.iter().map(|code| code.trim()).collect();
    let default = codes.is_empty() || codes == [KUMA_CODES];
    timing.accepted = if default {
        if page.is_some() {
            vec![(200, 399)]
        } else {
            Vec::new()
        }
    } else {
        match timing::parse_accepted(&codes.join(", ")) {
            Some(ranges) if accepted_fits(&ranges) => ranges,
            _ => {
                notes.push(Note::CodesDropped);
                Vec::new()
            }
        }
    };
    let mut name_notes = Vec::new();
    let name = fitted(&check.name, apps::MAX_APP_NAME_CHARS, &mut name_notes);
    notes.extend(name_notes);
    if name.is_empty() {
        return Err(Why::NoName);
    }
    Ok(Becomes::App {
        name,
        address,
        monitor,
        page,
    })
}

/// Whether the ranges fit the monitors table (10 at most, 200 characters).
fn accepted_fits(ranges: &[(u16, u16)]) -> bool {
    ranges.len() <= timing::MAX_RANGES && timing::accepted_text(ranges).len() <= 200
}

fn tcp(check: &KumaCheck, notes: &mut Vec<Note>) -> Result<Becomes, Why> {
    let Some(host) = probes::host_ok(&check.hostname) else {
        return Err(Why::Address);
    };
    let Some(port) = check
        .port
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port > 0)
    else {
        return Err(Why::Address);
    };
    let name = fitted(&check.name, MAX_CHECK_NAME, notes);
    if name.is_empty() {
        return Err(Why::NoName);
    }
    Ok(Becomes::Check {
        name,
        probe: Probe::Tcp { host, port },
    })
}

fn ping(check: &KumaCheck, notes: &mut Vec<Note>) -> Result<Becomes, Why> {
    let Some(host) = probes::host_ok(&check.hostname) else {
        return Err(Why::Address);
    };
    let name = fitted(&check.name, MAX_CHECK_NAME, notes);
    if name.is_empty() {
        return Err(Why::NoName);
    }
    Ok(Becomes::Check {
        name,
        probe: Probe::Ping { host },
    })
}

fn dns(check: &KumaCheck, notes: &mut Vec<Note>) -> Result<Becomes, Why> {
    let kind = check.dns_type.trim().to_ascii_uppercase();
    let record = if kind.is_empty() {
        probes::Record::A
    } else {
        probes::Record::from_key(&kind).ok_or_else(|| Why::DnsType(clip(&kind, 10)))?
    };
    if check.has_conditions {
        return Err(Why::DnsConditions);
    }
    let resolver = check.dns_server.split(',').next().unwrap_or("").trim();
    let Some(host) = probes::host_ok(resolver) else {
        return Err(Why::Address);
    };
    let Some(lookup) = probes::name_ok(&check.hostname) else {
        return Err(Why::Address);
    };
    let port = match check.port {
        None | Some(0) => probes::DNS_PORT,
        Some(port) => u16::try_from(port).map_err(|_| Why::Address)?,
    };
    if [
        "1.1.1.1",
        "1.0.0.1",
        "8.8.8.8",
        "8.8.4.4",
        "9.9.9.9",
        "149.112.112.112",
    ]
    .contains(&host.as_str())
    {
        notes.push(Note::PublicResolver);
    }
    let mut name_notes = Vec::new();
    let name = fitted(&check.name, MAX_CHECK_NAME, &mut name_notes);
    notes.extend(name_notes);
    if name.is_empty() {
        return Err(Why::NoName);
    }
    Ok(Becomes::Check {
        name,
        probe: Probe::Dns {
            host,
            port,
            name: lookup,
            record,
            wanted: None,
        },
    })
}

// ----------------------------------------------------------------- saving

/// What [`apply`] made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Made {
    /// The new apps: id, name, address (for icons).
    pub apps: Vec<(i64, String, String)>,
    pub checks: Vec<String>,
    /// Planned at review, refused now (the Kuma name).
    pub refused_now: Vec<String>,
    /// Addresses in the file that stay unchecked: their check is off.
    pub stays_off: Vec<Removed>,
}

/// The addresses an import leaves unchecked because their check is off, each
/// once.
pub fn stays_off(planned: &[Planned]) -> Vec<Removed> {
    let mut seen = HashSet::new();
    planned
        .iter()
        .filter_map(|one| match &one.outcome {
            Err(Why::CheckRemoved(gone))
                if seen.insert(crate::uptime::same_check(&gone.address)) =>
            {
                Some(gone.clone())
            }
            _ => None,
        })
        .collect()
}

impl Made {
    pub fn log_entry(&self) -> String {
        let mut names: Vec<&str> = self.apps.iter().map(|(_, name, _)| name.as_str()).collect();
        names.extend(self.checks.iter().map(String::as_str));
        let plural = |count: usize, one: &str, many: &str| {
            if count == 1 {
                format!("1 {one}")
            } else {
                format!("{count} {many}")
            }
        };
        format!(
            "from Uptime Kuma: {}, {} ({})",
            plural(self.apps.len(), "app", "apps"),
            plural(self.checks.len(), "check", "checks"),
            clip(&names.join(", "), 1000)
        )
    }
}

/// Saves the plan, in the caller's transaction. Plans again from the
/// checks against what exists now, so anything refused since the review is
/// listed in `refused_now` rather than saved. `forbidden`: the machines the
/// look-up refused.
pub fn apply(
    db: &Connection,
    checks: &[KumaCheck],
    reviewed: &[Planned],
    forbidden: &HashSet<(String, u16)>,
    site: HubSiteId,
    now: i64,
) -> rusqlite::Result<Made> {
    let existing = Existing::read(db)?;
    let mut planned = plan(checks, &existing);
    mark_forbidden(&mut planned, forbidden);
    // Confirm no longer holds the address of a check left out at review
    // ([`forget_secrets`]), so those come from the review, if still off.
    let mut still_off = stays_off(&[reviewed, &planned].concat());
    still_off.retain(|gone| {
        existing
            .off
            .contains_key(&crate::uptime::same_check(&gone.address))
    });
    let mut made = Made {
        stays_off: still_off,
        ..Made::default()
    };
    // `plan` takes the checks that aren't groups, in order; each one's
    // Kuma group (its parent) becomes a group here.
    let kuma_checks: Vec<&KumaCheck> = checks
        .iter()
        .filter(|check| check.kind != "group")
        .collect();
    let group_of = |index: usize| -> Vec<&str> {
        kuma_checks
            .get(index)
            .map_or_else(Vec::new, |check| group_names(check, checks))
    };
    for (index, one) in planned.iter().enumerate() {
        let was_ok = reviewed
            .get(index)
            .is_some_and(|before| before.outcome.is_ok());
        let Ok(becomes) = &one.outcome else {
            if was_ok {
                made.refused_now.push(one.kuma_name.clone());
            }
            continue;
        };
        if !was_ok {
            // Not shown as made at review: not made now either.
            continue;
        }
        match becomes {
            Becomes::App {
                name,
                address,
                monitor,
                page,
            } => {
                let form = apps::AppForm {
                    name: name.clone(),
                    description: String::new(),
                    address: address.clone(),
                    ping_address: String::new(),
                    home_address: String::new(),
                };
                let Ok(form) = apps::check_form(&form) else {
                    made.refused_now.push(one.kuma_name.clone());
                    continue;
                };
                let Some(id) = apps::save(db, site, None, &form)? else {
                    made.refused_now.push(one.kuma_name.clone());
                    continue;
                };
                made.apps
                    .push((id, form.name.clone(), form.address.clone()));
                // An app sharing another's check leaves that check alone.
                if !one
                    .notes
                    .iter()
                    .any(|note| matches!(note, Note::SharedWith(_)))
                {
                    save_monitor(db, monitor, name, one, page.as_ref(), now)?;
                    put_in_group(db, monitor, &group_of(index))?;
                }
            }
            Becomes::Check { name, probe } => match probes::save(db, name, probe.clone(), now)? {
                Ok(added) => {
                    save_monitor(db, &added.address(), name, one, None, now)?;
                    put_in_group(db, &added.address(), &group_of(index))?;
                    made.checks.push(name.clone());
                }
                Err(_) => made.refused_now.push(one.kuma_name.clone()),
            },
        }
    }
    Ok(made)
}

/// The names of the Kuma groups a check sits in, outermost first
/// ([`MAX_DEPTH`] at most).
fn group_names<'a>(check: &KumaCheck, all: &'a [KumaCheck]) -> Vec<&'a str> {
    let mut names = Vec::new();
    let mut parent = check.parent;
    while names.len() < MAX_DEPTH
        && let Some(group) =
            parent.and_then(|id| all.iter().find(|one| one.id == id && one.kind == "group"))
    {
        names.push(group.name.as_str());
        parent = group.parent;
    }
    names.reverse();
    names
}

/// Puts a check in the group Kuma had it in, inside the groups that one sat
/// in, making any that aren't there. Nothing happens when it had none, or no
/// group can be made.
fn put_in_group(db: &Connection, address: &str, names: &[&str]) -> rusqlite::Result<()> {
    if let Some(id) = super::groups::group_path(db, names)? {
        super::groups::move_check(db, address, Some(id))?;
    }
    Ok(())
}

/// Forgets the addresses of every check left out (`planned` is [`plan`]'s
/// answer for these checks), and any address that holds a user name and
/// password or anything after `?` or `#`, so what waits for Confirm keeps no
/// secret. Confirm plans again and skips them, as at review.
pub fn forget_secrets(checks: &mut [KumaCheck], planned: &[Planned]) {
    let listed = checks.iter_mut().filter(|check| check.kind != "group");
    for (check, one) in listed.zip(planned) {
        if one.outcome.is_err() {
            check.url.clear();
            check.hostname.clear();
            check.dns_server.clear();
        }
    }
    for check in checks.iter_mut() {
        let rest = check
            .url
            .split_once("://")
            .map_or(check.url.as_str(), |(_, rest)| rest);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.contains('@') || check.url.contains(['?', '#']) || !check.url.contains("://") {
            check.url.clear();
        }
        if check.hostname.contains(['@', '?', '#', '/']) {
            check.hostname.clear();
        }
    }
}

/// Marks checks whose machine the look-up refused.
pub fn mark_forbidden(planned: &mut [Planned], forbidden: &HashSet<(String, u16)>) {
    for one in planned.iter_mut() {
        let place = one.outcome.as_ref().ok().and_then(Becomes::place);
        if place.is_some_and(|place| forbidden.contains(&place)) {
            one.outcome = Err(Why::Forbidden);
        }
    }
}

/// The monitor row, with its settings, before its first check, so they
/// hold from the first round. An old row of the same address (an app
/// removed lately) is taken over.
fn save_monitor(
    db: &Connection,
    address: &str,
    name: &str,
    one: &Planned,
    page: Option<&(String, Option<String>)>,
    now: i64,
) -> rusqlite::Result<()> {
    let timing = &one.timing;
    let (path, expect) = match page {
        Some((path, word)) => (Some(path.as_str()), word.as_deref()),
        None => (None, None),
    };
    db.execute(
        "INSERT INTO monitors (address, name, seen_at, skip, path, expect, every_minutes,
                               retries, upside_down, accepted, timeout_seconds, resend_every)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT (address) DO UPDATE SET
             name = excluded.name, seen_at = excluded.seen_at, skip = excluded.skip,
             path = excluded.path, expect = excluded.expect,
             every_minutes = excluded.every_minutes, retries = excluded.retries,
             upside_down = excluded.upside_down, accepted = excluded.accepted,
             timeout_seconds = excluded.timeout_seconds, resend_every = excluded.resend_every",
        params![
            address,
            name,
            now,
            i64::from(one.paused),
            path,
            expect,
            timing.every_minutes,
            timing.retries,
            i64::from(timing.upside_down),
            timing::accepted_text(&timing.accepted),
            timing.timeout_seconds,
            timing.resend_every,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/kuma")
            .join(name)
    }

    /// A temporary copy (reading marks the header).
    fn kuma2() -> Vec<KumaCheck> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kuma.db");
        std::fs::copy(fixture("kuma2.db"), &path).unwrap();
        read_db(&path).unwrap()
    }

    fn kuma1() -> Vec<KumaCheck> {
        read_json(&std::fs::read(fixture("kuma1-backup.json")).unwrap()).unwrap()
    }

    fn find<'a>(plan: &'a [Planned], name: &str) -> &'a Planned {
        plan.iter().find(|one| one.kuma_name == name).unwrap()
    }

    fn both_plans() -> [Vec<Planned>; 2] {
        [
            plan(&kuma2(), &Existing::default()),
            plan(&kuma1(), &Existing::default()),
        ]
    }

    #[test]
    fn both_formats_read_all_checks() {
        assert_eq!(kuma2().len(), 17);
        assert_eq!(kuma1().len(), 17);
        for plan in both_plans() {
            // Groups aren't listed.
            assert_eq!(plan.len(), 15);
        }
    }

    #[test]
    fn web_checks_become_apps() {
        for plan in both_plans() {
            let jellyfin = find(&plan, "Jellyfin");
            assert_eq!(
                jellyfin.outcome,
                Ok(Becomes::App {
                    name: "Jellyfin".into(),
                    address: "http://jellyfin.home:8096".into(),
                    monitor: "http://jellyfin.home:8096".into(),
                    page: None,
                })
            );
            assert!(jellyfin.timing.accepted.is_empty());
            assert_eq!(
                jellyfin.timing.timeout_seconds, 0,
                "Kuma's own wait isn't copied"
            );
            let radarr = find(&plan, "Radarr");
            let Ok(Becomes::App { monitor, page, .. }) = &radarr.outcome else {
                panic!("{radarr:?}")
            };
            assert_eq!(monitor, "http://proxy.lan:80");
            assert_eq!(page, &Some(("/radarr/".to_string(), None)));
            assert_eq!(radarr.timing.accepted, vec![(200, 399)]);
            let upside = find(&plan, "Maintenance page");
            assert!(upside.timing.upside_down);
        }
    }

    #[test]
    fn chosen_wait_and_resend_are_copied() {
        let plan = plan(&kuma2(), &Existing::default());
        let nextcloud = find(&plan, "Nextcloud");
        assert_eq!(nextcloud.timing.timeout_seconds, 20);
        assert_eq!(nextcloud.timing.resend_every, 5);
        assert!(!nextcloud.timing.accepted.is_empty());
        let ha = find(&plan, "Home Assistant");
        // "API running" is two words: Bottleship looks for one.
        assert_eq!(ha.outcome, Err(Why::Word));
    }

    #[test]
    fn port_and_dns_become_checks() {
        for plan in both_plans() {
            let nas = find(&plan, "NAS SSH");
            assert_eq!(
                nas.outcome,
                Ok(Becomes::Check {
                    name: "NAS SSH".into(),
                    probe: Probe::Tcp {
                        host: "nas.home".into(),
                        port: 22
                    },
                })
            );
            assert_eq!(nas.timing.every_minutes, 2);
            assert_eq!(nas.timing.retries, 3);
            assert_eq!(nas.timing.timeout_seconds, 0);
            assert_eq!(
                find(&plan, "Pi-hole").outcome,
                Ok(Becomes::Check {
                    name: "Pi-hole".into(),
                    probe: Probe::Dns {
                        host: "192.168.1.2".into(),
                        port: 53,
                        name: "nas.home".into(),
                        record: probes::Record::A,
                        wanted: None,
                    },
                })
            );
            // A ping check comes in as one (2026-12-06), with no port.
            let router = find(&plan, "Router");
            assert_eq!(
                router.outcome,
                Ok(Becomes::Check {
                    name: "Router".into(),
                    probe: Probe::Ping {
                        host: "192.168.1.1".into()
                    },
                })
            );
            assert_eq!(
                router.outcome.as_ref().ok().and_then(Becomes::place),
                Some(("192.168.1.1".into(), 0))
            );
        }
    }

    #[test]
    fn what_cannot_come_is_left_out_with_why() {
        for plan in both_plans() {
            assert_eq!(find(&plan, "Nightly backup").outcome, Err(Why::Push));
            assert_eq!(find(&plan, "Secret API").outcome, Err(Why::Extras));
            assert_eq!(find(&plan, "Sonarr").outcome, Err(Why::SecretInAddress));
            assert_eq!(
                find(&plan, "Router admin").outcome,
                Err(Why::SecretInAddress)
            );
        }
    }

    #[test]
    fn secrets_in_addresses_never_show() {
        for plan in both_plans() {
            let shown = format!("{plan:?}");
            for secret in [
                "kuma-test-key-123",
                "hunter2",
                "apikey",
                "kuma-secret-value-42",
            ] {
                assert!(!shown.contains(secret), "{secret} in {shown}");
            }
            assert_eq!(find(&plan, "Router admin").machine, "192.168.1.1");
            assert_eq!(find(&plan, "Sonarr").machine, "proxy.lan");
            assert_eq!(find(&plan, "Pi-hole").machine, "192.168.1.2:53");
        }
    }

    #[test]
    fn paused_itself_or_by_its_group() {
        for plan in both_plans() {
            assert!(find(&plan, "Old blog").paused);
            assert!(find(&plan, "Old wiki").paused);
            assert!(!find(&plan, "Jellyfin").paused);
        }
    }

    #[test]
    fn long_names_are_shortened() {
        for plan in both_plans() {
            let long = plan
                .iter()
                .find(|one| one.kuma_name.starts_with("A rather"))
                .unwrap();
            let Ok(Becomes::App { name, .. }) = &long.outcome else {
                panic!()
            };
            assert_eq!(name.chars().count(), apps::MAX_APP_NAME_CHARS);
            assert!(long.notes.contains(&Note::Shortened));
        }
    }

    #[test]
    fn already_checked_and_taken_names() {
        let mut existing = Existing::default();
        existing
            .checked
            .insert("http://jellyfin.home:8096".into(), "Jellyfin tile".into());
        existing.names.insert("NAS SSH".into());
        let plan = plan(&kuma2(), &existing);
        assert_eq!(
            find(&plan, "Jellyfin").outcome,
            Err(Why::AlreadyChecked("Jellyfin tile".into()))
        );
        let nas = find(&plan, "NAS SSH");
        assert!(matches!(&nas.outcome, Ok(Becomes::Check { name, .. }) if name == "NAS SSH (2)"));
    }

    #[test]
    fn two_apps_on_one_machine_share_its_check() {
        let one = KumaCheck {
            id: 1,
            name: "Sonarr".into(),
            kind: "http".into(),
            active: true,
            url: "http://proxy.lan/sonarr/".into(),
            interval: 60.0,
            ..KumaCheck::default()
        };
        let two = KumaCheck {
            id: 2,
            name: "Radarr".into(),
            url: "http://proxy.lan/radarr/".into(),
            ..one.clone()
        };
        let plan = plan(&[one, two], &Existing::default());
        assert!(matches!(
            &plan[1].outcome,
            Ok(Becomes::App { page: None, .. })
        ));
        assert!(plan[1].notes.contains(&Note::SharedWith("Sonarr".into())));
    }

    #[test]
    fn limit_of_checks_is_counted() {
        let existing = Existing {
            checks: probes::MOST,
            ..Existing::default()
        };
        let plan = plan(&kuma2(), &existing);
        assert_eq!(find(&plan, "NAS SSH").outcome, Err(Why::TooMany));
    }

    #[test]
    fn a_main_file_without_its_wal_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kuma.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE monitor (id INTEGER PRIMARY KEY, name TEXT, type TEXT);")
            .unwrap();
        drop(db);
        assert_eq!(read_db(&path), Err(Refused::NoChecks));
        std::fs::write(&path, b"not sqlite at all, nor json").unwrap();
        assert_eq!(read_db(&path), Err(Refused::NotKuma));
    }

    #[test]
    fn odd_json_is_refused_or_read_tolerantly() {
        assert_eq!(read_json(b"[1, 2]"), Err(Refused::NotKumaJson));
        assert_eq!(read_json(b"{\"monitorList\": []}"), Err(Refused::NoChecks));
        let odd = br#"{"monitorList": [{"id": "3", "name": 7, "type": "port",
            "hostname": "nas.home", "port": "22", "interval": "60", "active": 1,
            "headers": {"a": 1}}]}"#;
        let checks = read_json(odd).unwrap();
        assert_eq!(checks[0].port, Some(22));
        assert_eq!(checks[0].name, "7");
        assert!(checks[0].has_extras);
    }

    fn web_check(url: &str) -> KumaCheck {
        KumaCheck {
            id: 1,
            name: "Thing".into(),
            kind: "http".into(),
            active: true,
            url: url.into(),
            interval: 60.0,
            ..KumaCheck::default()
        }
    }

    fn why(check: KumaCheck) -> Result<Becomes, Why> {
        plan(&[check], &Existing::default()).remove(0).outcome
    }

    #[test]
    fn every_reason_is_given() {
        let login = KumaCheck {
            has_login: true,
            ..web_check("http://a.home/")
        };
        assert_eq!(why(login), Err(Why::Login));
        let inverted = KumaCheck {
            kind: "keyword".into(),
            keyword: "ok".into(),
            invert_keyword: true,
            ..web_check("http://a.home/")
        };
        assert_eq!(why(inverted), Err(Why::Inverted));
        let page = web_check("http://a.home/a/../../etc");
        assert_eq!(why(page), Err(Why::Page));
        let dns = KumaCheck {
            kind: "dns".into(),
            hostname: "nas.home".into(),
            dns_server: "192.168.1.2".into(),
            port: Some(53),
            ..web_check("https://")
        };
        assert_eq!(
            why(KumaCheck {
                dns_type: "SOA".into(),
                ..dns.clone()
            }),
            Err(Why::DnsType("SOA".into()))
        );
        assert_eq!(
            why(KumaCheck {
                has_conditions: true,
                ..dns.clone()
            }),
            Err(Why::DnsConditions)
        );
        let nameless = KumaCheck {
            kind: "port".into(),
            name: " \u{7} ".into(),
            hostname: "nas.home".into(),
            port: Some(22),
            ..web_check("https://")
        };
        assert_eq!(why(nameless), Err(Why::NoName));
        assert_eq!(
            why(KumaCheck {
                kind: "mqtt".into(),
                ..dns
            }),
            Err(Why::Kind("mqtt".into()))
        );
    }

    #[test]
    fn dns_checks_of_other_records_come_over() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for (kind, record) in [
            ("", probes::Record::A),
            ("aaaa", probes::Record::Aaaa),
            ("CNAME", probes::Record::Cname),
            ("MX", probes::Record::Mx),
            ("TXT", probes::Record::Txt),
        ] {
            let check = KumaCheck {
                kind: "dns".into(),
                name: "Records".into(),
                hostname: "example.org".into(),
                dns_server: "192.168.1.2".into(),
                dns_type: kind.into(),
                port: Some(53),
                ..web_check("https://")
            };
            let planned = plan(&[check], &Existing::read(&db).unwrap());
            assert_eq!(
                find(&planned, "Records").outcome,
                Ok(Becomes::Check {
                    name: "Records".into(),
                    probe: probes::dns_from("192.168.1.2", None, "example.org", record, "")
                        .unwrap(),
                }),
                "{kind}"
            );
        }
    }

    #[test]
    fn odd_settings_come_with_a_note() {
        let check = KumaCheck {
            accepted: vec!["teapot".into()],
            max_retries: 50,
            interval: 1e300,
            ..web_check("http://a.home/health")
        };
        let one = plan(&[check], &Existing::default()).remove(0);
        assert!(one.notes.contains(&Note::CodesDropped), "{one:?}");
        assert!(one.notes.contains(&Note::RetriesCapped), "{one:?}");
        assert_eq!(one.timing.retries, timing::MAX_RETRIES);
        assert_eq!(one.timing.every_minutes, timing::MAX_EVERY);
        let long = KumaCheck {
            kind: "port".into(),
            name: "x".repeat(150),
            hostname: "nas.home".into(),
            port: Some(22),
            ..web_check("https://")
        };
        let one = plan(&[long], &Existing::default()).remove(0);
        assert!(one.notes.contains(&Note::Shortened), "{one:?}");
    }

    #[test]
    fn huge_json_is_refused_without_holding_it() {
        // About 6 MB of empty checks: refused at the 1,001st.
        let mut many = String::from("{\"monitorList\": [");
        many.push_str(&"{},".repeat(2_000_000));
        many.push_str("{}]}");
        assert_eq!(read_json(many.as_bytes()), Err(Refused::TooManyChecks));
        // A long list where one value is expected is passed over.
        let long = format!(
            "{{\"monitorList\": [{{\"type\": \"port\", \"name\": \"NAS\", \"hostname\": \"nas.home\", \"port\": 22, \"headers\": [{}0], \"accepted_statuscodes\": [{}\"200\"]}}]}}",
            "0,".repeat(1_000_000),
            "\"200\",".repeat(1_000)
        );
        let checks = read_json(long.as_bytes()).unwrap();
        assert!(checks[0].has_extras);
        assert_eq!(checks[0].accepted.len(), 20);
        assert_eq!(
            read_json(&vec![b' '; MAX_JSON_BYTES + 1]),
            Err(Refused::JsonTooBig)
        );
    }

    #[test]
    fn too_many_checks_in_a_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kuma.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE monitor (id INTEGER PRIMARY KEY, name TEXT, type TEXT);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1001)
             INSERT INTO monitor (name, type) SELECT 'c' || i, 'port' FROM n;",
        )
        .unwrap();
        drop(db);
        assert_eq!(read_db(&path), Err(Refused::TooManyChecks));
        let spoof = br#"{"monitorList": "more checks than any Kuma holds"}"#;
        assert_eq!(read_json(spoof), Err(Refused::NotKumaJson));
        let padded = format!(
            r#"{{"monitorList": [{{"type": "http", "name": "A", "url": "http://a.home/", "headers": "{}x"}}]}}"#,
            " ".repeat(5000)
        );
        assert!(read_json(padded.as_bytes()).unwrap()[0].has_extras);
    }

    #[test]
    fn a_monitor_view_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kuma.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE real (id INTEGER PRIMARY KEY, name TEXT, type TEXT);
             INSERT INTO real VALUES (1, 'a', 'port');
             CREATE VIEW monitor AS SELECT * FROM real;",
        )
        .unwrap();
        drop(db);
        assert_eq!(read_db(&path), Err(Refused::NotKumaDb));
    }

    #[test]
    fn secrets_are_forgotten_before_waiting() {
        let mut checks = kuma2();
        let before = format!("{checks:?}");
        assert!(before.contains("kuma-test-key-123") && before.contains("hunter2"));
        let planned = plan(&checks, &Existing::default());
        forget_secrets(&mut checks, &planned);
        // Confirm's plan still lines up, and still leaves them out.
        let again = plan(&checks, &Existing::default());
        assert_eq!(again.len(), planned.len());
        for (now, then) in again.iter().zip(&planned) {
            assert_eq!(now.kuma_name, then.kuma_name);
            assert_eq!(
                now.outcome.is_ok(),
                then.outcome.is_ok(),
                "{}",
                now.kuma_name
            );
        }
        let kept = format!("{checks:?}");
        for secret in ["kuma-test-key-123", "hunter2"] {
            assert!(!kept.contains(secret), "{secret}");
        }
        // The others keep their addresses.
        assert!(kept.contains("http://jellyfin.home:8096"));
    }
}

#[cfg(test)]
mod saving {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn kuma2() -> Vec<KumaCheck> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kuma.db");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/kuma/kuma2.db"),
            &path,
        )
        .unwrap();
        read_db(&path).unwrap()
    }

    /// The pre-made monitor rows are what a check round reads: the health
    /// page and timing hold from the first check, and a stale row of the same
    /// address is taken over.
    #[test]
    fn saved_checks_are_what_the_round_reads() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO monitors (address, name, seen_at, path) VALUES ('https://cloud.home:443', 'Old', 1, '/old')",
            [],
        )
        .unwrap();
        let checks = kuma2();
        let planned = plan(&checks, &Existing::read(&db).unwrap());
        let made = apply(
            &db,
            &checks,
            &planned,
            &HashSet::new(),
            HubSiteId::MAIN,
            1_000,
        )
        .unwrap();
        assert_eq!((made.apps.len(), made.checks.len()), (7, 3), "{made:?}");
        assert!(made.refused_now.is_empty());
        let targets = crate::uptime::targets(&db, true).unwrap();
        let nextcloud = targets
            .iter()
            .find(|target| target.address == "https://cloud.home:443")
            .unwrap();
        assert_eq!(nextcloud.timing.timeout_seconds, 20);
        let health = nextcloud.health.as_ref().expect("its health page");
        assert!(format!("{health:?}").contains("/status.php"), "{health:?}");
        crate::uptime::tidy(&db, 1_000).unwrap();
        assert_eq!(
            crate::uptime::timing::read(&db, "https://cloud.home:443")
                .unwrap()
                .timeout_seconds,
            20
        );
    }

    /// The same file again after a delete, or after an address to check was
    /// added, makes no second app and names what stays unchecked.
    #[test]
    fn the_same_file_again_makes_no_second_app() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let checks = kuma2();
        let import = |db: &Connection| {
            let mut held = checks.clone();
            let planned = plan(&held, &Existing::read(db).unwrap());
            // As the review does, before Confirm.
            forget_secrets(&mut held, &planned);
            apply(db, &held, &planned, &HashSet::new(), HubSiteId::MAIN, 1_000).unwrap()
        };
        assert_eq!(import(&db).apps.len(), 7);
        db.execute_batch(
            "INSERT INTO removed_checks (address, name, removed_at)
             VALUES ('https://cloud.home:443', 'Nextcloud', 2);
             DELETE FROM monitors WHERE address = 'https://cloud.home:443';",
        )
        .unwrap();
        let again = import(&db);
        assert!(
            again.apps.is_empty() && again.checks.is_empty(),
            "{again:?}"
        );
        assert_eq!(again.stays_off.len(), 1, "{again:?}");
        assert_eq!(again.stays_off[0].address, "https://cloud.home:443");
        // Checked at another address now: still the same app.
        db.execute_batch(
            "DELETE FROM removed_checks;
             UPDATE board_apps SET ping_address = 'http://cloud-lan:80'
              WHERE address LIKE 'https://cloud.home%';",
        )
        .unwrap();
        assert!(import(&db).apps.is_empty());
    }

    /// Two apps behind one name are told apart by their paths: the one that
    /// is here, checked at an address of its own, doesn't stand for the other.
    #[test]
    fn an_app_at_another_path_of_the_same_name_is_still_new() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let first = KumaCheck {
            id: 1,
            name: "Thing".into(),
            kind: "http".into(),
            active: true,
            url: "https://proxy.home/sonarr".into(),
            interval: 60.0,
            ..KumaCheck::default()
        };
        let second = KumaCheck {
            id: 2,
            name: "Other".into(),
            url: "https://proxy.home/radarr".into(),
            ..first.clone()
        };
        let one = std::slice::from_ref(&first);
        let planned = plan(one, &Existing::read(&db).unwrap());
        let made = apply(&db, one, &planned, &HashSet::new(), HubSiteId::MAIN, 1_000).unwrap();
        assert_eq!(made.apps.len(), 1, "{made:?}");
        db.execute_batch("UPDATE board_apps SET ping_address = 'http://sonarr-lan:8989'")
            .unwrap();
        let both = [first, second];
        let again = plan(&both, &Existing::read(&db).unwrap());
        assert_eq!(again[0].outcome, Err(Why::AlreadyChecked("Thing".into())));
        assert!(
            matches!(&again[1].outcome, Ok(Becomes::App { .. })),
            "{:?}",
            again[1].outcome
        );
        // The same with the first one's check switched off.
        db.execute_batch(
            "INSERT INTO removed_checks (address, name, removed_at)
             VALUES ('http://sonarr-lan:8989', 'Thing', 2)",
        )
        .unwrap();
        let off = plan(&both, &Existing::read(&db).unwrap());
        assert!(
            matches!(&off[0].outcome, Err(Why::CheckRemoved(_))),
            "{:?}",
            off[0].outcome
        );
        assert!(
            matches!(&off[1].outcome, Ok(Becomes::App { .. })),
            "{:?}",
            off[1].outcome
        );
    }

    /// Kuma's groups come in as groups, with the checks that were in them.
    #[test]
    fn kumas_groups_become_groups() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let checks = kuma2();
        let in_groups = checks
            .iter()
            .filter(|check| check.kind != "group")
            .filter(|check| {
                checks
                    .iter()
                    .any(|g| Some(g.id) == check.parent && g.kind == "group")
            })
            .count();
        assert!(in_groups > 0, "the fixture has checks inside a group");
        let planned = plan(&checks, &Existing::read(&db).unwrap());
        apply(
            &db,
            &checks,
            &planned,
            &HashSet::new(),
            HubSiteId::MAIN,
            1_000,
        )
        .unwrap();
        let made = crate::uptime::groups::groups(&db).unwrap();
        let kumas: Vec<&str> = checks
            .iter()
            .filter(|check| check.kind == "group")
            .map(|check| check.name.as_str())
            .collect();
        assert!(!made.is_empty());
        assert!(
            made.iter()
                .all(|group| kumas.contains(&group.name.as_str()))
        );
        let members = crate::uptime::groups::memberships(&db).unwrap();
        assert!(!members.is_empty());
        assert!(members.len() <= in_groups);
    }

    /// A group inside a group comes in as that, and two of one name under
    /// different parents stay two.
    #[test]
    fn kumas_nesting_is_kept() {
        let mut checks = kuma2();
        let group = checks.iter().find(|check| check.kind == "group").cloned();
        let check = checks.iter().find(|check| check.kind != "group").cloned();
        let (Some(group), Some(check)) = (group, check) else {
            panic!("the fixture has a group and a check");
        };
        let mut top = group.clone();
        (top.id, top.name, top.parent) = (90_001, "House".into(), None);
        let mut inside = group.clone();
        (inside.id, inside.name, inside.parent) = (90_002, "Cellar".into(), Some(90_001));
        let mut within = check.clone();
        within.parent = Some(90_002);
        checks.extend([top, inside]);
        assert_eq!(group_names(&within, &checks), ["House", "Cellar"]);
        within.parent = None;
        assert!(group_names(&within, &checks).is_empty());
    }

    /// Something added between the review and Confirm is left out, and said.
    #[test]
    fn what_changed_since_the_review_is_left_out() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let checks = kuma2();
        let planned = plan(&checks, &Existing::read(&db).unwrap());
        probes::add(&db, "Mine", "nas.home", Some(22), None, 1)
            .unwrap()
            .unwrap();
        let made = apply(
            &db,
            &checks,
            &planned,
            &HashSet::new(),
            HubSiteId::MAIN,
            1_000,
        )
        .unwrap();
        assert_eq!(made.refused_now, vec!["NAS SSH".to_string()]);
        assert_eq!(
            made.checks,
            vec!["Pi-hole".to_string(), "Router".to_string()]
        );
    }
}
