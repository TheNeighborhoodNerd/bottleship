//! TCP, DNS and ping checks (step 49e, `f138`; ping 2026-12-06): what an
//! admin adds to uptime by hand, for things with no web page to ask.
//!
//! A TCP check is up when the port accepts a connection (SSH, MQTT, a
//! database); nothing is sent and the connection is closed at once. A DNS
//! check asks a resolver (Pi-hole, AdGuard Home, a router) for one kind of
//! record of a name ([`Record`]), over UDP and again over TCP when the answer
//! was too long for that. It is up when it answers with at least one, or,
//! when the admin said what the answer should contain, when one does. A ping
//! check sends one ICMP echo and is up when the machine answers it. All go
//! through the same address rules as widgets ([`fetch::vet`]): never a
//! link-local address, never Bottleship's own or Caddy's admin port.
//!
//! A ping uses Linux's unprivileged ping socket (a datagram ICMP socket), so
//! Bottleship needs no raw sockets and no extra privileges: the system lets
//! the groups in `net.ipv4.ping_group_range` use it. Docker lets every group
//! in a container; Podman only root's (`0 0`), so a Podman install sets it
//! for Bottleship's group (docs/INSTALL.md). Where it isn't allowed,
//! [`ping_allowed`] says so and the add form explains.
//!
//! Each check is a monitor like any other, keyed by its address
//! (`tcp://nas:22`, `dns://192.168.104.2:53/nas.home`,
//! `dns://192.168.104.2:53/example.org?record=MX&has=mail.example.org`,
//! `ping://nas`), so the two-misses rule, history, the status page and the `app_down` / `app_up` alerts are the
//! uptime ones.

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use hickory_proto::op::{Header, Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::{DNSClass, Name, RData, RecordType};
use hickory_proto::serialize::binary::BinDecodable;
use rusqlite::Connection;

use crate::fetch;

/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "uptime check";
/// The most checks one Bottleship keeps.
pub const MOST: i64 = 200;
/// The longest name.
pub const MOST_NAME_CHARS: usize = 100;
/// The usual DNS port, offered first.
pub const DNS_PORT: u16 = 53;
const WAIT: Duration = Duration::from_secs(10);
/// Longest host or name (RFC 1035), and longest label.
const MOST_HOST: usize = 253;
const MOST_LABEL: usize = 63;
/// The longest text a DNS answer can be asked to contain.
pub const MOST_WANTED_CHARS: usize = 255;

/// One check, as kept and as asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    Tcp {
        host: String,
        port: u16,
    },
    Dns {
        host: String,
        port: u16,
        name: String,
        record: Record,
        /// What one of the answers has to contain (see [`wanted_ok`]).
        wanted: Option<String>,
    },
    Ping {
        host: String,
    },
    /// Signs in to a database and asks it a fixed harmless question
    /// (0.0.5). The account and password are kept beside it, never in its
    /// address ([`Login`]).
    Database {
        kind: DbKind,
        host: String,
        port: u16,
        /// The database to open; empty: the account's own.
        name: String,
        /// The connection is encrypted (and the certificate checked).
        secure: bool,
    },
}

/// Which database a [`Probe::Database`] asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbKind {
    Postgres,
    MySql,
    Redis,
    Mongo,
}

impl DbKind {
    pub const ALL: [Self; 4] = [Self::Postgres, Self::MySql, Self::Redis, Self::Mongo];

    pub fn key(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mysql",
            Self::Redis => "redis",
            Self::Mongo => "mongodb",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// The port the database listens on unless told otherwise.
    pub fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::MySql => 3306,
            Self::Redis => 6379,
            Self::Mongo => 27017,
        }
    }
}

/// The longest account name and database name kept.
pub const MOST_LOGIN_CHARS: usize = 100;
/// The longest password kept.
pub const MOST_PASSWORD_BYTES: usize = 200;

/// The sign-in of a database check, as the engine gets it: the password is
/// still sealed (and tied to the check's address); it is opened only for the
/// moment of the check.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub user: String,
    pub sealed: Option<Vec<u8>>,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("user", &self.user)
            .field("sealed", &self.sealed.as_ref().map(|_| "hidden"))
            .finish()
    }
}

/// What a DNS check asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Record {
    /// An IPv4 address.
    #[default]
    A,
    /// An IPv6 address.
    Aaaa,
    /// Another name this one stands for.
    Cname,
    /// Where its mail goes.
    Mx,
    /// Text: proof of ownership, mail rules.
    Txt,
}

impl Record {
    pub const ALL: [Self; 5] = [Self::A, Self::Aaaa, Self::Cname, Self::Mx, Self::Txt];

    /// Its name in DNS, as kept and as admins know it.
    pub fn key(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::Aaaa => "AAAA",
            Self::Cname => "CNAME",
            Self::Mx => "MX",
            Self::Txt => "TXT",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|record| record.key() == key)
    }

    fn asked(self) -> RecordType {
        match self {
            Self::A => RecordType::A,
            Self::Aaaa => RecordType::AAAA,
            Self::Cname => RecordType::CNAME,
            Self::Mx => RecordType::MX,
            Self::Txt => RecordType::TXT,
        }
    }

    /// What an answer of this kind says, as text; `None` for another kind
    /// (a resolver sends the CNAMEs it followed along with an address).
    fn text(self, data: &RData) -> Option<String> {
        let name = |name: &Name| name.to_ascii().trim_end_matches('.').to_string();
        match (self, data) {
            (Self::A, RData::A(ip)) => Some(ip.0.to_string()),
            (Self::Aaaa, RData::AAAA(ip)) => Some(ip.0.to_string()),
            (Self::Cname, RData::CNAME(other)) => Some(name(&other.0)),
            (Self::Mx, RData::MX(mail)) => {
                Some(format!("{} {}", mail.preference, name(&mail.exchange)))
            }
            // A long text comes in pieces.
            (Self::Txt, RData::TXT(text)) => {
                Some(String::from_utf8_lossy(&text.txt_data.concat()).into_owned())
            }
            _ => None,
        }
    }
}

/// The kinds, as the add form and the table name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tcp,
    Dns,
    Ping,
    Database(DbKind),
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Dns => "dns",
            Self::Ping => "ping",
            Self::Database(kind) => kind.key(),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Tcp, Self::Dns, Self::Ping]
            .into_iter()
            .chain(DbKind::ALL.map(Self::Database))
            .find(|kind| kind.key() == key)
    }
}

/// One check as the Uptime page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortCheck {
    pub id: i64,
    pub name: String,
    pub probe: Probe,
    /// A database check's account and sealed password.
    pub login: Option<Login>,
}

/// Why a check couldn't be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Name,
    Host,
    Port,
    Lookup,
    /// What the answer should contain: too long, or not an address where
    /// the answer is one.
    Wanted,
    NameTaken,
    Duplicate,
    TooMany,
    /// A database check's account name or password.
    Login,
}

fn bracketed(host: &str) -> String {
    if host.contains(':') {
        ["[", host, "]"].concat()
    } else {
        host.to_string()
    }
}

impl Probe {
    /// The monitor's address: `tcp://host:port`, `dns://host:port/name` or
    /// `ping://host`. A DNS check of another record than A, or one that wants
    /// something in the answer, has that behind a `?`.
    pub fn address(&self) -> String {
        match self {
            Self::Tcp { host, port } => format!("tcp://{}:{port}", bracketed(host)),
            Self::Dns {
                host,
                port,
                name,
                record,
                wanted,
            } => {
                let mut address = format!("dns://{}:{port}/{name}", bracketed(host));
                let mut mark = '?';
                if *record != Record::A {
                    address.push_str("?record=");
                    address.push_str(record.key());
                    mark = '&';
                }
                if let Some(wanted) = wanted {
                    address.push(mark);
                    address.push_str("has=");
                    address.push_str(&crate::web::form::encode_value(wanted));
                }
                address
            }
            Self::Ping { host } => format!("ping://{}", bracketed(host)),
            Self::Database {
                kind,
                host,
                port,
                name,
                secure,
            } => {
                let mut address = format!("{}://{}:{port}/{name}", kind.key(), bracketed(host));
                if *secure {
                    address.push_str("?secure");
                }
                address
            }
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Self::Tcp { .. } => Kind::Tcp,
            Self::Dns { .. } => Kind::Dns,
            Self::Ping { .. } => Kind::Ping,
            Self::Database { kind, .. } => Kind::Database(*kind),
        }
    }

    /// The machine it contacts.
    pub fn host(&self) -> &str {
        match self {
            Self::Tcp { host, .. }
            | Self::Dns { host, .. }
            | Self::Ping { host }
            | Self::Database { host, .. } => host,
        }
    }

    /// The port it contacts; none for a ping.
    pub fn port(&self) -> Option<u16> {
        match self {
            Self::Tcp { port, .. } | Self::Dns { port, .. } | Self::Database { port, .. } => {
                Some(*port)
            }
            Self::Ping { .. } => None,
        }
    }

    /// Reads an address [`Probe::address`] wrote; `None` for anything else
    /// (an `http` or `https` monitor).
    pub fn parse(address: &str) -> Option<Self> {
        let (kind, rest) = address.split_once("://")?;
        if kind == "ping" {
            let host = rest
                .strip_prefix('[')
                .and_then(|inner| inner.strip_suffix(']'))
                .unwrap_or(rest);
            // Only what `address` writes: an IPv6 address in brackets, and
            // nothing else with a `:`, `/` or `[` in it.
            if host.contains(':') != rest.starts_with('[') {
                return None;
            }
            return Some(Self::Ping {
                host: host_ok(host).filter(|ok| ok == host)?,
            });
        }
        if let Some(kind) = DbKind::from_key(kind) {
            // `host:port/name`, then `?secure` when encrypted: only what
            // `address` writes.
            let (rest, secure) = match rest.strip_suffix("?secure") {
                Some(rest) => (rest, true),
                None => (rest, false),
            };
            let (place, name) = rest.split_once('/')?;
            let (host, port) = place.rsplit_once(':')?;
            let host = host
                .strip_prefix('[')
                .and_then(|inner| inner.strip_suffix(']'))
                .unwrap_or(host);
            let probe = database_from(
                kind,
                host,
                port.parse().ok().filter(|port| *port > 0),
                name,
                secure,
            )
            .ok()?;
            return (probe.address() == address).then_some(probe);
        }
        let (place, name) = match kind {
            "tcp" => (rest, None),
            "dns" => {
                let (place, name) = rest.split_once('/')?;
                (place, Some(name))
            }
            _ => return None,
        };
        let (host, port) = place.rsplit_once(':')?;
        let host = host
            .strip_prefix('[')
            .and_then(|inner| inner.strip_suffix(']'))
            .unwrap_or(host);
        let host = host_ok(host)?;
        let port: u16 = port.parse().ok().filter(|port| *port > 0)?;
        Some(match name {
            None => Self::Tcp { host, port },
            Some(name) => {
                let (name, more) = name.split_once('?').unwrap_or((name, ""));
                let more = crate::web::form::FormAnswers::parse(more);
                let probe = dns_from(
                    &host,
                    Some(port),
                    name,
                    Record::from_key(more.get("record").unwrap_or("A"))?,
                    more.get("has").unwrap_or_default(),
                )
                .ok()?;
                // With a `?`, only what `address` writes.
                return (!address.contains('?') || probe.address() == address).then_some(probe);
            }
        })
    }
}

/// A host to connect to: an IP address, or a name of letters, digits, `-`
/// and dots. Given back trimmed, without a final dot.
pub fn host_ok(host: &str) -> Option<String> {
    let host = host.trim();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    labels_ok(host, |c| c.is_ascii_alphanumeric() || c == '-').then(|| host.to_ascii_lowercase())
}

/// A name to look up: like a host, and `_` is allowed (`_dmarc.example`).
pub fn name_ok(name: &str) -> Option<String> {
    let name = name.trim();
    let name = name.strip_suffix('.').unwrap_or(name);
    labels_ok(name, |c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        .then(|| name.to_ascii_lowercase())
}

fn labels_ok(text: &str, allowed: impl Fn(char) -> bool) -> bool {
    !text.is_empty()
        && text.len() <= MOST_HOST
        && text.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= MOST_LABEL
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(&allowed)
        })
}

/// How the activity log names a check: its name and what it asks
/// (review, 2026-11-20: the trail says what was probed).
pub fn log_entry(name: &str, probe: &Probe) -> String {
    format!("{name} ({})", probe.address())
}

/// Adds a TCP or DNS check. `lookup` is the name a DNS check asks for
/// (`None` for TCP).
pub fn add(
    db: &Connection,
    name: &str,
    probe_host: &str,
    port: Option<u16>,
    lookup: Option<&str>,
    now: i64,
) -> rusqlite::Result<Result<Probe, Refused>> {
    let kind = if lookup.is_some() {
        Kind::Dns
    } else {
        Kind::Tcp
    };
    match probe_from(kind, probe_host, port, lookup) {
        Ok(probe) => save(db, name, probe, now),
        Err(refused) => Ok(Err(refused)),
    }
}

/// What a DNS answer should contain, tidied: `None` when nothing was asked
/// for. Where the answer is an address it has to be a whole one, or
/// `10.0.0.1` would be found in `10.0.0.12`.
fn wanted_ok(record: Record, wanted: &str) -> Result<Option<String>, Refused> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return Ok(None);
    }
    if wanted.chars().count() > MOST_WANTED_CHARS || wanted.chars().any(char::is_control) {
        return Err(Refused::Wanted);
    }
    Ok(Some(match record {
        Record::A => wanted
            .parse::<std::net::Ipv4Addr>()
            .map_err(|_| Refused::Wanted)?
            .to_string(),
        Record::Aaaa => wanted
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| Refused::Wanted)?
            .to_string(),
        // Names are shown without their final dot.
        Record::Cname | Record::Mx => {
            let name = wanted.trim_end_matches('.').to_ascii_lowercase();
            if name.is_empty() {
                return Err(Refused::Wanted);
            }
            name
        }
        Record::Txt => wanted.to_string(),
    }))
}

/// A DNS check: the resolver (port 53 unless given), the name it is asked,
/// which record, and what one of the answers should contain (empty: any
/// answer will do).
pub fn dns_from(
    resolver: &str,
    port: Option<u16>,
    lookup: &str,
    record: Record,
    wanted: &str,
) -> Result<Probe, Refused> {
    Ok(Probe::Dns {
        host: host_ok(resolver).ok_or(Refused::Host)?,
        port: Some(port.unwrap_or(DNS_PORT))
            .filter(|port| *port > 0)
            .ok_or(Refused::Port)?,
        name: name_ok(lookup).ok_or(Refused::Lookup)?,
        record,
        wanted: wanted_ok(record, wanted)?,
    })
}

/// The database name a check opens: letters, digits, `_`, `-` and `.`, or
/// nothing (the account's own).
pub fn db_name_ok(name: &str) -> Option<String> {
    let name = name.trim();
    (name.chars().count() <= MOST_LOGIN_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
    .then(|| name.to_string())
}

/// A database check: the machine, the port (the database's own unless
/// given), the database to open and whether the connection is encrypted.
pub fn database_from(
    kind: DbKind,
    host: &str,
    port: Option<u16>,
    name: &str,
    secure: bool,
) -> Result<Probe, Refused> {
    Ok(Probe::Database {
        kind,
        host: host_ok(host).ok_or(Refused::Host)?,
        port: port.unwrap_or_else(|| kind.default_port()),
        name: db_name_ok(name)
            // Redis's databases have numbers.
            .filter(|name| {
                kind != DbKind::Redis
                    || (name.len() <= 3 && name.chars().all(|c| c.is_ascii_digit()))
            })
            .ok_or(Refused::Name)?,
        secure,
    })
}

/// The account name of a database check, tidied; `None` if it is empty, too
/// long or holds a control character.
pub fn login_name_ok(user: &str) -> Option<String> {
    let user = user.trim();
    (!user.is_empty()
        && user.chars().count() <= MOST_LOGIN_CHARS
        && !user.chars().any(char::is_control))
    .then(|| user.to_string())
}

/// The check an add form describes: a TCP check needs a port, a DNS check a
/// name to look up (its IPv4 address; [`dns_from`] asks for other records),
/// and a ping only the machine (a port or name given with it is ignored).
pub fn probe_from(
    kind: Kind,
    probe_host: &str,
    port: Option<u16>,
    lookup: Option<&str>,
) -> Result<Probe, Refused> {
    let host = host_ok(probe_host).ok_or(Refused::Host)?;
    Ok(match kind {
        Kind::Tcp => Probe::Tcp {
            host,
            port: port.filter(|port| *port > 0).ok_or(Refused::Port)?,
        },
        Kind::Dns => dns_from(&host, port, lookup.unwrap_or_default(), Record::A, "")?,
        Kind::Ping => Probe::Ping { host },
        Kind::Database(kind) => return database_from(kind, &host, port, "", false),
    })
}

/// Saves a check under `name`, unless the name is taken, the same check is
/// already kept, or there are [`MOST`] already.
pub fn save(
    db: &Connection,
    name: &str,
    probe: Probe,
    now: i64,
) -> rusqlite::Result<Result<Probe, Refused>> {
    save_with(db, name, probe, None, now)
}

/// [`save`], with a database check's account and sealed password (sealed
/// for the probe's [`Probe::address`]).
pub fn save_with(
    db: &Connection,
    name: &str,
    probe: Probe,
    login: Option<&Login>,
    now: i64,
) -> rusqlite::Result<Result<Probe, Refused>> {
    let is_database = matches!(probe, Probe::Database { .. });
    if is_database != login.is_some()
        || login.is_some_and(|login| {
            // Redis may have only a password.
            !(login.user.is_empty() && probe.kind() == Kind::Database(DbKind::Redis))
                && login_name_ok(&login.user).as_deref() != Some(login.user.as_str())
        })
    {
        return Ok(Err(Refused::Login));
    }
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MOST_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Ok(Err(Refused::Name));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM port_checks", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM port_checks WHERE name = ?1)",
        [name],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Refused::NameTaken));
    }
    if list(db)?.iter().any(|check| check.probe == probe) {
        return Ok(Err(Refused::Duplicate));
    }
    let (lookup, record, wanted) = match &probe {
        Probe::Dns {
            name,
            record,
            wanted,
            ..
        } => (
            Some(name.as_str()),
            (*record != Record::A).then(|| record.key()),
            wanted.as_deref(),
        ),
        Probe::Tcp { .. } | Probe::Ping { .. } | Probe::Database { .. } => (None, None, None),
    };
    let (dbname, secure) = match &probe {
        Probe::Database { name, secure, .. } => (Some(name.as_str()), i64::from(*secure)),
        _ => (None, 0),
    };
    db.execute(
        "INSERT INTO port_checks
             (name, kind, host, port, lookup, made_at, record, wanted, login, secret, dbname, secure)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        (
            name,
            probe.kind().key(),
            probe.host(),
            probe.port(),
            lookup,
            now,
            record,
            wanted,
            login
                .map(|login| login.user.as_str())
                .filter(|user| !user.is_empty()),
            login.and_then(|login| login.sealed.as_deref()),
            dbname,
            secure,
        ),
    )?;
    // Added again after it was removed: checked again.
    super::removed::restore(db, &probe.address())?;
    Ok(Ok(probe))
}

/// A `port_checks` row: id, name, kind, host, port, lookup, record, wanted,
/// and a database check's account, sealed password, database and `secure`.
type Row = (
    (
        i64,
        String,
        String,
        String,
        Option<u16>,
        Option<String>,
        Option<String>,
        Option<String>,
    ),
    (Option<String>, Option<Vec<u8>>, Option<String>, bool),
);

/// Every check, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<PortCheck>> {
    let rows: Vec<Row> = db
        .prepare(
            "SELECT id, name, kind, host, port, lookup, record, wanted,
                    login, secret, dbname, secure FROM port_checks
             ORDER BY name COLLATE NOCASE",
        )?
        .query_map([], |row| {
            Ok((
                (
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ),
                (row.get(8)?, row.get(9)?, row.get(10)?, row.get(11)?),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    // The table's checks keep each kind's columns as it needs them.
    Ok(rows
        .into_iter()
        .filter_map(
            |((id, name, kind, host, port, lookup, record, wanted), extra)| {
                let (user, sealed, dbname, secure) = extra;
                let mut login = None;
                let probe = match (kind.as_str(), port, lookup) {
                    (key, Some(port), _) if DbKind::from_key(key).is_some() => {
                        // Only Redis may have no account, just a password.
                        if user.is_none() && key != "redis" {
                            return None;
                        }
                        login = Some(Login {
                            user: user.unwrap_or_default(),
                            sealed,
                        });
                        Probe::Database {
                            kind: DbKind::from_key(key)?,
                            host,
                            port,
                            name: dbname.unwrap_or_default(),
                            secure,
                        }
                    }
                    ("ping", _, _) => Probe::Ping { host },
                    ("dns", Some(port), Some(lookup)) => Probe::Dns {
                        host,
                        port,
                        name: lookup,
                        record: Record::from_key(record.as_deref().unwrap_or("A"))?,
                        wanted,
                    },
                    (_, Some(port), _) => Probe::Tcp { host, port },
                    _ => return None,
                };
                Some(PortCheck {
                    id,
                    name,
                    probe,
                    login,
                })
            },
        )
        .collect())
}

/// Removes a check and its history (it isn't found by uptime any more, so
/// it would otherwise linger for 30 days). Its [`log_entry`], if it was
/// there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let Some(check) = list(db)?.into_iter().find(|check| check.id == id) else {
        return Ok(None);
    };
    let address = check.probe.address();
    db.execute("DELETE FROM port_checks WHERE id = ?1", [id])?;
    for table in ["monitors", "uptime_days", "uptime_checks"] {
        db.execute(
            &format!("DELETE FROM {table} WHERE address = ?1"),
            [&address],
        )?;
    }
    Ok(Some(log_entry(&check.name, &check.probe)))
}

/// What a change of a database check's sign-in does to its saved password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Password<'a> {
    /// Keep the sealed one as it is (the box was left empty).
    Keep,
    /// The account has none now.
    Remove,
    /// Seal this one, for the check's address.
    New(&'a str),
}

/// What [`set_login`] changed, for the activity log (never a password).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginChanged {
    pub name: String,
    pub probe: Probe,
    pub before: String,
    pub after: String,
}

/// Changes a database check's account and, when asked, its password, in the
/// same row: the check keeps its place, its history (kept by address, which
/// the sign-in is not part of), its tags and its alerts. The new password is
/// sealed again for the check's own address; the old one is never read out.
/// Nothing is changed if the account or password is refused, or if it is not
/// a database check.
pub fn set_login(
    db: &Connection,
    sealer: &crate::auth::CheckSealer,
    id: i64,
    user: &str,
    password: Password<'_>,
) -> rusqlite::Result<Result<LoginChanged, Refused>> {
    let Some(check) = list(db)?.into_iter().find(|check| check.id == id) else {
        return Ok(Err(Refused::Login));
    };
    let (Some(old), Probe::Database { .. }) = (&check.login, &check.probe) else {
        return Ok(Err(Refused::Login));
    };
    let user = user.trim();
    // Redis may have only a password.
    let user = if user.is_empty() && check.probe.kind() == Kind::Database(DbKind::Redis) {
        String::new()
    } else if let Some(user) = login_name_ok(user) {
        user
    } else {
        return Ok(Err(Refused::Login));
    };
    let sealed = match password {
        Password::Keep => old.sealed.clone(),
        Password::Remove => None,
        Password::New(password) => {
            if password.is_empty()
                || password.len() > MOST_PASSWORD_BYTES
                || password.chars().any(char::is_control)
            {
                return Ok(Err(Refused::Login));
            }
            match sealer.seal(&check.probe.address(), password) {
                Ok(sealed) => Some(sealed),
                Err(_) => return Ok(Err(Refused::Login)),
            }
        }
    };
    db.execute(
        "UPDATE port_checks SET login = ?1, secret = ?2 WHERE id = ?3",
        (
            Some(user.as_str()).filter(|user| !user.is_empty()),
            sealed.as_deref(),
            id,
        ),
    )?;
    let words = |user: &str, password: &str| {
        let who = if user.is_empty() { "no account" } else { user };
        format!(
            "{} (account {who}, {password})",
            log_entry(&check.name, &check.probe)
        )
    };
    Ok(Ok(LoginChanged {
        name: check.name.clone(),
        probe: check.probe.clone(),
        before: words(
            &old.user,
            if old.sealed.is_some() {
                "a password"
            } else {
                "no password"
            },
        ),
        after: words(
            &user,
            match password {
                Password::Keep if sealed.is_some() => "the same password",
                Password::Keep | Password::Remove => "no password",
                Password::New(_) => "a new password",
            },
        ),
    }))
}

/// One check: up or not, and how long it took.
pub async fn check(probe: &Probe) -> (bool, Option<i64>) {
    check_within(probe, WAIT).await
}

/// [`check`] waiting at most `wait` (a monitor's own timeout; U2).
pub async fn check_within(probe: &Probe, wait: Duration) -> (bool, Option<i64>) {
    let (up, ms, _) = check_within_why(probe, wait).await;
    (up, ms)
}

/// [`check_within`], and why it failed when it did (Status, 0.0.5).
pub async fn check_within_why(
    probe: &Probe,
    wait: Duration,
) -> (bool, Option<i64>, Option<super::why::Why>) {
    use super::why::Why;
    let started = Instant::now();
    let result = match probe {
        Probe::Tcp { host, port } => tcp_answers(host, *port, wait)
            .await
            .then_some(())
            .ok_or(Why::NoAnswer),
        Probe::Dns {
            host,
            port,
            name,
            record,
            wanted,
        } => dns_answers(host, *port, (name, *record), wanted.as_deref(), wait).await,
        Probe::Ping { host } => ping_answers(host, wait)
            .await
            .then_some(())
            .ok_or(Why::NoAnswer),
        // Needs its account (see `check_database`); asked without one, no
        // answer.
        Probe::Database { .. } => Err(Why::NoAnswer),
    };
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    match result {
        Ok(()) => (true, Some(ms), None),
        Err(why) => (false, None, Some(why)),
    }
}

async fn tcp_answers(host: &str, port: u16, wait: Duration) -> bool {
    let Ok(Ok(places)) = tokio::time::timeout(wait, fetch::vet(host, port)).await else {
        return false;
    };
    matches!(
        tokio::time::timeout(wait, tokio::net::TcpStream::connect(&places[..])).await,
        Ok(Ok(_))
    )
}

async fn dns_answers(
    host: &str,
    port: u16,
    (name, record): (&str, Record),
    wanted: Option<&str>,
    wait: Duration,
) -> Result<(), super::why::Why> {
    use super::why::Why::{DnsMismatch, NoAnswer};
    // The look-up of the resolver's own name counts in the time too.
    let until = tokio::time::Instant::now() + wait;
    let Ok(Ok(places)) = tokio::time::timeout_at(until, fetch::vet(host, port)).await else {
        return Err(NoAnswer);
    };
    let Some(place) = places.first().copied() else {
        return Err(NoAnswer);
    };
    let Some(question) = Question::new(name, record) else {
        return Err(NoAnswer);
    };
    let Ok(Some(packet)) = tokio::time::timeout_at(until, ask(place, &question.bytes)).await else {
        return Err(NoAnswer);
    };
    let Some(mut answer) = question.read(&packet) else {
        return Err(NoAnswer);
    };
    // Too long for one packet: asked again over TCP, as DNS has it. A
    // resolver that doesn't do TCP, or never answers there, did answer, with
    // what fitted.
    if answer.cut
        && let Ok(Some(whole)) =
            tokio::time::timeout_at(until, ask_tcp(place, &question.bytes)).await
        && let Some(whole) = question.read(&whole)
        && !whole.cut
    {
        answer = whole;
    }
    if answer.is_up(record, wanted) {
        Ok(())
    } else {
        Err(DnsMismatch)
    }
}

/// [`ask`] over TCP, where each message has its length in front.
async fn ask_tcp(place: SocketAddr, query: &[u8]) -> Option<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(place).await.ok()?;
    let length = u16::try_from(query.len()).ok()?;
    let message = [&length.to_be_bytes()[..], query].concat();
    stream.write_all(&message).await.ok()?;
    let length = stream.read_u16().await.ok()?;
    let mut answer = vec![0u8; usize::from(length)];
    stream.read_exact(&mut answer).await.ok()?;
    Some(answer)
}

/// Sends one query and gives the first answer. A connected socket only
/// hears from `place`.
async fn ask(place: SocketAddr, query: &[u8]) -> Option<Vec<u8>> {
    let local: SocketAddr = if place.is_ipv4() {
        (std::net::Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = tokio::net::UdpSocket::bind(local).await.ok()?;
    socket.connect(place).await.ok()?;
    socket.send(query).await.ok()?;
    let mut buffer = vec![0u8; 1_500];
    let got = socket.recv(&mut buffer).await.ok()?;
    buffer.truncate(got);
    Some(buffer)
}

/// Whether this system lets Bottleship send pings (see the top of this
/// file). Asked by the add form, so a check that can never pass isn't added.
pub fn ping_allowed() -> bool {
    ping_socket(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)).is_ok()
}

/// An unprivileged ping socket: the system fills in the echo's identifier
/// and gives this socket only the replies to it.
fn ping_socket(to: IpAddr) -> std::io::Result<std::net::UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let (domain, protocol) = match to {
        IpAddr::V4(_) => (Domain::IPV4, Protocol::ICMPV4),
        IpAddr::V6(_) => (Domain::IPV6, Protocol::ICMPV6),
    };
    let socket = Socket::new(domain, Type::DGRAM, Some(protocol))?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

async fn ping_answers(host: &str, wait: Duration) -> bool {
    // A ping has no port; 0 is never one of the protected ports.
    let Ok(Ok(mut places)) = tokio::time::timeout(wait, fetch::vet(host, 0)).await else {
        return false;
    };
    // IPv4 first: a machine with both is often only reachable on one, and
    // a container often has no IPv6 route (review, 2026-12-08).
    places.sort_by_key(|place| !place.is_ipv4());
    let Ok(random) = crate::auth::random_bytes::<18>() else {
        return false;
    };
    let (sequence, payload) = random.split_at(2);
    let sequence = u16::from_be_bytes([sequence[0], sequence[1]]);
    // Each address in turn, all within the one wait: up if any answers.
    let each = async {
        for place in places.iter().map(SocketAddr::ip) {
            let request = echo_request(place.is_ipv4(), sequence, payload);
            if echo(place, &request).await {
                return true;
            }
        }
        false
    };
    tokio::time::timeout(wait, each)
        .await
        .is_ok_and(|answered| answered)
}

/// Sends the echo and waits for its reply. The system hands this socket
/// only replies carrying its identifier; the sequence and random payload
/// make sure it is this echo's.
async fn echo(place: IpAddr, request: &[u8]) -> bool {
    let Ok(socket) = ping_socket(place).and_then(tokio::net::UdpSocket::from_std) else {
        return false;
    };
    if socket.connect(SocketAddr::new(place, 0)).await.is_err()
        || socket.send(request).await.is_err()
    {
        return false;
    }
    let mut buffer = vec![0u8; 1_500];
    // Anything else that comes is passed by; an error (unreachable) is an
    // answer of "down", and the next address is tried.
    while let Ok(got) = socket.recv(&mut buffer).await {
        if echo_answered(request, buffer.get(..got).unwrap_or_default()) {
            return true;
        }
    }
    false
}

/// An echo request (ICMP type 8, or 128 for IPv6) with this sequence number
/// and payload. The identifier is left 0: the system puts the socket's own
/// in. The checksum is filled in for IPv4 (the system does IPv6's).
pub fn echo_request(v4: bool, sequence: u16, payload: &[u8]) -> Vec<u8> {
    let mut request = Vec::with_capacity(8 + payload.len());
    request.extend_from_slice(&[if v4 { 8 } else { 128 }, 0, 0, 0, 0, 0]);
    request.extend_from_slice(&sequence.to_be_bytes());
    request.extend_from_slice(payload);
    if v4 {
        let [high, low] = internet_checksum(&request).to_be_bytes();
        request[2] = high;
        request[3] = low;
    }
    request
}

/// The ones' complement sum of RFC 1071.
fn internet_checksum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes
        .chunks(2)
        .map(|pair| {
            u32::from(u16::from_be_bytes([
                pair[0],
                pair.get(1).copied().unwrap_or(0),
            ]))
        })
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !u16::try_from(sum).unwrap_or(u16::MAX)
}

/// Whether `answer` is the reply to `request`: an echo reply (type 0, or
/// 129 for IPv6) with the same sequence number and payload. The identifier
/// isn't compared: the system set it, and only hands this socket its own.
/// An IPv4 header in front (some systems keep it) is passed over.
pub fn echo_answered(request: &[u8], answer: &[u8]) -> bool {
    let v4 = request.first() == Some(&8);
    let answer = match answer.first() {
        Some(first) if v4 && first >> 4 == 4 => answer
            .get(usize::from(first & 0x0f) * 4..)
            .unwrap_or_default(),
        _ => answer,
    };
    let reply = if v4 { 0 } else { 129 };
    answer.len() == request.len()
        && answer.first() == Some(&reply)
        && answer.get(1) == Some(&0)
        && answer.get(6..) == request.get(6..)
}

/// What a DNS message starts with; the question follows.
const HEADER_BYTES: usize = 12;

/// One question to a resolver.
struct Question {
    id: u16,
    name: Name,
    record: Record,
    bytes: Vec<u8>,
}

/// What a resolver answered.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    /// The records of the kind asked for, as text.
    records: Vec<String>,
    /// It didn't fit in the packet (DNS's "truncated").
    cut: bool,
}

impl Question {
    /// Asks for `name`'s `record`, recursion wanted, with an id nobody can
    /// guess.
    fn new(name: &str, record: Record) -> Option<Self> {
        let id = crate::auth::random_bytes::<2>()
            .map(u16::from_be_bytes)
            .ok()?;
        let name = Name::from_ascii([&name_ok(name)?, "."].concat()).ok()?;
        let mut message = Message::new(id, MessageType::Query, OpCode::Query);
        message.metadata.recursion_desired = true;
        message.add_query(Query::query(name.clone(), record.asked()));
        let bytes = message.to_vec().ok()?;
        Some(Self {
            id,
            name,
            record,
            bytes,
        })
    }

    /// The answer in `packet`, when it is the reply to this question: its
    /// id, the same one question echoed back (review, 2026-11-20: not only
    /// the 16-bit id) and no error. `None` too for one that can't be read:
    /// broken off, or with names that point in circles. One that says itself
    /// it is cut may stop in the middle of a record: that is an answer with
    /// nothing in it yet.
    fn read(&self, packet: &[u8]) -> Option<Answer> {
        let Ok(message) = Message::from_vec(packet) else {
            return self.is_cut_reply(packet).then(|| Answer {
                records: Vec::new(),
                cut: true,
            });
        };
        let [asked] = message.queries.as_slice() else {
            return None;
        };
        let ours = message.metadata.id == self.id
            && message.metadata.message_type == MessageType::Response
            && message.metadata.op_code == OpCode::Query
            && message.metadata.response_code == ResponseCode::NoError
            && asked.query_type() == self.record.asked()
            && asked.query_class() == DNSClass::IN
            && *asked.name() == self.name;
        ours.then(|| Answer {
            records: message
                .answers
                .iter()
                .filter_map(|answer| self.record.text(&answer.data))
                .collect(),
            cut: message.metadata.truncation,
        })
    }

    /// Whether `packet`, which can't be read whole, is the reply to this
    /// question and says it is cut: judged on its start, the header and the
    /// question echoed back.
    fn is_cut_reply(&self, packet: &[u8]) -> bool {
        let Ok(header) = Header::from_bytes(packet) else {
            return false;
        };
        let asked = self.bytes.get(HEADER_BYTES..).unwrap_or_default();
        let echoed = packet.get(HEADER_BYTES..HEADER_BYTES + asked.len());
        header.metadata.truncation
            && header.metadata.id == self.id
            && header.metadata.message_type == MessageType::Response
            && header.metadata.op_code == OpCode::Query
            && header.metadata.response_code == ResponseCode::NoError
            && header.counts.queries == 1
            && echoed.is_some_and(|echoed| echoed.eq_ignore_ascii_case(asked))
    }
}

impl Answer {
    /// Whether the check is up. An answer still cut counts when anything
    /// will do: the resolver answered.
    fn is_up(&self, record: Record, wanted: Option<&str>) -> bool {
        let Some(wanted) = wanted else {
            return !self.records.is_empty() || self.cut;
        };
        self.records.iter().any(|found| match record {
            // A whole address (see `wanted_ok`).
            Record::A | Record::Aaaa => found == wanted,
            // A whole name, with or without the mail server's rank before
            // it: `mail.example.org` is not `mail.example.org.evil.net`.
            Record::Cname | Record::Mx => {
                let found = found.to_lowercase();
                let name = match record {
                    Record::Mx => found
                        .split_once(' ')
                        .map_or(found.as_str(), |(_, name)| name),
                    _ => found.as_str(),
                };
                found == wanted.to_lowercase() || name == wanted.to_lowercase()
            }
            Record::Txt => found
                .to_lowercase()
                .contains(wanted.to_lowercase().as_str()),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    #[test]
    fn addresses_go_both_ways() {
        for probe in [
            Probe::Tcp {
                host: "nas".into(),
                port: 22,
            },
            Probe::Tcp {
                host: "fd00::5".into(),
                port: 1883,
            },
            Probe::Dns {
                host: "192.168.104.2".into(),
                port: 53,
                name: "nas.home".into(),
                record: Record::A,
                wanted: None,
            },
            dns_from("fd00::2", Some(5353), "nas.home", Record::Aaaa, "FD00:0::9").unwrap(),
            dns_from("nas", None, "example.org", Record::Mx, "").unwrap(),
            dns_from("nas", None, "nas.home", Record::A, "192.168.104.9").unwrap(),
            dns_from(
                "nas",
                None,
                "example.org",
                Record::Txt,
                "v=spf1 a&b?c/d #é+%20",
            )
            .unwrap(),
            Probe::Ping { host: "nas".into() },
            Probe::Ping {
                host: "fd00::5".into(),
            },
        ] {
            assert_eq!(Probe::parse(&probe.address()), Some(probe.clone()));
        }
        assert_eq!(
            Probe::Ping {
                host: "fd00::5".into()
            }
            .address(),
            "ping://[fd00::5]"
        );
        assert_eq!(
            Probe::Tcp {
                host: "fd00::5".into(),
                port: 1883
            }
            .address(),
            "tcp://[fd00::5]:1883"
        );
        for other in [
            "http://nas:80",
            "https://nas",
            "tcp://nas",
            "tcp://nas:0",
            "tcp://na s:22",
            "dns://192.168.104.2:53",
            "dns://192.168.104.2:53/bad name",
            "dns://nas:53/nas.home?record=A",
            "dns://nas:53/nas.home?record=SOA",
            "dns://nas:53/nas.home?has=nas",
            "dns://nas:53/nas.home?record=MX&has=",
            "dns://nas:53/nas.home?has=x&record=TXT",
            "dns://nas:53/nas.home?",
            "ping://",
            "ping://na s",
            "ping://nas:22",
            "ping://nas/x",
            "ping://NAS",
            "ping://fd00::5",
            "ping://[nas]",
        ] {
            assert_eq!(Probe::parse(other), None, "{other}");
        }
    }

    #[test]
    fn hosts_and_names_are_plain() {
        assert_eq!(host_ok(" NAS.home. ").as_deref(), Some("nas.home"));
        assert_eq!(host_ok("192.168.104.2").as_deref(), Some("192.168.104.2"));
        assert_eq!(host_ok("::1").as_deref(), Some("::1"));
        assert_eq!(
            name_ok("_dmarc.example.org").as_deref(),
            Some("_dmarc.example.org")
        );
        for bad in [
            "",
            ".",
            "a..b",
            "-a",
            "a-",
            "a/b",
            "a b",
            "a@b",
            "http://a",
            &"a".repeat(64),
        ] {
            assert_eq!(host_ok(bad), None, "{bad:?}");
        }
        assert_eq!(host_ok("_x"), None, "no underscore in a host");
        assert_eq!(name_ok(&["a"; 130].join(".")), None, "too long");
    }

    #[test]
    fn checks_are_added_once_and_removed_with_their_history() {
        let db = db();
        let ssh = add(&db, "NAS SSH", "nas", Some(22), None, 1)
            .unwrap()
            .unwrap();
        let dns = add(&db, "Pi-hole", "192.168.104.2", None, Some("nas.home"), 1)
            .unwrap()
            .unwrap();
        assert_eq!(dns.address(), "dns://192.168.104.2:53/nas.home");
        assert_eq!(
            add(&db, "NAS SSH", "nas2", Some(22), None, 1).unwrap(),
            Err(Refused::NameTaken)
        );
        assert_eq!(
            add(&db, "Again", "NAS.", Some(22), None, 1).unwrap(),
            Err(Refused::Duplicate)
        );
        assert_eq!(
            add(&db, "X", "nas", None, None, 1).unwrap(),
            Err(Refused::Port)
        );
        assert_eq!(
            add(&db, "X", "nas", Some(0), None, 1).unwrap(),
            Err(Refused::Port)
        );
        assert_eq!(
            add(&db, "X", "n as", Some(1), None, 1).unwrap(),
            Err(Refused::Host)
        );
        assert_eq!(
            add(&db, " ", "nas", Some(1), None, 1).unwrap(),
            Err(Refused::Name)
        );
        assert_eq!(
            add(&db, "X", "nas", None, Some("a b"), 1).unwrap(),
            Err(Refused::Lookup)
        );
        let checks = list(&db).unwrap();
        assert_eq!(
            checks.iter().map(|c| c.probe.clone()).collect::<Vec<_>>(),
            [ssh.clone(), dns]
        );
        // A round of uptime leaves history; removing the check removes it.
        let target = crate::uptime::Target {
            address: ssh.address(),
            name: "NAS SSH".into(),
            trusted: None,
            health: None,
            timing: Default::default(),
            exact: false,
            login: None,
        };
        crate::uptime::record(&db, &[(target, true, Some(3))], 100).unwrap();
        assert_eq!(
            remove(&db, checks[0].id).unwrap().as_deref(),
            Some("NAS SSH (tcp://nas:22)")
        );
        let left: i64 = db
            .query_row(
                "SELECT (SELECT count(*) FROM monitors) + (SELECT count(*) FROM uptime_checks)
                      + (SELECT count(*) FROM uptime_days)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
        assert_eq!(remove(&db, checks[0].id).unwrap(), None);
    }

    /// The resolver's reply to `question`, with these answers.
    fn reply(question: &[u8], answers: Vec<RData>) -> Message {
        let mut message = Message::from_vec(question).unwrap();
        let name = message.queries[0].name().clone();
        message.metadata.message_type = MessageType::Response;
        message.answers = answers
            .into_iter()
            .map(|data| hickory_proto::rr::Record::from_rdata(name.clone(), 60, data))
            .collect();
        message
    }

    fn name(text: &str) -> Name {
        Name::from_ascii(text).unwrap()
    }

    fn address(text: &str) -> RData {
        RData::A(hickory_proto::rr::rdata::A(text.parse().unwrap()))
    }

    #[test]
    fn a_dns_question_is_well_formed_and_only_its_reply_counts() {
        let question = Question::new("nas.home", Record::A).unwrap();
        let id = question.id.to_be_bytes();
        assert_eq!(
            question.bytes,
            [
                id[0], id[1], 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 3, b'n', b'a', b's', 4, b'h', b'o',
                b'm', b'e', 0, 0, 1, 0, 1
            ]
        );
        let good = reply(&question.bytes, vec![address("192.168.104.9")]);
        let read = |message: &Message| question.read(&message.to_vec().unwrap());
        assert_eq!(
            read(&good),
            Some(Answer {
                records: vec!["192.168.104.9".into()],
                cut: false
            })
        );
        assert_eq!(question.read(&question.bytes), None, "a question");
        let changed = |change: &dyn Fn(&mut Message)| {
            let mut message = good.clone();
            change(&mut message);
            read(&message)
        };
        assert_eq!(
            changed(&|message| message.metadata.id = question.id.wrapping_add(1)),
            None,
            "other id"
        );
        for wrong in [ResponseCode::NXDomain, ResponseCode::ServFail] {
            assert_eq!(
                changed(&|message| message.metadata.response_code = wrong),
                None
            );
        }
        for other in [
            Query::query(name("other.home."), RecordType::A),
            Query::query(name("nas.home."), RecordType::AAAA),
        ] {
            assert_eq!(
                changed(&|message| message.queries = vec![other.clone()]),
                None,
                "another question"
            );
        }
        assert_eq!(changed(&|message| message.queries.clear()), None);
    }

    #[test]
    fn a_cut_off_or_looping_answer_is_refused() {
        let question = Question::new("nas.home", Record::Cname).unwrap();
        let alias = hickory_proto::rr::rdata::CNAME(name("box.home."));
        let whole = reply(&question.bytes, vec![RData::CNAME(alias)])
            .to_vec()
            .unwrap();
        assert!(question.read(&whole).is_some());
        for at in 0..whole.len() {
            assert_eq!(question.read(&whole[..at]), None, "cut at {at}");
        }
        // An answer whose name points at itself.
        let mut looped = question.bytes.clone();
        looped[2] = 0x81;
        looped[3] = 0x80;
        looped[7] = 1;
        let here = u8::try_from(looped.len()).unwrap();
        looped.extend_from_slice(&[0xc0, here, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xc0, here]);
        assert_eq!(question.read(&looped), None);
    }

    #[test]
    fn each_record_is_read_and_compared() {
        use hickory_proto::rr::rdata::{AAAA, CNAME, MX, TXT};
        let alias = || RData::CNAME(CNAME(name("Box.home.")));
        let up = |record: Record, answers: Vec<RData>, wanted: &str| {
            let question = Question::new("example.org", record).unwrap();
            let bytes = reply(&question.bytes, answers).to_vec().unwrap();
            let wanted = wanted_ok(record, wanted).unwrap();
            question
                .read(&bytes)
                .unwrap()
                .is_up(record, wanted.as_deref())
        };
        // The CNAME it followed isn't the address asked for.
        let followed = || vec![alias(), address("10.0.0.12")];
        assert!(up(Record::A, followed(), ""));
        assert!(up(Record::A, followed(), "10.0.0.12"));
        assert!(!up(Record::A, followed(), "10.0.0.1"), "a whole address");
        assert!(!up(Record::A, vec![alias()], ""));
        assert!(!up(Record::A, vec![], ""));
        let six = || vec![RData::AAAA(AAAA("fd00::9".parse().unwrap()))];
        assert!(up(Record::Aaaa, six(), "FD00:0:0::9"));
        assert!(!up(Record::Aaaa, six(), "fd00::99"));
        assert!(up(Record::Cname, vec![alias()], "box.HOME."));
        assert!(!up(Record::Cname, vec![alias()], "other.home"));
        let mail = || {
            vec![
                RData::MX(MX::new(10, name("mail.example.org."))),
                RData::MX(MX::new(20, name("spare.example.net."))),
            ]
        };
        assert!(up(Record::Mx, mail(), "spare.example.net"));
        assert!(up(Record::Mx, mail(), "10 mail.example.org"));
        // A whole name, not a piece of one.
        assert!(!up(Record::Mx, mail(), "mail.example"));
        assert!(!up(Record::Mx, mail(), "ail.example.org"));
        let tricky = || {
            vec![
                RData::MX(MX::new(10, name("mail.example.org.evil.net."))),
                RData::MX(MX::new(10, name("evilmail.example.org."))),
            ]
        };
        assert!(!up(Record::Mx, tricky(), "mail.example.org"));
        let alias_of = |text: &str| vec![RData::CNAME(CNAME(name(text)))];
        assert!(!up(
            Record::Cname,
            alias_of("box.home.evil.net."),
            "box.home"
        ));
        assert!(up(Record::Cname, alias_of("box.home."), "BOX.home"));
        assert!(!up(Record::Mx, mail(), "mail.example.com"));
        // One text in two pieces.
        let text = || {
            vec![RData::TXT(TXT::new(vec![
                "v=spf1 include:_spf.exa".into(),
                "mple.org -all".into(),
            ]))]
        };
        assert!(up(Record::Txt, text(), "_spf.example.org"));
        assert!(!up(Record::Txt, text(), "+all"));
    }

    #[test]
    fn what_an_answer_should_contain_is_checked_when_typed() {
        assert_eq!(wanted_ok(Record::Txt, "  "), Ok(None));
        assert_eq!(
            wanted_ok(Record::Mx, " Mail.Example.org. "),
            Ok(Some("mail.example.org".into()))
        );
        for (record, bad) in [
            (Record::A, "nas"),
            (Record::A, "fd00::9"),
            (Record::Aaaa, "10.0.0.1"),
            (Record::Cname, "."),
            (Record::Txt, "a\nb"),
            (Record::Txt, "a".repeat(MOST_WANTED_CHARS + 1).as_str()),
        ] {
            assert_eq!(wanted_ok(record, bad), Err(Refused::Wanted), "{bad:?}");
        }
        for record in Record::ALL {
            assert_eq!(Record::from_key(record.key()), Some(record));
        }
        assert_eq!(Record::from_key("SOA"), None);
    }

    #[test]
    fn record_checks_are_kept_as_they_were_added() {
        let db = db();
        let made = [
            dns_from("nas", None, "example.org", Record::Mx, "mail.example.org").unwrap(),
            dns_from("nas", None, "example.org", Record::A, "").unwrap(),
            dns_from("nas", None, "example.org", Record::Txt, "v=spf1").unwrap(),
        ];
        for (at, probe) in made.iter().enumerate() {
            save(&db, &format!("check {at}"), probe.clone(), 1)
                .unwrap()
                .unwrap();
        }
        let kept: Vec<Probe> = list(&db).unwrap().into_iter().map(|c| c.probe).collect();
        assert_eq!(kept, made);
        assert_eq!(
            save(&db, "again", made[0].clone(), 1).unwrap(),
            Err(Refused::Duplicate)
        );
        // Only a DNS check has a record.
        assert!(
            db.execute("UPDATE port_checks SET kind = 'tcp', lookup = NULL", [])
                .is_err()
        );
    }

    #[tokio::test]
    async fn an_open_port_is_up_and_a_closed_one_down() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let open = Probe::Tcp {
            host: "127.0.0.1".into(),
            port,
        };
        let (up, ms) = check(&open).await;
        assert!(up);
        assert!(ms.is_some());
        drop(listener);
        assert_eq!(check(&open).await, (false, None));
    }

    #[tokio::test]
    async fn a_resolver_that_answers_is_up_and_one_that_says_no_is_down() {
        let resolver = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = resolver.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut buffer = [0u8; 512];
            for answers in [vec![address("192.168.104.9")], vec![]] {
                let (got, from) = resolver.recv_from(&mut buffer).await.unwrap();
                let answer = reply(&buffer[..got], answers).to_vec().unwrap();
                resolver.send_to(&answer, from).await.unwrap();
            }
        });
        let probe = dns_from("127.0.0.1", Some(port), "nas.home", Record::A, "").unwrap();
        assert!(check(&probe).await.0);
        assert!(!check(&probe).await.0);
    }

    #[test]
    fn an_answer_cut_inside_a_record_is_still_an_answer() {
        let question = Question::new("nas.home", Record::A).unwrap();
        let mut message = reply(&question.bytes, vec![address("192.168.104.9")]);
        message.metadata.truncation = true;
        let whole = message.to_vec().unwrap();
        let cut = || {
            Some(Answer {
                records: Vec::new(),
                cut: true,
            })
        };
        for at in 0..whole.len() {
            // Not before the question was echoed back whole.
            let expected = if at < question.bytes.len() {
                None
            } else {
                cut()
            };
            assert_eq!(question.read(&whole[..at]), expected, "cut at {at}");
        }
        let short = &whole[..whole.len() - 2];
        let changed = |at: usize, to: u8| {
            let mut bytes = short.to_vec();
            bytes[at] = to;
            question.read(&bytes)
        };
        assert_eq!(changed(0, !short[0]), None, "other id");
        assert_eq!(changed(2, 0x03), None, "a question");
        assert_eq!(changed(2, 0x81), None, "doesn't say it is cut");
        assert_eq!(changed(3, 0x82), None, "SERVFAIL");
        assert_eq!(changed(5, 2), None, "two questions");
        assert_eq!(changed(13, b'x'), None, "another name");
        assert_eq!(changed(13, b'N'), cut(), "the same name");
    }

    /// Over UDP only the start of an answer, stopping inside a record, and
    /// over TCP all of it. With `silent`, TCP takes the question and says
    /// nothing.
    async fn cutting_resolver(silent: bool) -> u16 {
        use hickory_proto::rr::rdata::TXT;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = tcp.local_addr().unwrap().port();
        let udp = tokio::net::UdpSocket::bind(("127.0.0.1", port))
            .await
            .unwrap();
        let answers = || {
            let mut texts = vec![RData::TXT(TXT::new(vec!["x".repeat(250)])); 4];
            texts.push(RData::TXT(TXT::new(vec!["the last one".into()])));
            texts
        };
        tokio::spawn(async move {
            let mut buffer = [0u8; 512];
            let (got, from) = udp.recv_from(&mut buffer).await.unwrap();
            let mut short = reply(&buffer[..got], answers());
            short.metadata.truncation = true;
            let short = short.to_vec().unwrap();
            udp.send_to(&short[..512], from).await.unwrap();
            let (mut stream, _) = tcp.accept().await.unwrap();
            let length = stream.read_u16().await.unwrap();
            let mut question = vec![0u8; usize::from(length)];
            stream.read_exact(&mut question).await.unwrap();
            if silent {
                std::future::pending::<()>().await;
            }
            let whole = reply(&question, answers()).to_vec().unwrap();
            stream
                .write_u16(u16::try_from(whole.len()).unwrap())
                .await
                .unwrap();
            stream.write_all(&whole).await.unwrap();
        });
        port
    }

    #[tokio::test]
    async fn an_answer_too_long_for_one_packet_is_asked_for_again() {
        let port = cutting_resolver(false).await;
        let wanted = Some("the last one");
        let wait = Duration::from_secs(5);
        let asked = ("example.org", Record::Txt);
        assert!(
            dns_answers("127.0.0.1", port, asked, wanted, wait)
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn a_resolver_silent_over_tcp_did_answer() {
        let wait = Duration::from_millis(300);
        let asked = ("example.org", Record::Txt);
        let port = cutting_resolver(true).await;
        assert!(
            dns_answers("127.0.0.1", port, asked, None, wait)
                .await
                .is_ok()
        );
        // But what it should contain was never seen.
        let port = cutting_resolver(true).await;
        assert_eq!(
            dns_answers("127.0.0.1", port, asked, Some("the last one"), wait).await,
            Err(crate::uptime::why::Why::DnsMismatch)
        );
    }

    #[test]
    fn a_ping_check_is_kept_without_a_port() {
        let db = db();
        let probe = probe_from(Kind::Ping, " Printer.home. ", Some(80), Some("x")).unwrap();
        assert_eq!(
            probe,
            Probe::Ping {
                host: "printer.home".into()
            }
        );
        let saved = save(&db, "Printer", probe.clone(), 1).unwrap().unwrap();
        assert_eq!(saved.address(), "ping://printer.home");
        assert_eq!(
            save(&db, "Again", probe.clone(), 1).unwrap(),
            Err(Refused::Duplicate)
        );
        // A TCP check of the same machine is another check.
        add(&db, "Printer web", "printer.home", Some(80), None, 1)
            .unwrap()
            .unwrap();
        let checks = list(&db).unwrap();
        assert_eq!(checks.len(), 2);
        assert_eq!(checks[0].probe, probe);
        let port: Option<i64> = db
            .query_row(
                "SELECT port FROM port_checks WHERE kind = 'ping'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(port, None);
        assert_eq!(
            probe_from(Kind::Ping, "n as", None, None),
            Err(Refused::Host)
        );
        assert_eq!(
            remove(&db, checks[0].id).unwrap().as_deref(),
            Some("Printer (ping://printer.home)")
        );
    }

    #[test]
    fn the_table_refuses_a_ping_with_a_port_or_a_port_check_without_one() {
        let db = db();
        for (kind, port) in [("ping", Some(7)), ("tcp", None)] {
            assert!(
                db.execute(
                    "INSERT INTO port_checks (name, kind, host, port, made_at)
                     VALUES ('x', ?1, 'nas', ?2, 1)",
                    (kind, port),
                )
                .is_err(),
                "{kind}"
            );
        }
    }

    #[test]
    fn kinds_have_keys() {
        for kind in [Kind::Tcp, Kind::Dns, Kind::Ping] {
            assert_eq!(Kind::from_key(kind.key()), Some(kind));
        }
        assert_eq!(Kind::from_key("http"), None);
    }

    #[test]
    fn an_echo_request_is_well_formed() {
        let request = echo_request(true, 1, &[]);
        assert_eq!(request, [8, 0, 0xf7, 0xfe, 0, 0, 0, 1]);
        // A packet with its checksum in sums to 0 (RFC 1071).
        assert_eq!(internet_checksum(&request), 0);
        let odd = echo_request(true, 0xbeef, &[1, 2, 3]);
        assert_eq!(internet_checksum(&odd), 0);
        // IPv6's checksum is the system's.
        assert_eq!(echo_request(false, 2, &[9]), [128, 0, 0, 0, 0, 0, 0, 2, 9]);
    }

    #[test]
    fn only_the_reply_to_this_echo_counts() {
        let request = echo_request(true, 0x0102, &[7, 7, 7]);
        // The reply: type 0, any checksum and identifier (the system's).
        let reply = [0, 0, 0xaa, 0xbb, 0x12, 0x34, 1, 2, 7, 7, 7];
        assert!(echo_answered(&request, &reply));
        // With an IPv4 header in front (20 bytes).
        let mut with_header = vec![0x45; 1];
        with_header.extend_from_slice(&[0; 19]);
        with_header.extend_from_slice(&reply);
        assert!(echo_answered(&request, &with_header));
        for wrong in [
            vec![8, 0, 0, 0, 0, 0, 1, 2, 7, 7, 7], // a request, not a reply
            vec![0, 1, 0, 0, 0, 0, 1, 2, 7, 7, 7], // another code
            vec![0, 0, 0, 0, 0, 0, 1, 3, 7, 7, 7], // another sequence
            vec![0, 0, 0, 0, 0, 0, 1, 2, 7, 7, 8], // another payload
            vec![0, 0, 0, 0, 0, 0, 1, 2, 7, 7],    // cut short
            vec![],
        ] {
            assert!(!echo_answered(&request, &wrong), "{wrong:?}");
        }
        let request = echo_request(false, 5, &[1]);
        assert!(echo_answered(&request, &[129, 0, 9, 9, 3, 3, 0, 5, 1]));
        assert!(!echo_answered(&request, &[0, 0, 9, 9, 3, 3, 0, 5, 1]));
    }

    /// A real ping, where this system allows them (CI's container may not).
    #[tokio::test]
    async fn this_machine_answers_a_ping_and_a_test_address_does_not() {
        if !ping_allowed() {
            return;
        }
        let here = Probe::Ping {
            host: "127.0.0.1".into(),
        };
        let (up, ms) = check_within(&here, Duration::from_secs(2)).await;
        assert!(up);
        assert!(ms.is_some());
        // 192.0.2.0/24 is for documentation (RFC 5737): nothing answers.
        let nowhere = Probe::Ping {
            host: "192.0.2.1".into(),
        };
        let (up, ms) = check_within(&nowhere, Duration::from_millis(300)).await;
        assert!(!up);
        assert_eq!(ms, None);
        // Never a link-local address (where cloud machines keep secrets).
        let metadata = Probe::Ping {
            host: "169.254.169.254".into(),
        };
        assert!(!check_within(&metadata, Duration::from_millis(300)).await.0);
    }

    #[test]
    fn a_database_check_has_an_address_without_its_account_or_password() {
        let probe =
            database_from(DbKind::Postgres, "db.example.org", None, "app_db", true).unwrap();
        assert_eq!(
            probe.address(),
            "postgres://db.example.org:5432/app_db?secure"
        );
        assert_eq!(Probe::parse(&probe.address()), Some(probe));
        let plain = database_from(DbKind::Postgres, "192.0.2.7", Some(6543), "", false).unwrap();
        assert_eq!(plain.address(), "postgres://192.0.2.7:6543/");
        assert_eq!(Probe::parse(&plain.address()), Some(plain));
        let v6 = database_from(DbKind::Postgres, "2001:db8::7", None, "x", false).unwrap();
        assert_eq!(Probe::parse(&v6.address()), Some(v6));
        // Only what `address` writes.
        for odd in [
            "postgres://db.example.org:5432",
            "postgres://user:pass@db.example.org:5432/app",
            "postgres://db.example.org:5432/app?secure=1",
            "postgres://db.example.org:5432/ap p",
            "postgres://db.example.org:0/app",
            "postgres://db.example.org:5432/app/more",
        ] {
            assert_eq!(Probe::parse(odd), None, "{odd}");
        }
        assert_eq!(db_name_ok("a b"), None);
        assert_eq!(db_name_ok(" app-1.x "), Some("app-1.x".to_string()));
        assert_eq!(login_name_ok("  "), None);
        assert_eq!(login_name_ok("watch\n"), Some("watch".to_string()));
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_database_check_is_kept_with_its_sealed_password_and_never_without_an_account() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let probe = database_from(DbKind::Postgres, "db.example.org", None, "app", true).unwrap();
        let login = Login {
            user: "watch".into(),
            sealed: Some(vec![9, 8, 7]),
        };
        // No account, or an account on a check that takes none: refused.
        assert_eq!(
            save(&db, "Main", probe.clone(), 1).unwrap(),
            Err(Refused::Login)
        );
        let tcp = Probe::Tcp {
            host: "nas.home".into(),
            port: 22,
        };
        assert_eq!(
            save_with(&db, "Nas", tcp, Some(&login), 1).unwrap(),
            Err(Refused::Login)
        );
        assert!(
            save_with(&db, "Main", probe.clone(), Some(&login), 1)
                .unwrap()
                .is_ok()
        );
        let listed = list(&db).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].probe, probe);
        assert_eq!(listed[0].login.as_ref(), Some(&login));
        // The password is nowhere in the address, and not in Debug output.
        assert!(!format!("{:?}", listed[0].login).contains("9, 8, 7"));
        // Removing the check removes its password with it.
        remove(&db, listed[0].id).unwrap();
        let left: i64 = db
            .query_row("SELECT count(*) FROM port_checks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_redis_check_takes_a_database_number_and_may_have_only_a_password() {
        let probe = database_from(DbKind::Redis, "cache.example.org", None, "3", false).unwrap();
        assert_eq!(probe.address(), "redis://cache.example.org:6379/3");
        assert_eq!(Probe::parse(&probe.address()), Some(probe.clone()));
        let none = database_from(DbKind::Redis, "cache.example.org", None, "", true).unwrap();
        assert_eq!(none.address(), "redis://cache.example.org:6379/?secure");
        // A name is not a Redis database; neither is a long number.
        for odd in ["app", "3a", "1234", "-1"] {
            assert_eq!(
                database_from(DbKind::Redis, "cache.example.org", None, odd, false),
                Err(Refused::Name),
                "{odd}"
            );
        }

        // An empty account is only for Redis, which may have just a password.
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let only_password = Login {
            user: String::new(),
            sealed: Some(vec![1, 2, 3]),
        };
        let postgres =
            database_from(DbKind::Postgres, "db.example.org", None, "app", false).unwrap();
        assert_eq!(
            save_with(&db, "Db", postgres, Some(&only_password), 1).unwrap(),
            Err(Refused::Login)
        );
        assert!(
            save_with(&db, "Cache", none.clone(), Some(&only_password), 1)
                .unwrap()
                .is_ok()
        );
        let listed = list(&db).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].probe, none);
        assert_eq!(listed[0].login.as_ref(), Some(&only_password));
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_mongodb_check_has_its_own_port_and_always_needs_an_account() {
        let probe = database_from(DbKind::Mongo, "db.example.org", None, "", false).unwrap();
        assert_eq!(probe.address(), "mongodb://db.example.org:27017/");
        assert_eq!(Probe::parse(&probe.address()), Some(probe.clone()));
        let kept = database_from(DbKind::Mongo, "db.example.org", None, "app", true).unwrap();
        assert_eq!(kept.address(), "mongodb://db.example.org:27017/app?secure");
        assert_eq!(Probe::parse(&kept.address()), Some(kept));
        // Unlike Redis, an empty account is refused.
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let none = Login {
            user: String::new(),
            sealed: Some(vec![1]),
        };
        assert_eq!(
            save_with(&db, "Docs", probe.clone(), Some(&none), 1).unwrap(),
            Err(Refused::Login)
        );
        let account = Login {
            user: "watch".into(),
            sealed: Some(vec![1]),
        };
        assert!(
            save_with(&db, "Docs", probe, Some(&account), 1)
                .unwrap()
                .is_ok()
        );
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_checks_account_and_password_change_in_place_and_its_history_stays() {
        let sealer = crate::auth::CheckSealer::for_tests();
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let probe = database_from(DbKind::Postgres, "db.example.org", None, "app", false).unwrap();
        let address = probe.address();
        let first = Login {
            user: "watch".into(),
            sealed: Some(sealer.seal(&address, "old-secret").unwrap()),
        };
        save_with(&db, "Main", probe.clone(), Some(&first), 1)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        // What the check has built up under its address.
        db.execute(
            "INSERT INTO monitors (address, name, up, since, seen_at) VALUES (?1, 'Main', 1, 5, 5)",
            [&address],
        )
        .unwrap();
        db.execute(
            "INSERT INTO uptime_checks (address, at, up, ms) VALUES (?1, 5, 1, 12)",
            [&address],
        )
        .unwrap();
        db.execute(
            "INSERT INTO uptime_days (address, day, checks, ups, total_ms) VALUES (?1, 1, 3, 3, 30)",
            [&address],
        )
        .unwrap();
        let history = |db: &rusqlite::Connection| -> i64 {
            ["monitors", "uptime_checks", "uptime_days"]
                .iter()
                .map(|table| {
                    db.query_row(
                        &format!("SELECT count(*) FROM {table} WHERE address = ?1"),
                        [&address],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap()
                })
                .sum()
        };
        assert_eq!(history(&db), 3);
        let kept =
            |db: &rusqlite::Connection| -> Login { list(db).unwrap().remove(0).login.unwrap() };

        // An empty password box keeps the sealed password; the account changes.
        let changed = set_login(&db, &sealer, id, " reader ", Password::Keep)
            .unwrap()
            .unwrap();
        assert_eq!(list(&db).unwrap()[0].id, id);
        assert_eq!(kept(&db).user, "reader");
        assert_eq!(kept(&db).sealed, first.sealed);
        assert_eq!(
            sealer
                .open(&address, kept(&db).sealed.as_deref().unwrap())
                .as_deref(),
            Some("old-secret")
        );
        // The words for the log say what changed, and hold no password.
        assert!(
            changed.before.contains("account watch") && changed.after.contains("account reader")
        );
        assert!(changed.after.contains("the same password"));
        for words in [&changed.before, &changed.after] {
            assert!(!words.contains("old-secret"));
        }

        // A new password is sealed again for the same address.
        let changed = set_login(&db, &sealer, id, "reader", Password::New("n3w secret"))
            .unwrap()
            .unwrap();
        assert!(changed.after.contains("a new password") && !changed.after.contains("n3w"));
        assert_eq!(
            sealer
                .open(&address, kept(&db).sealed.as_deref().unwrap())
                .as_deref(),
            Some("n3w secret")
        );
        assert_ne!(kept(&db).sealed, first.sealed);
        // Removing it leaves none; the address never changed.
        set_login(&db, &sealer, id, "reader", Password::Remove)
            .unwrap()
            .unwrap();
        assert_eq!(kept(&db).sealed, None);
        assert_eq!(list(&db).unwrap()[0].probe.address(), address);

        // Refused: no account (but Redis), a control character, a long or
        // empty new password, a check that is not a database, an unknown id.
        for (user, password) in [
            ("", Password::Keep),
            ("a\nb", Password::Keep),
            ("reader", Password::New("")),
            ("reader", Password::New("a\nb")),
        ] {
            assert_eq!(
                set_login(&db, &sealer, id, user, password).unwrap(),
                Err(Refused::Login)
            );
        }
        let long = "x".repeat(MOST_PASSWORD_BYTES + 1);
        assert_eq!(
            set_login(&db, &sealer, id, "reader", Password::New(&long)).unwrap(),
            Err(Refused::Login)
        );
        assert_eq!(
            set_login(&db, &sealer, id + 99, "reader", Password::Keep).unwrap(),
            Err(Refused::Login)
        );
        let tcp = Probe::Tcp {
            host: "nas.home".into(),
            port: 22,
        };
        save(&db, "Nas", tcp, 1).unwrap().unwrap();
        let nas = list(&db)
            .unwrap()
            .into_iter()
            .find(|c| c.name == "Nas")
            .unwrap()
            .id;
        assert_eq!(
            set_login(&db, &sealer, nas, "reader", Password::Keep).unwrap(),
            Err(Refused::Login)
        );
        // Nothing of that changed the account, and the history never moved.
        assert_eq!(kept(&db).user, "reader");
        assert_eq!(history(&db), 3);

        // Redis may keep only a password.
        let cache = database_from(DbKind::Redis, "cache.example.org", None, "", false).unwrap();
        let login = Login {
            user: "watch".into(),
            sealed: None,
        };
        save_with(&db, "Cache", cache, Some(&login), 1)
            .unwrap()
            .unwrap();
        let cache_id = list(&db)
            .unwrap()
            .into_iter()
            .find(|c| c.name == "Cache")
            .unwrap()
            .id;
        set_login(&db, &sealer, cache_id, "", Password::New("pw"))
            .unwrap()
            .unwrap();
        let cache = list(&db)
            .unwrap()
            .into_iter()
            .find(|c| c.name == "Cache")
            .unwrap();
        assert_eq!(cache.login.as_ref().unwrap().user, "");
    }
}
