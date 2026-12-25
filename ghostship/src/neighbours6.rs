//! IPv6 neighbours (step 52, f151): the IPv6 addresses of devices the IPv4
//! table already holds, read from the kernel over netlink (there is no
//! `/proc` file for them). Only added to devices already found, so IPv6
//! never brings in a device of its own, and at most
//! [`MAX_PER_DEVICE`] each (phones make new private addresses every day).
//! Link-local addresses (`fe80::`) are left out: every device has one and
//! it says nothing new.

use std::net::Ipv6Addr;

use ghostship_proto::Neighbour;

/// The most IPv6 addresses kept for one device.
pub const MAX_PER_DEVICE: usize = 3;

const NLMSG_HEADER: usize = 16;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const RTM_NEWNEIGH: u16 = 28;
const RTM_GETNEIGH: u16 = 30;
const NLM_F_REQUEST: u16 = 0x1;
const NLM_F_DUMP: u16 = 0x300;
const AF_INET6: u8 = 10;
const NDMSG: usize = 12;
const NDA_DST: u16 = 1;
const NDA_LLADDR: u16 = 2;
/// Reachable, stale, delay or probe: a device that answered lately.
const NUD_LIVE: u16 = 0x02 | 0x04 | 0x08 | 0x10;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The request for the kernel's IPv6 neighbour table.
pub fn request() -> Vec<u8> {
    let length = u32::try_from(NLMSG_HEADER + NDMSG).unwrap_or(0);
    let mut out = Vec::with_capacity(NLMSG_HEADER + NDMSG);
    out.extend_from_slice(&length.to_ne_bytes());
    out.extend_from_slice(&RTM_GETNEIGH.to_ne_bytes());
    out.extend_from_slice(&(NLM_F_REQUEST | NLM_F_DUMP).to_ne_bytes());
    out.extend_from_slice(&1u32.to_ne_bytes()); // sequence
    out.extend_from_slice(&0u32.to_ne_bytes()); // port: the kernel's
    out.push(AF_INET6);
    out.extend_from_slice(&[0; NDMSG - 1]);
    out
}

/// One reply's live IPv6 neighbours as (hardware address, address), and
/// whether the dump is finished (or failed). Anything malformed is skipped.
pub fn parse(reply: &[u8]) -> (Vec<(String, Ipv6Addr)>, bool) {
    let mut found = Vec::new();
    let mut at = 0;
    while let (Some(length), Some(kind)) = (u32_at(reply, at), u16_at(reply, at + 4)) {
        let length = usize::try_from(length).unwrap_or(0);
        if length < NLMSG_HEADER || at + length > reply.len() {
            return (found, true);
        }
        if kind == NLMSG_DONE || kind == NLMSG_ERROR {
            return (found, true);
        }
        if kind == RTM_NEWNEIGH
            && let Some(message) = reply.get(at + NLMSG_HEADER..at + length)
            && let Some(neighbour) = neighbour(message)
        {
            found.push(neighbour);
        }
        at += length.next_multiple_of(4);
    }
    (found, false)
}

/// An `ndmsg` and its attributes: a live IPv6 neighbour with both addresses.
fn neighbour(message: &[u8]) -> Option<(String, Ipv6Addr)> {
    if *message.first()? != AF_INET6 || u16_at(message, 8)? & NUD_LIVE == 0 {
        return None;
    }
    let (mut ip, mut mac) = (None, None);
    let mut at = NDMSG;
    while let (Some(length), Some(kind)) = (u16_at(message, at), u16_at(message, at + 2)) {
        let length = usize::from(length);
        let value = message.get(at + 4..at + length)?;
        match kind {
            NDA_DST => ip = <[u8; 16]>::try_from(value).ok().map(Ipv6Addr::from),
            NDA_LLADDR if value.len() == 6 => {
                mac = Some(
                    value
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<Vec<_>>()
                        .join(":"),
                );
            }
            _ => {}
        }
        if length < 4 {
            return None;
        }
        at += length.next_multiple_of(4);
    }
    let ip = ip.filter(|ip| {
        !ip.is_unspecified()
            && !ip.is_loopback()
            && !ip.is_multicast()
            && !ip.is_unicast_link_local()
    })?;
    Some((mac.filter(|mac| mac != "00:00:00:00:00:00")?, ip))
}

/// Asks the kernel, at most a few replies; nothing if it can't.
fn table() -> Vec<(String, Ipv6Addr)> {
    use rustix::net::{
        AddressFamily, RecvFlags, SendFlags, SocketType, netlink::SocketAddrNetlink, recv, sendto,
        socket,
    };
    let Ok(socket) = socket(AddressFamily::NETLINK, SocketType::RAW, None) else {
        return Vec::new();
    };
    if sendto(
        &socket,
        &request(),
        SendFlags::empty(),
        &SocketAddrNetlink::new(0, 0),
    )
    .is_err()
    {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut buffer = vec![0u8; 32 * 1024];
    for _ in 0..64 {
        let Ok((_, got)) = recv(&socket, &mut buffer[..], RecvFlags::empty()) else {
            break;
        };
        let (more, done) = parse(buffer.get(..got).unwrap_or_default());
        found.extend(more);
        if done || got == 0 || found.len() >= ghostship_proto::MAX_NEIGHBOURS {
            break;
        }
    }
    found
}

/// Adds the IPv6 addresses of devices already in `devices`, each as its own
/// entry (Bottleship merges them by hardware address).
pub fn add_to(devices: &mut Vec<Neighbour>) {
    add_from(devices, table());
}

fn add_from(devices: &mut Vec<Neighbour>, table: Vec<(String, Ipv6Addr)>) {
    let mut added: Vec<Neighbour> = Vec::new();
    for (mac, ip) in table {
        let ip = ip.to_string();
        let known = devices.iter().any(|device| device.mac == mac);
        let count = added.iter().filter(|device| device.mac == mac).count();
        if !known || count >= MAX_PER_DEVICE || added.iter().any(|d| d.ip == ip) {
            continue;
        }
        added.push(Neighbour {
            mac,
            ip,
            ..Neighbour::default()
        });
    }
    let room = ghostship_proto::MAX_NEIGHBOURS.saturating_sub(devices.len());
    devices.extend(added.into_iter().take(room));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// A reply holding one `RTM_NEWNEIGH` for `ip` and `mac` in `state`.
    fn entry(ip: Ipv6Addr, mac: Option<[u8; 6]>, state: u16) -> Vec<u8> {
        let mut message = vec![AF_INET6, 0, 0, 0];
        message.extend_from_slice(&2i32.to_ne_bytes());
        message.extend_from_slice(&state.to_ne_bytes());
        message.extend_from_slice(&[0, 0]);
        message.extend_from_slice(&20u16.to_ne_bytes());
        message.extend_from_slice(&NDA_DST.to_ne_bytes());
        message.extend_from_slice(&ip.octets());
        if let Some(mac) = mac {
            message.extend_from_slice(&10u16.to_ne_bytes());
            message.extend_from_slice(&NDA_LLADDR.to_ne_bytes());
            message.extend_from_slice(&mac);
            message.extend_from_slice(&[0, 0]);
        }
        let mut out = Vec::new();
        out.extend_from_slice(
            &u32::try_from(NLMSG_HEADER + message.len())
                .unwrap()
                .to_ne_bytes(),
        );
        out.extend_from_slice(&RTM_NEWNEIGH.to_ne_bytes());
        out.extend_from_slice(&[0; 10]);
        out.extend_from_slice(&message);
        out
    }

    fn done() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&20u32.to_ne_bytes());
        out.extend_from_slice(&NLMSG_DONE.to_ne_bytes());
        out.extend_from_slice(&[0; 14]);
        out
    }

    const MAC: [u8; 6] = [0x3c, 0x22, 0xfb, 0, 0, 1];

    #[test]
    fn live_neighbours_with_both_addresses_are_read() {
        let global: Ipv6Addr = "2001:db8::10".parse().unwrap();
        let mut reply = entry(global, Some(MAC), 0x02);
        reply.extend(entry("fe80::1".parse().unwrap(), Some(MAC), 0x02));
        reply.extend(entry("fd00::20".parse().unwrap(), Some(MAC), 0x20)); // failed
        reply.extend(entry("fd00::21".parse().unwrap(), None, 0x04)); // no hardware address
        reply.extend(done());
        let (found, finished) = parse(&reply);
        assert!(finished);
        assert_eq!(found, vec![("3c:22:fb:00:00:01".to_string(), global)]);
        // Cut short or garbled: what was whole is kept, nothing panics.
        let (cut, _) = parse(&reply[..reply.len() - 30]);
        assert_eq!(cut.len(), 1);
        assert!(parse(&[0xff; 7]).0.is_empty());
        let mut lying = entry(global, Some(MAC), 0x02);
        lying[0] = 0xff;
        assert!(parse(&lying).0.is_empty());
        assert_eq!(request().len(), NLMSG_HEADER + NDMSG);
    }

    #[test]
    fn only_devices_already_found_get_their_ipv6_addresses() {
        let mut devices = vec![Neighbour {
            mac: "3c:22:fb:00:00:01".into(),
            ip: "192.168.1.20".into(),
            ..Neighbour::default()
        }];
        let table: Vec<(String, Ipv6Addr)> = (1..=5)
            .map(|n| {
                (
                    "3c:22:fb:00:00:01".to_string(),
                    format!("2001:db8::{n}").parse().unwrap(),
                )
            })
            .chain([(
                "02:00:00:00:00:09".to_string(),
                "2001:db8::99".parse().unwrap(),
            )])
            .collect();
        add_from(&mut devices, table);
        assert_eq!(devices.len(), 1 + MAX_PER_DEVICE);
        assert!(
            devices
                .iter()
                .all(|device| device.mac == "3c:22:fb:00:00:01")
        );
        assert_eq!(devices[1].ip, "2001:db8::1");
    }
}

#[cfg(test)]
mod live {
    /// On a real machine: `cargo test -p ghostship live_ipv6 -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_ipv6() {
        let found = super::table();
        println!("{} live IPv6 neighbours", found.len());
        for (mac, ip) in &found {
            println!("{mac} {ip}");
        }
    }
}
