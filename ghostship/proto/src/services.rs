//! The service check and waking a device (step 52, f152 and f154).
//!
//! Both are asked for only of a Ghostship whose Hello lists
//! [`FEATURE_SERVICES`] or [`FEATURE_WAKE`]: an unknown message ends an
//! older peer's connection.

use serde::{Deserialize, Serialize};

pub const FEATURE_SERVICES: &str = "services";
pub const FEATURE_WAKE: &str = "wake";

/// The only TCP ports the service check ever tries, with their plain
/// names: SSH, the web, and the usual ports of the apps people run.
pub const SERVICE_PORTS: [(u16, &str); 16] = [
    (22, "SSH"),
    (80, "web"),
    (443, "web (https)"),
    (445, "file sharing"),
    (2283, "Immich"),
    (3389, "remote desktop"),
    (5055, "Seerr"),
    (5900, "VNC"),
    (7878, "Radarr"),
    (8080, "web (8080)"),
    (8096, "Jellyfin"),
    (8443, "web (8443)"),
    (8686, "Lidarr"),
    (8989, "Sonarr"),
    (9696, "Prowlarr"),
    (32400, "Plex"),
];

/// The most devices in one report.
pub const MAX_CHECKED: usize = 256;

pub fn is_service_port(port: u16) -> bool {
    SERVICE_PORTS.iter().any(|(known, _)| *known == port)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServicesAsk {
    pub id: u64,
    pub at: i64,
}

/// The last service check's result: which devices answered on which ports.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ServicesReport {
    pub id: u64,
    pub at: i64,
    /// When the check ran (0: none yet).
    pub checked_at: i64,
    pub found: Vec<Answered>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    /// From the same neighbour-table read as `ip`.
    pub mac: String,
    pub ip: String,
    pub ports: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WakeRequest {
    pub id: u64,
    pub at: i64,
    pub mac: String,
}

/// A hardware address a device can be woken by: `aa:bb:cc:dd:ee:ff` (any
/// case), not multicast (the low bit of the first byte), not all zero.
pub fn wake_mac(mac: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = mac.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut bytes = [0u8; 6];
    for (byte, part) in bytes.iter_mut().zip(&parts) {
        if part.len() != 2 {
            return None;
        }
        *byte = u8::from_str_radix(part, 16).ok()?;
    }
    let multicast = bytes[0] & 1 == 1;
    (!multicast && bytes != [0; 6]).then_some(bytes)
}

/// The magic packet: six `0xFF`, then the address sixteen times.
pub fn magic_packet(mac: [u8; 6]) -> Vec<u8> {
    let mut packet = vec![0xFF; 6];
    for _ in 0..16 {
        packet.extend_from_slice(&mac);
    }
    packet
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_port_list_is_fixed() {
        let ports: Vec<u16> = SERVICE_PORTS.iter().map(|(p, _)| *p).collect();
        assert_eq!(
            ports,
            vec![
                22, 80, 443, 445, 2283, 3389, 5055, 5900, 7878, 8080, 8096, 8443, 8686, 8989, 9696,
                32400
            ]
        );
        assert!(is_service_port(8096) && !is_service_port(23));
    }

    #[test]
    fn only_unicast_addresses_wake() {
        assert_eq!(wake_mac("02:00:00:00:00:01"), Some([2, 0, 0, 0, 0, 1]));
        assert_eq!(
            wake_mac("AA:BB:CC:DD:EE:FE"),
            Some([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xfe])
        );
        for bad in [
            "ff:ff:ff:ff:ff:ff",
            "01:00:5e:00:00:01",
            "00:00:00:00:00:00",
            "02:00:00:00:00",
            "02:00:00:00:00:0g",
            "002:00:00:00:00:01",
        ] {
            assert_eq!(wake_mac(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_magic_packet_is_six_ffs_and_sixteen_addresses() {
        let packet = magic_packet([1, 2, 3, 4, 5, 6]);
        assert_eq!(packet.len(), 102);
        assert_eq!(&packet[..6], &[0xFF; 6]);
        assert!(
            packet[6..]
                .chunks(6)
                .all(|chunk| chunk == [1, 2, 3, 4, 5, 6])
        );
    }
}
