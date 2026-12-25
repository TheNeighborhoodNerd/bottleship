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

/// How often the subnets are swept unless the host says
/// (`GHOSTSHIP_SWEEP_EVERY`, in minutes, within [`SWEEP_MINUTES`]).
pub const SWEEP_SECONDS: u64 = 3600;
pub const SWEEP_MINUTES: std::ops::RangeInclusive<u64> = 15..=1440;

/// `GHOSTSHIP_SWEEP_EVERY` as seconds: empty is the hour; anything but whole
/// minutes within [`SWEEP_MINUTES`] stops Ghostship, like a wrong subnet.
pub fn sweep_every(text: &str) -> Result<u64, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(SWEEP_SECONDS);
    }
    text.parse::<u64>()
        .ok()
        .filter(|minutes| SWEEP_MINUTES.contains(minutes))
        .map(|minutes| minutes * 60)
        .ok_or_else(|| {
            format!(
                "GHOSTSHIP_SWEEP_EVERY is \"{text}\": give the minutes between sweeps, from {} to {}, like 30",
                SWEEP_MINUTES.start(),
                SWEEP_MINUTES.end()
            )
        })
}
/// The machine's DNS servers, for reverse names (step 52).
const RESOLV_CONF: &str = "/etc/resolv.conf";

/// Runs for as long as Ghostship does, apart from its connection to
/// Bottleship (review, 2026-11-19: a sweep per reconnection would let a
/// Bottleship that drops the link set the pace). Only `sweep`, which the
/// host or its own code allows, and the host's GHOSTSHIP_SUBNET start it, at
/// the host's pace (`GHOSTSHIP_SWEEP_EVERY`, an hour unless set, at least 15
/// minutes), one sweep at a time, and only while paired.
pub async fn keep_sweeping(settings: crate::config::Settings) {
    if settings.subnets.is_empty() {
        return;
    }
    loop {
        settings.wait_for("sweep").await;
        sweep_while_allowed(&settings).await;
    }
}

/// The hourly sweeps, until they are turned off.
async fn sweep_while_allowed(settings: &crate::config::Settings) {
    let period = Duration::from_secs(settings.sweep_every);
    let mut every = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        period,
    );
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        // The hour, or Bottleship's "Scan now" (Scanopy port, P3 Scan), which
        // `crate::scans::ask` lets through only when no run is near.
        tokio::select! {
            _ = every.tick() => {}
            () = crate::scans::NOW.notified() => {}
        }
        if !settings.allows_now("sweep") {
            return;
        }
        let total: usize = settings
            .subnets
            .iter()
            .map(|(network, prefix)| hosts(*network, *prefix).len())
            .sum();
        let full = crate::scans::begin(&settings.subnets, u32::try_from(total).unwrap_or(u32::MAX));
        let mut done: u32 = 0;
        let mut failed = false;
        for (network, prefix) in &settings.subnets {
            match sweep(*network, *prefix, done).await {
                Some(sent) => done = done.saturating_add(sent),
                None => {
                    crate::scans::warn(ghostship_proto::scan::ScanWarning::NoSocket);
                    failed = true;
                }
            }
        }
        crate::scans::naming();
        // Step 52: names for what the sweep found, once the kernel has
        // had a moment to finish its lookups.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let found = read(&settings.proc_dir);
        let resolv_conf = std::fs::read_to_string(RESOLV_CONF).unwrap_or_default();
        crate::names::find(&found, &settings.subnets, &resolv_conf).await;
        // A full run (asked from Bottleship): the service check now, if
        // the host still allows it, instead of waiting for its day.
        if full && crate::services::allowed_now(settings) {
            crate::services::check(settings, &found).await;
        }
        let on_subnets = found
            .iter()
            .filter_map(|neighbour| neighbour.ip.parse::<Ipv4Addr>().ok())
            .filter(|ip| {
                settings
                    .subnets
                    .iter()
                    .any(|(network, prefix)| crate::names::in_subnet(*ip, *network, *prefix))
            })
            .count();
        crate::scans::finish(u32::try_from(on_subnets).unwrap_or(u32::MAX), failed);
    }
}

/// One sweep: an empty packet to port 9 of each host, paced, then the
/// socket is closed. Errors (no route, a full buffer) only skip addresses,
/// noted as a warning on the run. `before`: addresses already sent to in
/// this run, for its progress. The addresses covered, or `None` when no
/// socket could be opened.
pub async fn sweep(network: Ipv4Addr, prefix: u8, before: u32) -> Option<u32> {
    let socket = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .ok()?;
    let pause = Duration::from_millis(1000 / PER_SECOND);
    let mut sent: u32 = 0;
    for host in hosts(network, prefix) {
        if socket.send_to(&[], (host, 9)).await.is_err() {
            crate::scans::warn(ghostship_proto::scan::ScanWarning::SomeUnreachable);
        }
        sent = sent.saturating_add(1);
        if sent.is_multiple_of(16) {
            crate::scans::progress(before.saturating_add(sent));
        }
        tokio::time::sleep(pause).await;
    }
    crate::scans::progress(before.saturating_add(sent));
    Some(sent)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_sweep_pace_is_whole_minutes_within_its_range() {
        assert_eq!(sweep_every(""), Ok(SWEEP_SECONDS));
        assert_eq!(sweep_every(" 30 "), Ok(1800));
        assert_eq!(sweep_every("1440"), Ok(86_400));
        for wrong in ["14", "1441", "0", "-5", "half", "1.5"] {
            assert!(sweep_every(wrong).is_err(), "{wrong}");
        }
    }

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
