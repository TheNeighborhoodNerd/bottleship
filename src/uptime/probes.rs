//! TCP and DNS checks (step 49e, `f138`): what an admin adds to uptime by
//! hand, for things with no web page to ask.
//!
//! A TCP check is up when the port accepts a connection (SSH, MQTT, a
//! database); nothing is sent and the connection is closed at once. A DNS
//! check asks a resolver (Pi-hole, AdGuard Home, a router) for a name's IPv4
//! address over UDP, and is up when it answers with at least one. Both go
//! through the same address rules as widgets ([`fetch::vet`]): never a
//! link-local address, never Bottleship's own or Caddy's admin port.
//!
//! Each check is a monitor like any other, keyed by its address
//! (`tcp://nas:22`, `dns://192.168.104.2:53/nas.home`), so the two-misses rule,
//! history, the status page and the `app_down` / `app_up` alerts are the
//! uptime ones.

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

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
    },
}

/// One check as the Uptime page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortCheck {
    pub id: i64,
    pub name: String,
    pub probe: Probe,
}

/// Why a check couldn't be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Name,
    Host,
    Port,
    Lookup,
    NameTaken,
    Duplicate,
    TooMany,
}

fn bracketed(host: &str) -> String {
    if host.contains(':') {
        ["[", host, "]"].concat()
    } else {
        host.to_string()
    }
}

impl Probe {
    /// The monitor's address: `tcp://host:port` or `dns://host:port/name`.
    pub fn address(&self) -> String {
        match self {
            Self::Tcp { host, port } => format!("tcp://{}:{port}", bracketed(host)),
            Self::Dns { host, port, name } => format!("dns://{}:{port}/{name}", bracketed(host)),
        }
    }

    /// Reads an address [`Probe::address`] wrote; `None` for anything else
    /// (an `http` or `https` monitor).
    pub fn parse(address: &str) -> Option<Self> {
        let (kind, rest) = address.split_once("://")?;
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
            Some(name) => Self::Dns {
                host,
                port,
                name: name_ok(name)?,
            },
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

/// Adds a check. `lookup` is the name a DNS check asks for (`None` for TCP).
pub fn add(
    db: &Connection,
    name: &str,
    probe_host: &str,
    port: Option<u16>,
    lookup: Option<&str>,
    now: i64,
) -> rusqlite::Result<Result<Probe, Refused>> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MOST_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Ok(Err(Refused::Name));
    }
    let Some(host) = host_ok(probe_host) else {
        return Ok(Err(Refused::Host));
    };
    let probe = match lookup {
        None => {
            let Some(port) = port.filter(|port| *port > 0) else {
                return Ok(Err(Refused::Port));
            };
            Probe::Tcp { host, port }
        }
        Some(lookup) => {
            let Some(lookup) = name_ok(lookup) else {
                return Ok(Err(Refused::Lookup));
            };
            let port = port.unwrap_or(DNS_PORT);
            if port == 0 {
                return Ok(Err(Refused::Port));
            }
            Probe::Dns {
                host,
                port,
                name: lookup,
            }
        }
    };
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
    let (kind, host, port, lookup) = match &probe {
        Probe::Tcp { host, port } => ("tcp", host, *port, None),
        Probe::Dns { host, port, name } => ("dns", host, *port, Some(name)),
    };
    db.execute(
        "INSERT INTO port_checks (name, kind, host, port, lookup, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (name, kind, host, port, lookup, now),
    )?;
    Ok(Ok(probe))
}

/// Every check, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<PortCheck>> {
    let rows: Vec<(i64, String, String, String, u16, Option<String>)> = db
        .prepare(
            "SELECT id, name, kind, host, port, lookup FROM port_checks
             ORDER BY name COLLATE NOCASE",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, name, kind, host, port, lookup)| PortCheck {
            id,
            name,
            probe: match (kind.as_str(), lookup) {
                ("dns", Some(lookup)) => Probe::Dns {
                    host,
                    port,
                    name: lookup,
                },
                _ => Probe::Tcp { host, port },
            },
        })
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

/// One check: up or not, and how long it took.
pub async fn check(probe: &Probe) -> (bool, Option<i64>) {
    check_within(probe, WAIT).await
}

/// [`check`] waiting at most `wait` (a monitor's own timeout; U2).
pub async fn check_within(probe: &Probe, wait: Duration) -> (bool, Option<i64>) {
    let started = Instant::now();
    let up = match probe {
        Probe::Tcp { host, port } => tcp_answers(host, *port, wait).await,
        Probe::Dns { host, port, name } => dns_answers(host, *port, name, wait).await,
    };
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    (up, up.then_some(ms))
}

async fn tcp_answers(host: &str, port: u16, wait: Duration) -> bool {
    let Ok(places) = fetch::vet(host, port).await else {
        return false;
    };
    matches!(
        tokio::time::timeout(wait, tokio::net::TcpStream::connect(&places[..])).await,
        Ok(Ok(_))
    )
}

async fn dns_answers(host: &str, port: u16, name: &str, wait: Duration) -> bool {
    let Ok(places) = fetch::vet(host, port).await else {
        return false;
    };
    let Some(place) = places.first().copied() else {
        return false;
    };
    let Ok(id) = crate::auth::random_bytes::<2>().map(u16::from_be_bytes) else {
        return false;
    };
    let Some(query) = dns_query(id, name) else {
        return false;
    };
    tokio::time::timeout(wait, ask(place, &query))
        .await
        .ok()
        .flatten()
        .is_some_and(|answer| dns_answered(&query, &answer))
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

/// A query for `name`'s IPv4 address (type A), recursion wanted.
pub fn dns_query(id: u16, name: &str) -> Option<Vec<u8>> {
    let name = name_ok(name)?;
    let mut query = Vec::with_capacity(18 + name.len());
    query.extend_from_slice(&id.to_be_bytes());
    // Flags: a standard query, recursion desired; one question.
    query.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        query.push(u8::try_from(label.len()).ok()?);
        query.extend_from_slice(label.as_bytes());
    }
    // The root, then type A and class IN.
    query.extend_from_slice(&[0, 0, 1, 0, 1]);
    Some(query)
}

/// Whether `answer` is the reply to `query`: its id, the same question
/// (name, type A, class IN) echoed back, no error and at least one record.
/// A truncated reply counts: the resolver answered (review, 2026-11-20:
/// the question is checked too, not only the 16-bit id).
pub fn dns_answered(query: &[u8], answer: &[u8]) -> bool {
    let [a, b, flags_high, flags_low, _, _, count_high, count_low, ..] = *answer else {
        return false;
    };
    let Some(question) = query.get(12..) else {
        return false;
    };
    let is_reply = flags_high & 0x80 != 0;
    let truncated = flags_high & 0x02 != 0;
    let no_error = flags_low & 0x0f == 0;
    let records = u16::from_be_bytes([count_high, count_low]);
    query.get(..2) == Some(&[a, b][..])
        && answer.get(12..12 + question.len()) == Some(question)
        && is_reply
        && no_error
        && (records > 0 || truncated)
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
            },
        ] {
            assert_eq!(Probe::parse(&probe.address()), Some(probe.clone()));
        }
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

    #[test]
    fn a_dns_query_is_well_formed_and_only_its_reply_counts() {
        let query = dns_query(0xbeef, "nas.home").unwrap();
        assert_eq!(
            query,
            [
                0xbe, 0xef, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 3, b'n', b'a', b's', 4, b'h', b'o', b'm',
                b'e', 0, 0, 1, 0, 1
            ]
        );
        let reply = |id: u16, flags: [u8; 2], answers: u16| {
            let mut bytes = id.to_be_bytes().to_vec();
            bytes.extend_from_slice(&flags);
            bytes.extend_from_slice(&[0, 1]);
            bytes.extend_from_slice(&answers.to_be_bytes());
            bytes.extend_from_slice(&[0, 0, 0, 0]);
            bytes.extend_from_slice(&query[12..]);
            bytes
        };
        assert!(dns_answered(&query, &reply(0xbeef, [0x81, 0x80], 1)));
        assert!(
            dns_answered(&query, &reply(0xbeef, [0x83, 0x80], 0)),
            "truncated"
        );
        assert!(
            !dns_answered(&query, &reply(0xbeee, [0x81, 0x80], 1)),
            "other id"
        );
        assert!(
            !dns_answered(&query, &reply(0xbeef, [0x01, 0x80], 1)),
            "a query"
        );
        assert!(
            !dns_answered(&query, &reply(0xbeef, [0x81, 0x83], 0)),
            "NXDOMAIN"
        );
        assert!(
            !dns_answered(&query, &reply(0xbeef, [0x81, 0x82], 1)),
            "SERVFAIL"
        );
        assert!(
            !dns_answered(&query, &reply(0xbeef, [0x81, 0x80], 0)),
            "no address"
        );
        assert!(!dns_answered(&query, &[0xbe, 0xef, 0x81]), "too short");
        let other = dns_query(0xbeef, "other.home").unwrap();
        let mut wrong = reply(0xbeef, [0x81, 0x80], 1);
        wrong.truncate(12);
        wrong.extend_from_slice(&other[12..]);
        assert!(!dns_answered(&query, &wrong), "another question");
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
            for answers in [1u8, 0] {
                let (got, from) = resolver.recv_from(&mut buffer).await.unwrap();
                let mut reply = buffer[..got].to_vec();
                // A reply, no error, `answers` records (the record itself
                // isn't read).
                reply[2] = 0x81;
                reply[3] = 0x80;
                reply[7] = answers;
                resolver.send_to(&reply, from).await.unwrap();
            }
        });
        let probe = Probe::Dns {
            host: "127.0.0.1".into(),
            port,
            name: "nas.home".into(),
        };
        assert!(check(&probe).await.0);
        assert!(!check(&probe).await.0);
    }
}
