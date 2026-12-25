//! Names for the devices a sweep finds (step 52, f150), only with `sweep`
//! allowed and only for addresses in its one private subnet:
//!
//! - **Reverse names (PTR)** from the DNS servers in the machine's own
//!   `/etc/resolv.conf`, if they are on the home network or the machine
//!   itself (a public one is never asked: the question would leave home).
//!   One question at a time, at most [`PTR_PER_SECOND`] a second, each
//!   waiting at most [`WAIT`].
//! - **Multicast DNS:** one packet per sweep, from a random port (never
//!   5353, so it never takes the port from Avahi or the like), to
//!   224.0.0.251:5353, asking each device for its own reverse name. From a
//!   port other than 5353 this is a "legacy" question (RFC 6762, 6.7):
//!   devices answer straight back to that port. Answers are read for
//!   [`MDNS_LISTEN`], and one counts only if it comes from an address that
//!   was asked about and names that same address, so a device can only name
//!   itself.
//!
//! - **What it is (kinds):** one more multicast DNS question per sweep, the
//!   same way, asking which of a fixed list of DNS-SD service types
//!   ([`ghostship_proto::kinds::SERVICE_TYPES`]: printers, Chromecasts,
//!   AirPlay, HomeKit...) are offered, sent again after [`KINDS_REPEAT`] as
//!   devices drop questions. A service counts only for the address the
//!   answer came from, and only as one of the fixed words, so a device can
//!   only describe itself and never with words of its own. (After Scanopy's
//!   DNS-SD browse, which instead trusts the addresses inside answers; see
//!   Source below.)
//!
//! Every answer is an untrusted packet: at most [`MAX_PACKET`] bytes, read by
//! hickory-proto (a mature DNS library: lengths, compression and pointer
//! loops are its job), and every name must pass
//! [`ghostship_proto::device_name`]. The names live only in memory until the
//! next sweep and go to Bottleship with the device list.
//!
//! # Source
//!
//! The multicast DNS question for device kinds, and the list of service types
//! it asks about, follow Scanopy's DNS-SD browse, sent again after half a
//! second as Scanopy found that devices drop questions.
//! Scanopy: <https://github.com/scanopy/scanopy>, 0.20.5, read at commit
//! `0b6e79d`; copyright (C) 2025 mayanayza (as its LICENSE.md names it); GNU
//! Affero General Public License v3, AGPL-3.0-only (its `backend/Cargo.toml`
//! says "AGPL-3.0-only OR LicenseRef-Scanopy-Commercial"; the commercial
//! licence is a separate one we do not use). The licence text is
//! `licenses/AGPL-3.0-scanopy.txt`; the credit is in THIRD-PARTY-NOTICES.md.
//! Changes from Scanopy: a service counts only for the address that answered
//! (Scanopy trusts addresses inside the answer); one service type per question
//! so answers fit 512 bytes; the question is never sent from port 5353; fixed
//! words in place of the device's own text; and it is off unless the machine
//! allows `sweep`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Mutex;
use std::time::Duration;

use ghostship_proto::{MAX_NEIGHBOURS, Neighbour, device_name};
use hickory_proto::op::{Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::{Name, RData, RecordType};

/// The longest DNS answer read (multicast DNS's own limit); bigger ones are
/// dropped whole.
pub const MAX_PACKET: usize = 9000;
/// How long one reverse lookup may take.
pub const WAIT: Duration = Duration::from_secs(1);
/// Reverse lookups a second, at most.
pub const PTR_PER_SECOND: u64 = 10;
/// The most DNS servers asked (as the C library does).
const MAX_RESOLVERS: usize = 3;
/// After this many lookups in a row with no answer at all, the rest of the
/// sweep's reverse lookups are skipped (the server is gone or silent).
const GIVE_UP_AFTER: usize = 8;
/// How long multicast DNS answers are read for.
pub const MDNS_LISTEN: Duration = Duration::from_secs(2);
/// The biggest multicast DNS question sent (fits one Ethernet packet).
pub const MDNS_QUESTION_BYTES: usize = 1400;
/// The most answer packets read in one listen.
const MAX_MDNS_PACKETS: usize = 256;
/// Where multicast DNS questions go.
const MDNS_GROUP: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251)), 5353);
/// When the kinds question goes out a second time.
pub const KINDS_REPEAT: Duration = Duration::from_millis(500);

/// What the last sweep found for one address.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub ptr: Option<String>,
    pub mdns: Option<String>,
    pub kinds: Vec<String>,
}

/// The last sweep's names, replaced by each sweep.
static FOUND: Mutex<Option<HashMap<Ipv4Addr, Found>>> = Mutex::new(None);

fn keep(found: HashMap<Ipv4Addr, Found>) {
    *FOUND
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(found);
}

/// Adds the last sweep's names only when this session's Bottleship asked
/// for them ([`ghostship_proto::ToGhostship::NamesWanted`]): an older one
/// refuses a device list with names and drops the connection.
/// The same for kinds, after [`ghostship_proto::ToGhostship::KindsWanted`].
pub fn attach_if(devices: &mut [Neighbour], names_wanted: bool, kinds_wanted: bool) {
    if names_wanted || kinds_wanted {
        attach_parts(devices, names_wanted, kinds_wanted);
    }
}

/// Adds the last sweep's names and kinds to the device list (tests).
#[cfg(test)]
pub fn attach(devices: &mut [Neighbour]) {
    attach_parts(devices, true, true);
}

fn attach_parts(devices: &mut [Neighbour], names_wanted: bool, kinds_wanted: bool) {
    let found = FOUND
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(found) = found.as_ref() else {
        return;
    };
    for device in devices {
        let Some(names) = device
            .ip
            .parse::<Ipv4Addr>()
            .ok()
            .and_then(|ip| found.get(&ip))
        else {
            continue;
        };
        if names_wanted {
            device.ptr = names.ptr.clone();
            device.mdns = names.mdns.clone();
        }
        if kinds_wanted {
            device.kinds = names.kinds.clone();
        }
    }
}

/// Whether `ip` is in the swept subnet.
pub fn in_subnet(ip: Ipv4Addr, network: Ipv4Addr, prefix: u8) -> bool {
    let mask = u32::MAX << (32 - u32::from(prefix.clamp(1, 32)));
    u32::from(ip) & mask == u32::from(network) & mask
}

/// The DNS servers in `resolv.conf` that may be asked: on the home network
/// (private IPv4 or IPv6 unique-local) or the machine itself, at most
/// [`MAX_RESOLVERS`], in order.
// Its own rules, not `on_internet`: a strict allow-list of home-only addresses.
pub fn resolvers(text: &str) -> Vec<SocketAddr> {
    let mut found: Vec<SocketAddr> = Vec::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() != Some("nameserver") {
            continue;
        }
        // A zone (`fe80::1%eth0`) is never one we take: link-local isn't allowed.
        let Some(Ok(ip)) = words.next().map(str::parse::<IpAddr>) else {
            continue;
        };
        let home = match ip {
            IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
            IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
        };
        let place = SocketAddr::new(ip, 53);
        if home && !found.contains(&place) {
            found.push(place);
        }
        if found.len() >= MAX_RESOLVERS {
            break;
        }
    }
    found
}

/// A reverse lookup for `ip`, recursion wanted, and its id.
pub fn ptr_question(ip: Ipv4Addr) -> Option<(u16, Vec<u8>)> {
    let mut message = Message::query();
    message.metadata.recursion_desired = true;
    message.add_query(Query::query(Name::from(ip), RecordType::PTR));
    Some((message.metadata.id, message.to_vec().ok()?))
}

/// The PTR name in `answer` for `ip`, if `answer` is the reply to the
/// question with `id`: a response, no error, the same one question, and an
/// answer record for that very name.
pub fn ptr_answer(id: u16, ip: Ipv4Addr, answer: &[u8]) -> Option<String> {
    if answer.len() > MAX_PACKET {
        return None;
    }
    let message = Message::from_vec(answer).ok()?;
    let asked = Name::from(ip);
    let ours = message.metadata.id == id
        && message.metadata.message_type == MessageType::Response
        && message.metadata.op_code == OpCode::Query
        && message.metadata.response_code == ResponseCode::NoError
        && message.queries.len() == 1
        && message
            .queries
            .first()
            .is_some_and(|query| query.query_type() == RecordType::PTR && *query.name() == asked);
    if !ours {
        return None;
    }
    name_for(&message, &asked)
}

/// The first good PTR name `message` gives for `asked` (DNS names compare
/// without case).
fn name_for(message: &Message, asked: &Name) -> Option<String> {
    message
        .answers
        .iter()
        .filter(|record| record.name == *asked)
        .find_map(|record| match &record.data {
            RData::PTR(target) => device_name(&target.0.to_ascii()),
            _ => None,
        })
}

/// One multicast DNS question asking each of `addresses` for its own
/// reverse name, as many as fit in [`MDNS_QUESTION_BYTES`]: the packet, its
/// id, and the addresses it asks about.
pub fn mdns_question(addresses: &[Ipv4Addr]) -> Option<(u16, Vec<u8>, Vec<Ipv4Addr>)> {
    let mut message = Message::query();
    let mut asked: Vec<Ipv4Addr> = Vec::new();
    let mut packet: Vec<u8> = Vec::new();
    for ip in addresses {
        message.add_query(Query::query(Name::from(*ip), RecordType::PTR));
        let bigger = message.to_vec().ok()?;
        if bigger.len() > MDNS_QUESTION_BYTES {
            break;
        }
        packet = bigger;
        asked.push(*ip);
    }
    (!asked.is_empty()).then_some((message.metadata.id, packet, asked))
}

/// The name in a multicast DNS answer from `from`, if it answers question
/// `id`, `from` is one of the addresses asked about, and the name is the
/// one `from` gives for its own address.
pub fn mdns_answer(id: u16, asked: &[Ipv4Addr], from: SocketAddr, answer: &[u8]) -> Option<String> {
    let IpAddr::V4(source) = from.ip() else {
        return None;
    };
    // Responders answer a legacy question from their own port, 5353.
    if from.port() != 5353 || !asked.contains(&source) || answer.len() > MAX_PACKET {
        return None;
    }
    let message = Message::from_vec(answer).ok()?;
    let ours = message.metadata.id == id
        && message.metadata.message_type == MessageType::Response
        && message.metadata.op_code == OpCode::Query
        && message.metadata.response_code == ResponseCode::NoError;
    if !ours {
        return None;
    }
    name_for(&message, &Name::from(source))
}

/// The multicast DNS questions asking which of the known service types are
/// offered, one type a packet, all with one id. One packet each because an
/// answer to a question from a port other than 5353 must fit 512 bytes
/// (RFC 6762, 6.7): asked everything at once, a device with several
/// services leaves out the ones that don't fit (Avahi did, in the lab).
pub fn kinds_questions() -> Option<(u16, Vec<Vec<u8>>)> {
    let id = Message::query().metadata.id;
    let mut packets = Vec::new();
    for (service_type, _) in ghostship_proto::kinds::SERVICE_TYPES {
        let name = Name::from_ascii(format!("{service_type}.local.")).ok()?;
        let mut message = Message::query();
        message.metadata.id = id;
        message.add_query(Query::query(name, RecordType::PTR));
        packets.push(message.to_vec().ok()?);
    }
    Some((id, packets))
}

/// The kinds a multicast DNS answer from `from` gives for `from` itself, if
/// it answers question `id` and `from` is one of `asked`. Every record
/// counts (answers and the extra ones), but only by its owner's service
/// type: `_ipp._tcp.local` (a PTR) or `Office._ipp._tcp.local` (its SRV and
/// TXT). Instance names and TXT text are never kept.
pub fn kinds_answer(
    id: u16,
    asked: &[Ipv4Addr],
    from: SocketAddr,
    answer: &[u8],
) -> Vec<&'static str> {
    let IpAddr::V4(source) = from.ip() else {
        return Vec::new();
    };
    if from.port() != 5353 || !asked.contains(&source) || answer.len() > MAX_PACKET {
        return Vec::new();
    }
    let Ok(message) = Message::from_vec(answer) else {
        return Vec::new();
    };
    let ours = message.metadata.id == id
        && message.metadata.message_type == MessageType::Response
        && message.metadata.op_code == OpCode::Query
        && message.metadata.response_code == ResponseCode::NoError;
    if !ours {
        return Vec::new();
    }
    let mut kinds: Vec<&'static str> = Vec::new();
    for record in message.answers.iter().chain(message.additionals.iter()) {
        let owner = record.name.to_ascii().to_ascii_lowercase();
        let labels: Vec<&str> = owner.trim_end_matches('.').split('.').collect();
        // The service type is the last three labels: _ipp, _tcp, local.
        let Some(start) = labels.len().checked_sub(3) else {
            continue;
        };
        let service_type = labels.get(start..).map(|tail| tail.join("."));
        if let Some(kind) = service_type
            .as_deref()
            .and_then(ghostship_proto::kinds::kind_for_service)
            && !kinds.contains(&kind)
        {
            kinds.push(kind);
        }
    }
    kinds
}

/// The kinds question (sent twice), and what came back in time.
async fn multicast_kinds(addresses: &[Ipv4Addr]) -> HashMap<Ipv4Addr, Vec<String>> {
    let mut kinds: HashMap<Ipv4Addr, Vec<&'static str>> = HashMap::new();
    let Some((id, questions)) = kinds_questions() else {
        return HashMap::new();
    };
    if addresses.is_empty() {
        return HashMap::new();
    }
    // Port 0: the system picks a free one, never 5353's owner's.
    let Ok(socket) = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return HashMap::new();
    };
    for question in &questions {
        if socket.send_to(question, MDNS_GROUP).await.is_err() {
            return HashMap::new();
        }
    }
    let started = tokio::time::Instant::now();
    let mut repeated = false;
    let mut buffer = vec![0u8; MAX_PACKET + 1];
    for _ in 0..MAX_MDNS_PACKETS {
        let elapsed = started.elapsed();
        if elapsed >= MDNS_LISTEN {
            break;
        }
        let until = if repeated {
            MDNS_LISTEN - elapsed
        } else {
            KINDS_REPEAT.saturating_sub(elapsed)
        };
        match tokio::time::timeout(until, socket.recv_from(&mut buffer)).await {
            Ok(Ok((got, from))) => {
                let (Some(packet), IpAddr::V4(source)) = (buffer.get(..got), from.ip()) else {
                    continue;
                };
                for kind in kinds_answer(id, addresses, from, packet) {
                    let found = kinds.entry(source).or_default();
                    if !found.contains(&kind) {
                        found.push(kind);
                    }
                }
            }
            Ok(Err(_)) => break,
            Err(_) if !repeated => {
                repeated = true;
                for question in &questions {
                    let _ = socket.send_to(question, MDNS_GROUP).await;
                }
            }
            Err(_) => break,
        }
    }
    kinds
        .into_iter()
        .map(|(ip, words)| (ip, ghostship_proto::kinds::clean_kinds(&words)))
        .collect()
}

/// The reverse names for `addresses`, one lookup at a time.
async fn reverse_names(
    servers: &[SocketAddr],
    addresses: &[Ipv4Addr],
) -> HashMap<Ipv4Addr, String> {
    let mut named = HashMap::new();
    if servers.is_empty() {
        return named;
    }
    let pause = Duration::from_millis(1000 / PTR_PER_SECOND);
    let mut silent = 0usize;
    for ip in addresses.iter().take(MAX_NEIGHBOURS) {
        let mut answered = false;
        for server in servers {
            match ask(*server, *ip).await {
                Some(name) => {
                    answered = true;
                    if let Some(name) = name {
                        named.insert(*ip, name);
                    }
                    break;
                }
                None => continue,
            }
        }
        silent = if answered { 0 } else { silent + 1 };
        if silent >= GIVE_UP_AFTER {
            break;
        }
        tokio::time::sleep(pause).await;
    }
    named
}

/// One reverse lookup. `None`: no reply; `Some(None)`: a reply without a
/// good name. A connected socket only hears from `server`.
async fn ask(server: SocketAddr, ip: Ipv4Addr) -> Option<Option<String>> {
    let (id, question) = ptr_question(ip)?;
    let local: SocketAddr = if server.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = tokio::net::UdpSocket::bind(local).await.ok()?;
    socket.connect(server).await.ok()?;
    socket.send(&question).await.ok()?;
    let mut buffer = vec![0u8; MAX_PACKET + 1];
    let read = tokio::time::timeout(WAIT, async {
        // Replies to other questions (or junk) are skipped until the wait ends.
        loop {
            let got = socket.recv(&mut buffer).await.ok()?;
            let packet = buffer.get(..got)?;
            if got <= MAX_PACKET
                && let Ok(message) = Message::from_vec(packet)
                && message.metadata.id == id
            {
                return Some(ptr_answer(id, ip, packet));
            }
        }
    });
    read.await.ok().flatten()
}

/// The one multicast DNS question, and what came back in time.
async fn multicast_names(addresses: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    let mut named = HashMap::new();
    let Some((id, question, asked)) = mdns_question(addresses) else {
        return named;
    };
    // Port 0: the system picks a free one, never 5353's owner's.
    let Ok(socket) = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return named;
    };
    if socket.send_to(&question, MDNS_GROUP).await.is_err() {
        return named;
    }
    let mut buffer = vec![0u8; MAX_PACKET + 1];
    let _ = tokio::time::timeout(MDNS_LISTEN, async {
        for _ in 0..MAX_MDNS_PACKETS {
            let Ok((got, from)) = socket.recv_from(&mut buffer).await else {
                return;
            };
            let Some(packet) = buffer.get(..got) else {
                continue;
            };
            if let Some(name) = mdns_answer(id, &asked, from, packet)
                && let IpAddr::V4(source) = from.ip()
            {
                named.entry(source).or_insert(name);
            }
        }
    })
    .await;
    named
}

/// After a sweep: names for the devices in `devices` that are in the swept
/// subnet, kept for [`attach`].
pub async fn find(devices: &[Neighbour], subnets: &[(Ipv4Addr, u8)], resolv_conf: &str) {
    let mut addresses: Vec<Ipv4Addr> = devices
        .iter()
        .filter_map(|device| device.ip.parse::<Ipv4Addr>().ok())
        .filter(|ip| {
            ip.is_private()
                && subnets
                    .iter()
                    .any(|(network, prefix)| in_subnet(*ip, *network, *prefix))
        })
        .collect();
    addresses.sort_unstable();
    addresses.dedup();
    addresses.truncate(MAX_NEIGHBOURS);
    let servers = resolvers(resolv_conf);
    let reverse = reverse_names(&servers, &addresses).await;
    // Those without a reverse name are asked first, in case not all fit.
    let mut by_need = addresses.clone();
    by_need.sort_by_key(|ip| reverse.contains_key(ip));
    let multicast = multicast_names(&by_need).await;
    let kinds = multicast_kinds(&addresses).await;
    let mut found: HashMap<Ipv4Addr, Found> = HashMap::new();
    for ip in addresses {
        let names = Found {
            ptr: reverse.get(&ip).cloned(),
            mdns: multicast.get(&ip).cloned(),
            kinds: kinds.get(&ip).cloned().unwrap_or_default(),
        };
        if names != Found::default() {
            found.insert(ip, names);
        }
    }
    keep(found);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use hickory_proto::rr::rdata::PTR;
    use hickory_proto::rr::{DNSClass, Record};

    const NAS: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);

    fn reply(id: u16, about: Ipv4Addr, question: Option<Ipv4Addr>, target: &str) -> Vec<u8> {
        let mut message = Message::response(id, OpCode::Query);
        if let Some(question) = question {
            message.add_query(Query::query(Name::from(question), RecordType::PTR));
        }
        let target = Name::from_ascii(target).unwrap();
        message.answers.push(Record::from_rdata(
            Name::from(about),
            120,
            RData::PTR(PTR(target)),
        ));
        message.to_vec().unwrap()
    }

    #[test]
    fn only_home_dns_servers_are_asked() {
        let text = "# from DHCP
search home
nameserver 192.168.1.1
nameserver 8.8.8.8
nameserver 192.168.1.1
nameserver fe80::1%eth0
nameserver fd00::53
nameserver 127.0.0.53
nameserver 192.168.104.2
nameserver nonsense
";
        assert_eq!(
            resolvers(text),
            vec![
                "192.168.1.1:53".parse::<SocketAddr>().unwrap(),
                "[fd00::53]:53".parse().unwrap(),
                "127.0.0.53:53".parse().unwrap(),
            ]
        );
        assert!(resolvers("nameserver 1.1.1.1\nnameserver 2606:4700::1111\n").is_empty());
    }

    #[test]
    fn a_reverse_answer_must_match_its_question() {
        let (id, question) = ptr_question(NAS).unwrap();
        let parsed = Message::from_vec(&question).unwrap();
        assert!(parsed.metadata.recursion_desired);
        assert_eq!(
            parsed.queries[0].name().to_ascii(),
            "20.1.168.192.in-addr.arpa."
        );
        assert_eq!(
            ptr_answer(id, NAS, &reply(id, NAS, Some(NAS), "NAS.home.")).as_deref(),
            Some("nas.home")
        );
        // Another id, another question, or an answer about someone else.
        assert_eq!(
            ptr_answer(id ^ 1, NAS, &reply(id, NAS, Some(NAS), "nas.home.")),
            None
        );
        let other = Ipv4Addr::new(192, 168, 1, 21);
        assert_eq!(
            ptr_answer(id, NAS, &reply(id, NAS, Some(other), "nas.home.")),
            None
        );
        assert_eq!(
            ptr_answer(id, NAS, &reply(id, other, Some(NAS), "nas.home.")),
            None
        );
        assert_eq!(
            ptr_answer(id, NAS, &reply(id, NAS, None, "nas.home.")),
            None
        );
        // A name that isn't a plain host name.
        assert_eq!(
            ptr_answer(id, NAS, &reply(id, NAS, Some(NAS), "1.2.3.4.")),
            None
        );
        assert_eq!(
            ptr_answer(id, NAS, &reply(id, NAS, Some(NAS), "nas_box.home.")),
            None
        );
        // An error answer.
        let mut message = Message::from_vec(&reply(id, NAS, Some(NAS), "nas.home.")).unwrap();
        message.metadata.response_code = ResponseCode::NXDomain;
        assert_eq!(ptr_answer(id, NAS, &message.to_vec().unwrap()), None);
        // A question isn't an answer.
        assert_eq!(ptr_answer(id, NAS, &question), None);
    }

    #[test]
    fn hostile_packets_are_dropped() {
        let (id, _) = ptr_question(NAS).unwrap();
        let good = reply(id, NAS, Some(NAS), "nas.home.");
        // Too big.
        let mut huge = good.clone();
        huge.resize(MAX_PACKET + 1, 0);
        assert_eq!(ptr_answer(id, NAS, &huge), None);
        // Cut short anywhere.
        for len in 0..good.len() {
            assert_eq!(ptr_answer(id, NAS, &good[..len]), None, "{len}");
        }
        // A compression pointer to itself, and two pointing at each other.
        let mut looped = id.to_be_bytes().to_vec();
        looped.extend_from_slice(&[0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0]);
        looped.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1]);
        assert_eq!(ptr_answer(id, NAS, &looped), None);
        let mut pair = id.to_be_bytes().to_vec();
        pair.extend_from_slice(&[0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0]);
        pair.extend_from_slice(&[0xc0, 14, 0xc0, 12, 0, 12, 0, 1]);
        assert_eq!(ptr_answer(id, NAS, &pair), None);
        // Counts claiming far more records than are there.
        let mut lying = good.clone();
        lying[6] = 0xff;
        lying[7] = 0xff;
        assert_eq!(ptr_answer(id, NAS, &lying), None);
        // Random bytes never panic.
        let mut state = 0x1234_5678u32;
        for _ in 0..2000 {
            let len = (state % 600) as usize;
            let junk: Vec<u8> = (0..len)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state as u8
                })
                .collect();
            let _ = ptr_answer(id, NAS, &junk);
            let _ = mdns_answer(id, &[NAS], SocketAddr::new(NAS.into(), 5353), &junk);
        }
    }

    #[test]
    fn one_multicast_question_fits_one_packet() {
        let many: Vec<Ipv4Addr> = (1..=254).map(|n| Ipv4Addr::new(192, 168, 1, n)).collect();
        let (id, packet, asked) = mdns_question(&many).unwrap();
        assert!(packet.len() <= MDNS_QUESTION_BYTES);
        assert!(asked.len() > 20, "{}", asked.len());
        assert!(asked.len() < many.len());
        let parsed = Message::from_vec(&packet).unwrap();
        assert_eq!(parsed.metadata.id, id);
        assert_eq!(parsed.queries.len(), asked.len());
        assert!(
            parsed
                .queries
                .iter()
                .all(|q| q.query_type() == RecordType::PTR
                    && q.query_class() == DNSClass::IN
                    && !q.mdns_unicast_response)
        );
        assert_eq!(mdns_question(&[]), None);
    }

    #[test]
    fn a_device_can_only_name_itself() {
        let other = Ipv4Addr::new(192, 168, 1, 21);
        let asked = [NAS, other];
        let from = SocketAddr::new(NAS.into(), 5353);
        let id = 0x4242;
        let named = reply(id, NAS, Some(NAS), "nas.local.");
        assert_eq!(
            mdns_answer(id, &asked, from, &named).as_deref(),
            Some("nas.local")
        );
        // About another device, even one that was asked about.
        let about_other = reply(id, other, Some(other), "evil.local.");
        assert_eq!(mdns_answer(id, &asked, from, &about_other), None);
        // From an address not asked about (outside the subnet, or public).
        for stranger in ["192.168.1.99:5353", "8.8.8.8:5353", "[fd00::1]:5353"] {
            let stranger: SocketAddr = stranger.parse().unwrap();
            assert_eq!(
                mdns_answer(id, &asked, stranger, &named),
                None,
                "{stranger}"
            );
        }
        // Not from a responder's port, or for another question.
        assert_eq!(
            mdns_answer(id, &asked, SocketAddr::new(NAS.into(), 40000), &named),
            None
        );
        assert_eq!(mdns_answer(id + 1, &asked, from, &named), None);
        // Too big.
        let mut huge = named.clone();
        huge.resize(MAX_PACKET + 1, 0);
        assert_eq!(mdns_answer(id, &asked, from, &huge), None);
    }

    fn service_reply(id: u16, owner: &str, ptr_to: &str) -> Vec<u8> {
        let mut message = Message::response(id, OpCode::Query);
        message.answers.push(Record::from_rdata(
            Name::from_ascii(owner).unwrap(),
            120,
            RData::PTR(PTR(Name::from_ascii(ptr_to).unwrap())),
        ));
        message.to_vec().unwrap()
    }

    #[test]
    fn one_kinds_question_per_type_with_one_id() {
        let (id, packets) = kinds_questions().unwrap();
        assert_eq!(packets.len(), ghostship_proto::kinds::SERVICE_TYPES.len());
        for packet in packets {
            assert!(packet.len() <= MDNS_QUESTION_BYTES);
            let message = Message::from_vec(&packet).unwrap();
            assert_eq!(message.metadata.id, id);
            assert_eq!(message.queries.len(), 1);
        }
    }

    #[test]
    fn a_device_can_only_say_what_it_is_itself() {
        let other = Ipv4Addr::new(192, 168, 1, 21);
        let asked = [NAS, other];
        let from = SocketAddr::new(NAS.into(), 5353);
        let id = 0x5151;
        let printer = service_reply(id, "_ipp._tcp.local.", "Office._ipp._tcp.local.");
        assert_eq!(kinds_answer(id, &asked, from, &printer), vec!["printer"]);
        // An instance record (SRV/TXT owner) counts by its service type.
        let cast = service_reply(id, "LivingRoom._googlecast._tcp.local.", "x.local.");
        assert_eq!(kinds_answer(id, &asked, from, &cast), vec!["cast"]);
        // A service type nobody asked about says nothing.
        let other_type = service_reply(id, "_weird._tcp.local.", "a._weird._tcp.local.");
        assert!(kinds_answer(id, &asked, from, &other_type).is_empty());
        // From a stranger, from the wrong port, for another question, too big.
        let stranger: SocketAddr = "192.168.1.99:5353".parse().unwrap();
        assert!(kinds_answer(id, &asked, stranger, &printer).is_empty());
        let wrong_port = SocketAddr::new(NAS.into(), 40000);
        assert!(kinds_answer(id, &asked, wrong_port, &printer).is_empty());
        assert!(kinds_answer(id + 1, &asked, from, &printer).is_empty());
        let mut huge = printer.clone();
        huge.resize(MAX_PACKET + 1, 0);
        assert!(kinds_answer(id, &asked, from, &huge).is_empty());
        assert!(kinds_answer(id, &asked, from, b"junk").is_empty());
    }

    /// Kinds on a real network: `GHOSTSHIP_LIVE_TARGETS=10.89.77.16,10.89.77.10
    /// cargo test -p ghostship live_kinds -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_kinds() {
        let targets: Vec<Ipv4Addr> = std::env::var("GHOSTSHIP_LIVE_TARGETS")
            .unwrap()
            .split(',')
            .map(|ip| ip.trim().parse().unwrap())
            .collect();
        let kinds = multicast_kinds(&targets).await;
        for ip in &targets {
            println!("{ip} kinds={:?}", kinds.get(ip));
        }
    }

    /// On a real network: `GHOSTSHIP_LIVE_SUBNET=192.168.104.0/24 cargo test -p
    /// ghostship live_names -- --ignored --nocapture`. Uses this machine's
    /// neighbour table and resolv.conf.
    #[tokio::test]
    #[ignore]
    async fn live_names() {
        let subnet = std::env::var("GHOSTSHIP_LIVE_SUBNET").unwrap();
        let (network, prefix) = crate::neighbours::subnet(&subnet).unwrap();
        let devices = crate::neighbours::read(std::path::Path::new("/proc"));
        let resolv = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
        println!(
            "{} devices, resolvers {:?}",
            devices.len(),
            resolvers(&resolv)
        );
        find(&devices, &[(network, prefix)], &resolv).await;
        let mut named = devices.clone();
        attach(&mut named);
        for device in named {
            println!(
                "{} {} ptr={:?} mdns={:?} kinds={:?}",
                device.ip, device.mac, device.ptr, device.mdns, device.kinds
            );
        }
    }

    #[test]
    fn names_join_the_device_list() {
        let mut found = HashMap::new();
        found.insert(
            NAS,
            Found {
                ptr: Some("nas.home".into()),
                mdns: Some("nas.local".into()),
                kinds: vec!["files".into()],
            },
        );
        keep(found);
        let mut devices = vec![
            Neighbour {
                mac: "aa:bb:cc:00:11:22".into(),
                ip: "192.168.1.20".into(),
                ..Neighbour::default()
            },
            Neighbour {
                mac: "aa:bb:cc:00:11:23".into(),
                ip: "192.168.1.30".into(),
                ..Neighbour::default()
            },
        ];
        // A Bottleship that never sent NamesWanted (an older one) gets the
        // list exactly as before: no names, nothing it would refuse.
        let mut plain = devices.clone();
        attach_if(&mut plain, false, false);
        assert!(plain.iter().all(|device| device.ptr.is_none()
            && device.mdns.is_none()
            && device.kinds.is_empty()));
        assert_eq!(
            serde_json::to_string(&plain[0]).unwrap(),
            r#"{"mac":"aa:bb:cc:00:11:22","ip":"192.168.1.20"}"#
        );
        // Kinds only after KindsWanted, names only after NamesWanted.
        let mut only_kinds = devices.clone();
        attach_if(&mut only_kinds, false, true);
        assert_eq!(only_kinds[0].kinds, vec!["files".to_string()]);
        assert_eq!(only_kinds[0].ptr, None);
        // After NamesWanted, they travel.
        attach_if(&mut devices, true, false);
        assert!(devices[0].kinds.is_empty());
        assert_eq!(devices[0].ptr.as_deref(), Some("nas.home"));
        assert_eq!(devices[0].mdns.as_deref(), Some("nas.local"));
        assert_eq!(devices[1].ptr, None);
        assert!(in_subnet(NAS, Ipv4Addr::new(192, 168, 1, 0), 24));
        assert!(!in_subnet(NAS, Ipv4Addr::new(192, 168, 2, 0), 24));
        assert!(in_subnet(
            Ipv4Addr::new(192, 168, 123, 9),
            Ipv4Addr::new(192, 168, 120, 0),
            22
        ));
    }
}
