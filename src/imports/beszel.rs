//! Beszel's setup, from its database (`data.db`; checked against 0.21.2,
//! 2026-12-22): its hosts, their alert limits and network monitors, and where
//! its alerts go. Its history isn't read, and neither are its accounts' names
//! and passwords, its keys or its hosts' tokens.
//!
//! Beszel's agent can't talk to Bottleship, so a host from here is only
//! matched by name to one that has Ghostship.

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;
use rusqlite::types::ValueRef;

use crate::integrations::devices::plain_name;
use crate::machines::limits::{Kind, Pair, allowed};
use crate::upload_db::{OpenError, hit_a_limit, open_upload, ordinary_table};
use crate::uptime::kuma::KumaCheck;

/// The biggest file read: a month of readings of many hosts.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_HOSTS: usize = 500;
const MAX_ALERTS: usize = 20_000;
const MAX_MONITORS: usize = crate::uptime::kuma::MAX_CHECKS;
const MAX_USERS: usize = 200;
/// The longest text taken from one field.
const MAX_TEXT: usize = 2_048;
/// The longest settings of one account.
const MAX_SETTINGS: usize = 64 * 1024;
/// The longest value SQLite hands over at all.
const MAX_VALUE: i32 = 1024 * 1024;
const MAX_TIME: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Or Beszel's, copied while it ran: with nothing written into it yet,
    /// not even its tables.
    NotBeszel,
    TooBig,
    /// Beszel's, with no hosts in it: copied while Beszel was running, so
    /// they are still in the `-wal` file beside it.
    NoHosts,
}

/// One host's limit of one kind. Beszel has one level, which becomes the
/// warning; the critical one is a suggestion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limit {
    pub kind: Kind,
    pub pair: Pair,
    /// Zero for disk use, which alerts at once here.
    pub minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Host {
    pub name: String,
    pub address: String,
    /// In the order of [`Kind::ALL`], one of each at most.
    pub limits: Vec<Limit>,
    /// Beszel's names of the alerts with no limit to set here, sorted.
    pub other_alerts: Vec<String>,
    /// Its network monitors, as the status checks' import takes them.
    pub checks: Vec<KumaCheck>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Setup {
    pub hosts: Vec<Host>,
    /// Where alerts go, as Bottleship writes such an address. These hold
    /// tokens: show them only through [`crate::alerts::Destination::shown`].
    pub places: Vec<String>,
    /// The services of the places that can't be taken over, sorted. Only the
    /// service's name: the rest of the address can be a secret.
    pub other_places: Vec<String>,
}

/// Reads the database from a temporary copy (see [`crate::upload_db`]). Call
/// off the async threads: it can take a moment.
pub fn read(path: &Path) -> Result<Setup, Refused> {
    let size = std::fs::metadata(path).map_err(|_| Refused::NotBeszel)?;
    if size.len() > MAX_BYTES {
        return Err(Refused::TooBig);
    }
    let db = open_upload(path, MAX_VALUE, MAX_TIME).map_err(|error| match error {
        OpenError::Sqlite(error) => refused(&error),
        OpenError::NotADatabase | OpenError::Io(_) => Refused::NotBeszel,
    })?;
    for table in ["systems", "alerts", "user_settings"] {
        if !has(&db, table)? {
            return Err(Refused::NotBeszel);
        }
    }
    let mut hosts = hosts(&db)?;
    if hosts.is_empty() {
        return Err(Refused::NoHosts);
    }
    alerts(&db, &mut hosts)?;
    // Since Beszel 0.20.
    if has(&db, "network_monitors")? {
        monitors(&db, &mut hosts)?;
    }
    let mut setup = Setup {
        hosts: hosts.into_iter().map(|(_, _, host)| host).collect(),
        ..Setup::default()
    };
    places(&db, &mut setup)?;
    Ok(setup)
}

fn has(db: &Connection, table: &str) -> Result<bool, Refused> {
    ordinary_table(db, table)
        .map(|ordinary| ordinary == Some(true))
        .map_err(|error| refused(&error))
}

fn refused(error: &rusqlite::Error) -> Refused {
    if hit_a_limit(error) {
        Refused::TooBig
    } else {
        Refused::NotBeszel
    }
}

/// A column as short text: anything else, or too long, is nothing.
fn text(row: &rusqlite::Row<'_>, column: usize, most: usize) -> rusqlite::Result<String> {
    Ok(match row.get_ref(column)? {
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) if bytes.len() <= most => {
            std::str::from_utf8(bytes).unwrap_or("").to_string()
        }
        _ => String::new(),
    })
}

fn number(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<f64> {
    #[allow(clippy::cast_precision_loss)]
    let value = match row.get_ref(column)? {
        ValueRef::Real(value) => value,
        ValueRef::Integer(value) => value as f64,
        _ => 0.0,
    };
    Ok(if value.is_finite() { value } else { 0.0 })
}

/// At most `most` rows; more refuses the file.
fn rows<T>(
    db: &Connection,
    sql: &str,
    most: usize,
    mut one: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, Refused> {
    let fail = |error: rusqlite::Error| refused(&error);
    let mut statement = db.prepare(sql).map_err(fail)?;
    let mut rows = statement.query([]).map_err(fail)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next().map_err(fail)? {
        if found.len() == most {
            return Err(Refused::TooBig);
        }
        found.push(one(row).map_err(fail)?);
    }
    Ok(found)
}

/// A host with its id and its number of cores (zero when not known).
type Known = (String, f64, Host);

fn hosts(db: &Connection) -> Result<Vec<Known>, Refused> {
    let mut hosts = rows(
        db,
        "SELECT id, name, host FROM systems ORDER BY name, id",
        MAX_HOSTS,
        |row| {
            let address = text(row, 2, MAX_TEXT)?;
            let name = plain_name(&text(row, 1, MAX_TEXT)?);
            Ok((
                text(row, 0, MAX_TEXT)?,
                0.0,
                Host {
                    name: name.unwrap_or_else(|| address.clone()),
                    address,
                    ..Host::default()
                },
            ))
        },
    )?;
    hosts.retain(|(_, _, host)| !host.name.is_empty());
    // Filled once an agent has connected (since 0.18).
    if has(db, "system_details")? {
        let details = rows(
            db,
            "SELECT system, max(threads, cores) FROM system_details",
            MAX_HOSTS,
            |row| Ok((text(row, 0, MAX_TEXT)?, number(row, 1)?)),
        )?;
        for (id, cores) in details {
            if let Some(host) = hosts.iter_mut().find(|host| host.0 == id) {
                host.1 = cores;
            }
        }
    }
    Ok(hosts)
}

/// Each account has its own alerts for a host. The lowest limit of a kind
/// wins, so nobody hears of a problem later than before.
fn alerts(db: &Connection, hosts: &mut [Known]) -> Result<(), Refused> {
    let found = rows(
        db,
        "SELECT system, name, value, min FROM alerts ORDER BY value, min, id",
        MAX_ALERTS,
        |row| {
            Ok((
                text(row, 0, MAX_TEXT)?,
                text(row, 1, 60)?,
                number(row, 2)?,
                number(row, 3)?,
            ))
        },
    )?;
    for (system, name, value, minutes) in found {
        let Some((_, cores, host)) = hosts.iter_mut().find(|host| host.0 == system) else {
            continue;
        };
        match limit(&name, value, minutes, *cores) {
            Some(limit) => {
                if let Some(had) = host.limits.iter_mut().find(|had| had.kind == limit.kind) {
                    if limit.pair.warning < had.pair.warning {
                        *had = limit;
                    }
                } else {
                    host.limits.push(limit);
                }
            }
            None => {
                if let Some(name) = plain_name(&name)
                    && !host.other_alerts.contains(&name)
                {
                    host.other_alerts.push(name);
                }
            }
        }
    }
    for (_, _, host) in hosts {
        host.limits
            .sort_by_key(|limit| Kind::ALL.iter().position(|kind| *kind == limit.kind));
        host.other_alerts.sort();
    }
    Ok(())
}

/// A Beszel alert as a limit here, if there is one for it.
fn limit(name: &str, value: f64, minutes: f64, cores: f64) -> Option<Limit> {
    let (kind, warning) = match name {
        "CPU" => (Kind::Cpu, value),
        "Memory" => (Kind::Memory, value),
        "Disk" => (Kind::Disk, value),
        "Temperature" => (Kind::Hot, value),
        // Beszel's megabyte is 1024 times 1024 bytes.
        "Bandwidth" => (Kind::Network, value * 1.048_576),
        // The load itself there, its share of the cores here.
        "LoadAvg1" | "LoadAvg5" | "LoadAvg15" if cores >= 1.0 => {
            (Kind::Load, value / cores * 100.0)
        }
        _ => return None,
    };
    let warning = (warning * 10.0).round() / 10.0;
    let pair = Pair {
        warning,
        critical: critical(kind, warning),
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let minutes = match kind {
        Kind::Disk => 0,
        _ => minutes.round().clamp(1.0, f64::from(Kind::MOST_MINUTES)) as u32,
    };
    allowed(kind, pair).then_some(Limit {
        kind,
        pair,
        minutes,
    })
}

/// The critical level to suggest: the standard one while it is above the
/// warning, else twice the warning or halfway to the most there can be.
fn critical(kind: Kind, warning: f64) -> f64 {
    let standard = kind.standard().critical;
    if standard > warning {
        return standard;
    }
    let halfway = f64::midpoint(warning, kind.highest());
    let critical = match kind {
        Kind::Load | Kind::Network => halfway.min(warning * 2.0),
        Kind::Disk | Kind::Hot | Kind::Cpu | Kind::Memory => halfway,
    };
    (critical * 100.0).round() / 100.0
}

fn monitors(db: &Connection, hosts: &mut [Known]) -> Result<(), Refused> {
    // `server` and `skipTlsVerify` came later than the table.
    let since = |column: &str| {
        db.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('network_monitors') WHERE name = ?1)",
            [column],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|error| refused(&error))
    };
    let server = if since("server")? { "server" } else { "''" };
    let skip = if since("skipTlsVerify")? {
        "skipTlsVerify"
    } else {
        "0"
    };
    let sql = format!(
        "SELECT system, target, protocol, port, interval, enabled, {server}, {skip}
           FROM network_monitors ORDER BY target, protocol, id"
    );
    let found = rows(db, &sql, MAX_MONITORS, |row| {
        Ok((
            text(row, 0, MAX_TEXT)?,
            text(row, 1, MAX_TEXT)?,
            text(row, 2, 20)?,
            [number(row, 3)?, number(row, 4)?, number(row, 5)?],
            text(row, 6, MAX_TEXT)?,
            number(row, 7)?,
        ))
    })?;
    for (id, (system, target, protocol, numbers, server, skip)) in (1_i64..).zip(found) {
        let Some((_, _, host)) = hosts.iter_mut().find(|host| host.0 == system) else {
            continue;
        };
        let Some(name) = plain_name(if protocol == "http" {
            address_name(&target)
        } else {
            &target
        }) else {
            continue;
        };
        let [port, interval, enabled] = numbers;
        #[allow(clippy::cast_possible_truncation)]
        let port = (1.0..=65_535.0).contains(&port).then_some(port as i64);
        let mut check = KumaCheck {
            id,
            name,
            active: enabled != 0.0,
            interval: if interval < 1.0 { 60.0 } else { interval },
            ..KumaCheck::default()
        };
        match protocol.as_str() {
            "http" => {
                check.kind = "http".into();
                check.url = if target.contains("://") {
                    target
                } else {
                    ["https://", &target].concat()
                };
                check.method = "GET".into();
                // Beszel counts 400 and up as down.
                check.accepted = vec!["200-299".into(), "300-399".into()];
                check.ignore_tls = skip != 0.0;
            }
            "tcp" => {
                check.kind = "port".into();
                check.hostname = target;
                check.port = port;
            }
            "icmp" => {
                check.kind = "ping".into();
                check.hostname = target;
            }
            "dns" => {
                check.kind = "dns".into();
                check.hostname = target;
                check.dns_type = "A".into();
                check.dns_server = server;
            }
            other => check.kind = other.to_string(),
        }
        host.checks.push(check);
    }
    Ok(())
}

/// A web address as a name: no `https://`, and nothing that can be a secret
/// (a user and password, or what follows a `?`).
fn address_name(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let end = rest.find('/').unwrap_or(rest.len());
    let from = rest
        .get(..end)
        .and_then(|authority| authority.rfind('@'))
        .map_or(0, |at| at + 1);
    rest.get(from..).unwrap_or("").trim_end_matches('/')
}

fn places(db: &Connection, setup: &mut Setup) -> Result<(), Refused> {
    let found = rows(
        db,
        "SELECT settings FROM user_settings ORDER BY created, id",
        MAX_USERS,
        |row| text(row, 0, MAX_SETTINGS),
    )?;
    for settings in found {
        let Ok(settings) = serde_json::from_str::<serde_json::Value>(&settings) else {
            continue;
        };
        let list = |key: &str| {
            settings
                .get(key)
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .take(50)
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        let emails = list("emails")
            .into_iter()
            .map(|to| (["mailto:", to.trim()].concat(), "email".to_string()));
        let hooks = list("webhooks").into_iter().map(|typed| {
            let service = typed.split(':').next().unwrap_or("").to_string();
            (place(typed.trim()).unwrap_or_default(), service)
        });
        for (address, service) in emails.chain(hooks) {
            if crate::alerts::Destination::parse(&address).is_some() {
                if !setup.places.contains(&address) {
                    setup.places.push(address);
                }
            } else if let Some(service) = service_name(&service)
                && !setup.other_places.contains(&service)
            {
                setup.other_places.push(service);
            }
        }
    }
    setup.other_places.sort();
    Ok(())
}

/// A service's word, never more: an address without one could be a secret.
fn service_name(word: &str) -> Option<String> {
    let word = word.trim().to_ascii_lowercase();
    ((1..=20).contains(&word.len())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+'))
    .then_some(word)
}

/// One of Beszel's addresses (shoutrrr's) as Bottleship writes it. They look
/// alike but differ: there `ntfy://` and `gotify://` mean HTTPS unless
/// `disabletls` or `scheme` says otherwise, and Discord's has the token first.
/// Checked against shoutrrr's own source, 2026-12-22.
fn place(typed: &str) -> Option<String> {
    let url = url::Url::parse(typed).ok()?;
    let decoded = |text: &str| {
        percent_encoding::percent_decode_str(text)
            .decode_utf8()
            .ok()
            .map(std::borrow::Cow::into_owned)
    };
    let user = decoded(url.username())?;
    let password = decoded(url.password().unwrap_or(""))?;
    let host = url.host_str().unwrap_or("");
    let server = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    let path = url.path().trim_matches('/');
    let plain_http = url.query_pairs().any(|(key, value)| {
        let value = value.to_ascii_lowercase();
        match key.to_ascii_lowercase().as_str() {
            "disabletls" => matches!(value.as_str(), "yes" | "true" | "1" | "on"),
            "scheme" => value == "http",
            _ => false,
        }
    });
    let safe = if plain_http { "" } else { "s" };
    match url.scheme() {
        "ntfy" => {
            let server = if server.is_empty() {
                "ntfy.sh"
            } else {
                &server
            };
            // A token is a password without a name; a name and password can't
            // be used here.
            let token = match (user.as_str(), password.as_str()) {
                ("", "") => String::new(),
                ("", token) => [token, "@"].concat(),
                _ => return None,
            };
            Some(format!("ntfy{safe}://{token}{server}/{path}"))
        }
        "gotify" => Some(format!("gotify{safe}://{server}/{path}")),
        // A web host is always small letters and Discord's number is digits.
        "discord" => Some(format!("discord://{host}/{user}")),
        // `slack://hook:T-B-secret@webhook`; a bot's token can't be used here.
        "slack" if user == "hook" => Some(["slack://", &password.replace('-', "/")].concat()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn read(bytes: &[u8]) -> Result<Setup, Refused> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data.db");
        std::fs::write(&path, bytes).unwrap();
        super::read(&path)
    }

    /// The tables and columns of a real Beszel 0.21.2, with made-up rows.
    fn database(more: &str) -> Vec<u8> {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"CREATE TABLE systems (created TEXT, host TEXT, id TEXT PRIMARY KEY, info JSON, name TEXT,
                   port TEXT, status TEXT, updated TEXT, users JSON);
               CREATE TABLE alerts (created TEXT, id TEXT PRIMARY KEY, min NUMERIC, name TEXT,
                   pending_since TEXT, state JSON, system TEXT, triggered BOOLEAN, updated TEXT,
                   user TEXT, value NUMERIC);
               CREATE TABLE user_settings (created TEXT, id TEXT PRIMARY KEY, settings JSON, updated TEXT, user TEXT);
               CREATE TABLE system_details (id TEXT, system TEXT, cores NUMERIC, threads NUMERIC);
               CREATE TABLE network_monitors (created TEXT, enabled BOOLEAN, id TEXT PRIMARY KEY,
                   interval NUMERIC, port NUMERIC, protocol TEXT, system TEXT, target TEXT, updated TEXT,
                   server TEXT, skipTlsVerify BOOLEAN);"#,
        )
        .unwrap();
        db.execute_batch(more).unwrap();
        db.serialize(rusqlite::MAIN_DB).unwrap().to_vec()
    }

    const TWO_HOSTS: &str = "INSERT INTO systems (id, name, host) VALUES
        ('s1', 'media-server', '192.168.1.20'), ('s2', 'nas', '192.168.1.21');";

    #[test]
    fn limits_come_over_with_a_suggested_critical_level() {
        let setup = read(&database(
            &[
                TWO_HOSTS,
                "
            INSERT INTO system_details VALUES ('s1', 's1', 4, 8);
            INSERT INTO alerts (id, user, system, name, value, min) VALUES
              ('a', 'u1', 's1', 'CPU', 80, 10), ('b', 'u2', 's1', 'CPU', 70, 15),
              ('c', 'u1', 's1', 'Disk', 99, 5), ('d', 'u1', 's1', 'LoadAvg5', 4, 10),
              ('e', 'u1', 's1', 'Status', 0, 5), ('f', 'u1', 's2', 'LoadAvg5', 4, 10),
              ('g', 'u1', 'gone', 'CPU', 50, 1);",
            ]
            .concat(),
        ))
        .unwrap();
        let [media, nas] = setup.hosts.as_slice() else {
            panic!("{setup:?}")
        };
        assert_eq!(
            (media.name.as_str(), media.address.as_str()),
            ("media-server", "192.168.1.20")
        );
        let of = |kind| {
            media
                .limits
                .iter()
                .find(|limit| limit.kind == kind)
                .unwrap()
        };
        // Two accounts: the lower limit, with its own minutes.
        assert_eq!(
            (of(Kind::Cpu).pair.warning, of(Kind::Cpu).minutes),
            (70.0, 15)
        );
        // Above the standard critical level: halfway to full.
        assert_eq!(
            of(Kind::Disk).pair,
            Pair {
                warning: 99.0,
                critical: 99.5
            }
        );
        assert_eq!(of(Kind::Disk).minutes, 0);
        // A load of 4 on 8 threads is half.
        assert_eq!(of(Kind::Load).pair.warning, 50.0);
        assert!(
            media
                .limits
                .iter()
                .all(|limit| allowed(limit.kind, limit.pair))
        );
        assert_eq!(media.other_alerts, ["Status"]);
        // Without the number of cores a load says nothing.
        assert!(nas.limits.is_empty());
        assert_eq!(nas.other_alerts, ["LoadAvg5"]);
    }

    #[test]
    fn network_monitors_become_checks() {
        let setup = read(&database(&[TWO_HOSTS, "
            INSERT INTO network_monitors (id, system, target, protocol, port, interval, enabled, server, skipTlsVerify) VALUES
              ('1', 's1', 'https://a.example', 'http', 0, 60, 1, '', 1),
              ('2', 's1', 'b.example', 'tcp', 22, 30, 0, '', 0),
              ('3', 's1', 'c.example', 'icmp', 0, 60, 1, '', 0),
              ('4', 's1', 'd.example', 'dns', 0, 60, 1, '192.168.1.1', 0);"].concat()))
        .unwrap();
        let checks = &setup.hosts.first().unwrap().checks;
        let kinds: Vec<&str> = checks.iter().map(|check| check.kind.as_str()).collect();
        // In the order of their addresses.
        assert_eq!(kinds, ["port", "ping", "dns", "http"]);
        let [port, _, dns, web] = checks.as_slice() else {
            panic!("{checks:?}")
        };
        assert!(web.ignore_tls && web.active && web.url == "https://a.example");
        assert!(!port.active && port.port == Some(22) && port.hostname == "b.example");
        assert_eq!(dns.dns_server, "192.168.1.1");
        assert_eq!(web.name, "a.example");
    }

    #[test]
    fn a_checks_name_holds_no_secret_of_its_address() {
        for (address, name) in [
            ("https://cloud.example.com/", "cloud.example.com"),
            ("nas.lan:8080/health", "nas.lan:8080/health"),
            ("http://sam:secret@nas.lan/x?token=secret", "nas.lan/x"),
            ("http://nas.lan/@sam", "nas.lan/@sam"),
        ] {
            assert_eq!(address_name(address), name);
        }
    }

    #[test]
    fn alert_places_are_rewritten_not_copied() {
        for (theirs, ours) in [
            (
                "ntfy://ntfy.example.com/alerts",
                "ntfys://ntfy.example.com/alerts",
            ),
            (
                "ntfy://:tk_abc@ntfy.example.com/alerts",
                "ntfys://tk_abc@ntfy.example.com/alerts",
            ),
            (
                "ntfy://192.168.1.5:8080/alerts?scheme=http",
                "ntfy://192.168.1.5:8080/alerts",
            ),
            (
                "gotify://gotify.example.com/Abc.d",
                "gotifys://gotify.example.com/Abc.d",
            ),
            (
                "gotify://192.168.1.5/Abc?disabletls=yes",
                "gotify://192.168.1.5/Abc",
            ),
            ("discord://Tok-en_1@123456", "discord://123456/Tok-en_1"),
            ("slack://hook:T1-B2-c3@webhook", "slack://T1/B2/c3"),
        ] {
            assert_eq!(place(theirs).as_deref(), Some(ours), "{theirs}");
            assert!(crate::alerts::Destination::parse(ours).is_some(), "{ours}");
        }
        for none in [
            "ntfy://sam:secret@ntfy.example.com/alerts",
            "telegram://1:x@telegram?chats=2",
            "words",
        ] {
            assert_eq!(place(none), None, "{none}");
        }
    }

    #[test]
    fn places_of_every_account_are_listed_once_and_secrets_stay_out_of_the_rest() {
        let setup = read(&database(&[TWO_HOSTS, r#"
            INSERT INTO user_settings (id, settings) VALUES
              ('1', '{"emails":["sam@example.com"],"webhooks":["ntfy://ntfy.example.com/a","telegram://12:secret@telegram"]}'),
              ('2', '{"emails":["sam@example.com"],"webhooks":["a secret with no service"]}'), ('3', 'not json');"#].concat()))
        .unwrap();
        assert_eq!(
            setup.places,
            ["mailto:sam@example.com", "ntfys://ntfy.example.com/a"]
        );
        assert_eq!(setup.other_places, ["telegram"]);
    }

    #[test]
    fn other_files_are_refused() {
        assert_eq!(read(b"SQLite format 3\0"), Err(Refused::NotBeszel));
        assert_eq!(read(b"{}"), Err(Refused::NotBeszel));
        assert_eq!(read(&database("")), Err(Refused::NoHosts));
        assert_eq!(
            read(&database("DROP TABLE alerts;")),
            Err(Refused::NotBeszel)
        );
    }

    /// Beszel before 0.20 had no monitors, and the first ones had fewer columns.
    #[test]
    fn older_databases_are_read_too() {
        let none = [
            TWO_HOSTS,
            "DROP TABLE network_monitors; DROP TABLE system_details;",
        ]
        .concat();
        assert_eq!(read(&database(&none)).unwrap().hosts.len(), 2);
        let fewer = [TWO_HOSTS, "ALTER TABLE network_monitors DROP COLUMN server;
            ALTER TABLE network_monitors DROP COLUMN skipTlsVerify;
            INSERT INTO network_monitors (id, system, target, protocol, interval, enabled) VALUES ('1', 's2', 'c.example', 'icmp', 60, 1);"].concat();
        assert_eq!(
            read(&database(&fewer))
                .unwrap()
                .hosts
                .last()
                .unwrap()
                .checks
                .len(),
            1
        );
    }
}
