//! The devices on this machine's network (step 44, network map), off unless
//! the host allows it:
//!
//! - `devices`: read the kernel's neighbour table (`/proc/net/arp`). No
//!   packets are sent.
//! - `sweep`, with `GHOSTSHIP_SUBNET`: once an hour, send one empty UDP
//!   packet to port 9 (discard) of every address in that one private subnet,
//!   at most 50 a second. The kernel then looks each address up, which fills
//!   the neighbour table for the next read. No raw sockets or privileges; the
//!   socket is closed when the sweep ends, and nothing ever answers anyone.
//!
//! After each sweep, names for what it found (step 52, see [`crate::names`]):
//! reverse names from the home's DNS server and one multicast DNS question.
//!
//! Both need the container on the host's network (`network_mode: host`),
//! or the table is only the container's own.

use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use ghostship_proto::{MAX_NEIGHBOURS, Neighbour};

/// The largest subnet a sweep covers (a /22: 1,024 addresses).
pub const WIDEST_PREFIX: u8 = 22;
/// Pings a second, at most.
const PER_SECOND: u64 = 50;

/// A hardware address as the table writes it, if it is a real one.
fn mac_ok(mac: &str) -> bool {
    let parts: Vec<&str> = mac.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
        && mac != "00:00:00:00:00:00"
}

/// The neighbour table's complete entries, at most [`MAX_NEIGHBOURS`].
pub fn parse_arp(text: &str) -> Vec<Neighbour> {
    let mut found: Vec<Neighbour> = Vec::new();
    // IP address, HW type, Flags, HW address, Mask, Device.
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (Some(ip), Some(flags), Some(mac)) = (fields.first(), fields.get(2), fields.get(3))
        else {
            continue;
        };
        // 0x0: still being looked up, or gone.
        let complete = u32::from_str_radix(flags.trim_start_matches("0x"), 16)
            .is_ok_and(|flags| flags & 0x2 != 0);
        let mac = mac.to_ascii_lowercase();
        if !complete || !mac_ok(&mac) || ip.parse::<Ipv4Addr>().is_err() {
            continue;
        }
        if found
            .iter()
            .any(|known| known.mac == mac && known.ip == *ip)
        {
            continue;
        }
        found.push(Neighbour {
            mac,
            ip: (*ip).to_string(),
            ..Neighbour::default()
        });
        if found.len() >= MAX_NEIGHBOURS {
            break;
        }
    }
    found
}

/// Reads the neighbour table (`<proc>/net/arp`). Nothing, if it can't.
pub fn read(proc_dir: &Path) -> Vec<Neighbour> {
    std::fs::read_to_string(proc_dir.join("net").join("arp"))
        .map(|text| parse_arp(&text))
        .unwrap_or_default()
}

/// `GHOSTSHIP_SUBNET`: a private IPv4 subnet (`192.168.1.0/24`), no wider
/// than a /22. Public ranges are never swept.
pub fn subnet(text: &str) -> Result<(Ipv4Addr, u8), String> {
    let (address, prefix) = text
        .trim()
        .split_once('/')
        .ok_or_else(|| "GHOSTSHIP_SUBNET needs a prefix, like 192.168.1.0/24".to_string())?;
    let address: Ipv4Addr = address
        .parse()
        .map_err(|_| format!("GHOSTSHIP_SUBNET has \"{address}\", which isn't an IPv4 address"))?;
    let prefix: u8 = prefix
        .parse()
        .ok()
        .filter(|prefix| (WIDEST_PREFIX..=30).contains(prefix))
        .ok_or_else(|| {
            format!("GHOSTSHIP_SUBNET's prefix must be /{WIDEST_PREFIX} to /30 (at most 1,024 addresses)")
        })?;
    if !address.is_private() {
        return Err(
            "GHOSTSHIP_SUBNET must be a home (private) range: 10.x, 172.16-31.x or 192.168.x"
                .to_string(),
        );
    }
    let mask = u32::MAX << (32 - u32::from(prefix));
    Ok((Ipv4Addr::from(u32::from(address) & mask), prefix))
}

/// The most subnets `GHOSTSHIP_SUBNET` may name (step 52, f151).
pub const MAX_SUBNETS: usize = 4;

/// `GHOSTSHIP_SUBNET`: one subnet, or up to [`MAX_SUBNETS`] separated by
/// commas (`192.168.1.0/24,192.168.20.0/24`), each as [`subnet`] wants and
/// none overlapping another.
pub fn subnets(text: &str) -> Result<Vec<(Ipv4Addr, u8)>, String> {
    let mut out: Vec<(Ipv4Addr, u8)> = Vec::new();
    for part in text
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let found = subnet(part)?;
        if out
            .iter()
            .any(|known| crate::names::in_subnet(found.0, known.0, known.1.min(found.1)))
        {
            return Err(format!(
                "GHOSTSHIP_SUBNET names {part} twice, or inside another"
            ));
        }
        out.push(found);
    }
    if out.len() > MAX_SUBNETS {
        return Err(format!(
            "GHOSTSHIP_SUBNET may name at most {MAX_SUBNETS} subnets"
        ));
    }
    Ok(out)
}

/// Every host address in a subnet (not the network or broadcast address).
pub fn hosts(network: Ipv4Addr, prefix: u8) -> Vec<Ipv4Addr> {
    let first = u32::from(network);
    let size = 1u32 << (32 - u32::from(prefix));
    (first + 1..first + size - 1).map(Ipv4Addr::from).collect()
}

/// How often the subnet is swept.
const SWEEP_SECONDS: u64 = 3600;
/// The machine's DNS servers, for reverse names (step 52).
const RESOLV_CONF: &str = "/etc/resolv.conf";

/// Runs for as long as Ghostship does, apart from its connection to
/// Bottleship (review, 2026-11-19: a sweep per reconnection would let a
/// Bottleship that drops the link set the pace). Only the host's own
/// settings (`sweep` in GHOSTSHIP_ALLOW and GHOSTSHIP_SUBNET) start it, at
/// most once an hour, one sweep at a time, and only while paired.
pub async fn keep_sweeping(settings: crate::config::Settings) {
    if settings.subnets.is_empty() || !settings.allows("sweep") {
        return;
    }
    let period = Duration::from_secs(SWEEP_SECONDS);
    let mut every = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        period,
    );
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        if crate::config::Paired::load(&settings.state_file()).is_some() {
            for (network, prefix) in &settings.subnets {
                sweep(*network, *prefix).await;
            }
            // Step 52: names for what the sweep found, once the kernel has
            // had a moment to finish its lookups.
            tokio::time::sleep(Duration::from_secs(5)).await;
            let found = read(&settings.proc_dir);
            let resolv_conf = std::fs::read_to_string(RESOLV_CONF).unwrap_or_default();
            crate::names::find(&found, &settings.subnets, &resolv_conf).await;
        }
    }
}

/// One sweep: an empty packet to port 9 of each host, paced, then the
/// socket is closed. Errors (no route, a full buffer) only skip addresses.
pub async fn sweep(network: Ipv4Addr, prefix: u8) {
    let Ok(socket) = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return;
    };
    let pause = Duration::from_millis(1000 / PER_SECOND);
    for host in hosts(network, prefix) {
        let _ = socket.send_to(&[], (host, 9)).await;
        tokio::time::sleep(pause).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_table_gives_complete_entries_only() {
        let text = "IP address       HW type     Flags       HW address            Mask     Device
192.168.1.1      0x1         0x2         AA:BB:CC:00:11:22     *        eth0
192.168.1.40     0x1         0x0         00:00:00:00:00:00     *        eth0
192.168.1.41     0x1         0x2         00:00:00:00:00:00     *        eth0
192.168.1.42     0x1         0x6         02:42:ac:11:00:02     *        docker0
not-an-ip        0x1         0x2         02:42:ac:11:00:03     *        eth0
192.168.1.1      0x1         0x2         aa:bb:cc:00:11:22     *        eth0
";
        let found = parse_arp(text);
        assert_eq!(
            found,
            vec![
                Neighbour {
                    mac: "aa:bb:cc:00:11:22".into(),
                    ip: "192.168.1.1".into(),
                    ..Neighbour::default()
                },
                Neighbour {
                    mac: "02:42:ac:11:00:02".into(),
                    ip: "192.168.1.42".into(),
                    ..Neighbour::default()
                },
            ]
        );
    }

    #[test]
    fn a_flood_stops_at_the_limit() {
        let mut text = String::from("header\n");
        for n in 0..5000u32 {
            text.push_str(&format!(
                "192.168.{}.{} 0x1 0x2 02:00:00:00:{:02x}:{:02x} * eth0\n",
                n / 250,
                n % 250 + 1,
                n >> 8,
                n & 0xff
            ));
        }
        assert_eq!(parse_arp(&text).len(), MAX_NEIGHBOURS);
    }

    #[test]
    fn only_small_private_subnets_are_swept() {
        assert_eq!(
            subnet("192.168.1.77/24").unwrap(),
            ("192.168.1.0".parse().unwrap(), 24)
        );
        assert_eq!(subnet("192.168.120.0/22").unwrap().1, 22);
        for bad in [
            "192.168.1.0",
            "192.168.0.0/16",
            "8.8.8.0/24",
            "192.168.1.0/31",
            "x/24",
            "1.2.3.4/24",
        ] {
            assert!(subnet(bad).is_err(), "{bad}");
        }
        let all = hosts("192.168.1.0".parse().unwrap(), 24);
        assert_eq!(all.len(), 254);
        assert_eq!(all[0].to_string(), "192.168.1.1");
        assert_eq!(all[253].to_string(), "192.168.1.254");
        assert_eq!(hosts("192.168.120.0".parse().unwrap(), 22).len(), 1022);
    }

    #[test]
    fn up_to_four_subnets_that_dont_overlap() {
        let two = subnets("192.168.1.0/24, 192.168.20.0/24").unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(two[1], ("192.168.20.0".parse().unwrap(), 24));
        assert_eq!(subnets("192.168.104.0/24").unwrap().len(), 1);
        assert!(
            subnets("192.168.104.0/24,192.168.105.0/24,192.168.106.0/24,192.168.107.0/24")
                .unwrap()
                .len()
                == 4
        );
        for bad in [
            "192.168.104.0/24,192.168.105.0/24,192.168.106.0/24,192.168.107.0/24,192.168.108.0/24",
            "192.168.1.0/24,192.168.1.0/24",
            "192.168.104.0/22,192.168.105.0/24",
            "192.168.105.0/24,192.168.104.0/22",
            "192.168.1.0/24,8.8.8.0/24",
        ] {
            assert!(subnets(bad).is_err(), "{bad}");
        }
    }
}
