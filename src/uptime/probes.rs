//! TCP, DNS and ping checks (step 49e, `f138`; ping X 2026-12-06): what an
//! admin adds to uptime by hand, for things with no web page to ask.
//!
//! A TCP check is up when the port accepts a connection (SSH, MQTT, a
//! database); nothing is sent and the connection is closed at once. A DNS
//! check asks a resolver (Pi-hole, AdGuard Home, a router) for a name's IPv4
//! address over UDP, and is up when it answers with at least one. A ping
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
//! (`tcp://nas:22`, `dns://192.168.104.2:53/nas.home`, `ping://nas`), so the two-misses rule,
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
    Ping {
        host: String,
    },
}

/// The kinds, as the add form and the table name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tcp,
    Dns,
    Ping,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Dns => "dns",
            Self::Ping => "ping",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Tcp, Self::Dns, Self::Ping]
            .into_iter()
            .find(|kind| kind.key() == key)
    }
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
    /// The monitor's address: `tcp://host:port`, `dns://host:port/name` or
    /// `ping://host`.
    pub fn address(&self) -> String {
        match self {
            Self::Tcp { host, port } => format!("tcp://{}:{port}", bracketed(host)),
            Self::Dns { host, port, name } => format!("dns://{}:{port}/{name}", bracketed(host)),
            Self::Ping { host } => format!("ping://{}", bracketed(host)),
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Self::Tcp { .. } => Kind::Tcp,
            Self::Dns { .. } => Kind::Dns,
            Self::Ping { .. } => Kind::Ping,
        }
    }

    /// The machine it contacts.
    pub fn host(&self) -> &str {
        match self {
            Self::Tcp { host, .. } | Self::Dns { host, .. } | Self::Ping { host } => host,
        }
    }

    /// The port it contacts; none for a ping.
    pub fn port(&self) -> Option<u16> {
        match self {
            Self::Tcp { port, .. } | Self::Dns { port, .. } => Some(*port),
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

/// The check an add form describes: a TCP check needs a port, a DNS check a
/// name to look up (port 53 unless given), and a ping only the machine (a
/// port or name given with it is ignored).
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
        Kind::Dns => Probe::Dns {
            host,
            port: Some(port.unwrap_or(DNS_PORT))
                .filter(|port| *port > 0)
                .ok_or(Refused::Port)?,
            name: lookup.and_then(name_ok).ok_or(Refused::Lookup)?,
        },
        Kind::Ping => Probe::Ping { host },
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
    let lookup = match &probe {
        Probe::Dns { name, .. } => Some(name.as_str()),
        Probe::Tcp { .. } | Probe::Ping { .. } => None,
    };
    db.execute(
        "INSERT INTO port_checks (name, kind, host, port, lookup, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (
            name,
            probe.kind().key(),
            probe.host(),
            probe.port(),
            lookup,
            now,
        ),
    )?;
    Ok(Ok(probe))
}

/// A `port_checks` row: id, name, kind, host, port, lookup.
type Row = (i64, String, String, String, Option<u16>, Option<String>);

/// Every check, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<PortCheck>> {
    let rows: Vec<Row> = db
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
    // The table's checks keep each kind's columns as it needs them.
    Ok(rows
        .into_iter()
        .filter_map(|(id, name, kind, host, port, lookup)| {
            let probe = match (kind.as_str(), port, lookup) {
                ("ping", _, _) => Probe::Ping { host },
                ("dns", Some(port), Some(lookup)) => Probe::Dns {
                    host,
                    port,
                    name: lookup,
                },
                (_, Some(port), _) => Probe::Tcp { host, port },
                _ => return None,
            };
            Some(PortCheck { id, name, probe })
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
        Probe::Ping { host } => ping_answers(host, wait).await,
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
    let Ok(mut places) = fetch::vet(host, 0).await else {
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
}
