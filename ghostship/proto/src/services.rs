//! The service check and waking a device (step 52, f152 and f154).
//!
//! Both are asked for only of a Ghostship whose Hello lists
//! [`FEATURE_SERVICES`] or [`FEATURE_WAKE`]: an unknown message ends an
//! older peer's connection.
//!
//! # Source
//!
//! The rules for reading an SSH server's identification line (`ssh_greeting`)
//! follow Scanopy's SSH probe.
//! Scanopy: <https://github.com/scanopy/scanopy>, 0.20.5, read at commit
//! `0b6e79d`; copyright (C) 2025 mayanayza (as its LICENSE.md names it); GNU
//! Affero General Public License v3, AGPL-3.0-only (its `backend/Cargo.toml`
//! says "AGPL-3.0-only OR LicenseRef-Scanopy-Commercial"; the commercial
//! licence is a separate one we do not use). The licence text is
//! `licenses/AGPL-3.0-scanopy.txt`; the credit is in THIRD-PARTY-NOTICES.md.
//! Changes from Scanopy: only the identification line is kept (`SSH-` then
//! printable ASCII, at most 255 bytes), never a banner before it, and anything
//! else is refused.

use serde::{Deserialize, Serialize};

pub const FEATURE_SERVICES: &str = "services";
pub const FEATURE_WAKE: &str = "wake";
/// The service check also reads what an SSH server says first (Scanopy
/// port, P3a): sent only after [`crate::ToGhostship::GreetingsWanted`].
pub const FEATURE_GREETINGS: &str = "greetings";
/// RFC 4253 4.2: the identification line, `\r\n` included, is at most 255.
pub const MAX_GREETING: usize = 255;
/// With the host's own `identify` word, the service check also asks each
/// app port it found open one fixed question over plain HTTP (Scanopy port,
/// P3b), and says which ports answered as their app: sent only after
/// [`crate::ToGhostship::IdentifyWanted`].
pub const FEATURE_IDENTIFY: &str = "identify";
/// The most of an answer read, headers included.
pub const MAX_ANSWER: usize = 32 * 1024;

/// The only questions asked, one per port: the port, the path asked for, and
/// the text the answer contains (any case) when that port's usual app answers.
/// Every port is in [`SERVICE_PORTS`]; the paths and texts are Scanopy's
/// (server/services/definitions), the Seerr text covering its older names.
pub const APP_QUESTIONS: [(u16, &str, &str); 8] = [
    (2283, "/photos", "immich"),
    (5055, "/", "seerr"),
    (7878, "/Content/manifest.json", "radarr"),
    (8096, "/System/Info/Public", "jellyfin"),
    (8686, "/Content/manifest.json", "lidarr"),
    (8989, "/Content/manifest.json", "sonarr"),
    (9696, "/Content/manifest.json", "prowlarr"),
    (32400, "/web/index.html", "plex"),
];

/// The question for a port, if it has one: `(path, text)`.
pub fn app_question(port: u16) -> Option<(&'static str, &'static str)> {
    APP_QUESTIONS
        .iter()
        .find(|(known, _, _)| *known == port)
        .map(|(_, path, text)| (*path, *text))
}

/// Whether an answer from `port` contains its app's text (any case).
pub fn answers_as_app(port: u16, answer: &[u8]) -> bool {
    let Some((_, text)) = app_question(port) else {
        return false;
    };
    let answer = &answer[..answer.len().min(MAX_ANSWER)];
    answer
        .windows(text.len())
        .any(|window| window.eq_ignore_ascii_case(text.as_bytes()))
}

/// The request sent: a plain GET for the port's path, nothing about the asker.
pub fn app_request(ip: &str, port: u16) -> Option<String> {
    let (path, _) = app_question(port)?;
    Some(
        [
            "GET ",
            path,
            " HTTP/1.1\r\nHost: ",
            ip,
            ":",
            &port.to_string(),
            "\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        ]
        .concat(),
    )
}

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
    /// What the SSH server on port 22 said first, checked by
    /// [`ssh_greeting`]. Sent only after `GreetingsWanted`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<String>,
    /// The ports among `ports` whose answer matched their app
    /// ([`APP_QUESTIONS`]). Sent only after `IdentifyWanted`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identified: Vec<u16>,
}

/// An SSH server's identification line from the first bytes it sent:
/// `SSH-` then printable ASCII, the whole line at most [`MAX_GREETING`].
/// Anything else (a banner before it, a binary answer) is `None`: RFC 4253
/// lets a server send other lines first, but they are free text, so they
/// are never kept.
pub fn ssh_greeting(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| *b == b'\n')?;
    if end + 1 > MAX_GREETING {
        return None;
    }
    let line = bytes[..end].strip_suffix(b"\r").unwrap_or(&bytes[..end]);
    (line.starts_with(b"SSH-") && line.iter().all(|b| (0x20..0x7f).contains(b)))
        .then(|| String::from_utf8_lossy(line).into_owned())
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
    fn every_app_question_is_on_a_checked_port_once() {
        for (n, (port, path, text)) in APP_QUESTIONS.iter().enumerate() {
            assert!(is_service_port(*port), "{port}");
            assert!(path.starts_with('/') && !text.is_empty());
            assert!(!APP_QUESTIONS[n + 1..].iter().any(|(p, _, _)| p == port));
        }
        assert_eq!(app_question(22), None);
        assert_eq!(
            app_question(8096),
            Some(("/System/Info/Public", "jellyfin"))
        );
    }

    #[test]
    fn an_answer_matches_only_its_own_app() {
        let jellyfin =
            b"HTTP/1.1 200 OK\r\n\r\n{\"ServerName\":\"box\",\"ProductName\":\"Jellyfin Server\"}";
        assert!(answers_as_app(8096, jellyfin));
        assert!(!answers_as_app(8989, jellyfin));
        assert!(!answers_as_app(22, jellyfin));
        assert!(answers_as_app(5055, b"<title>Jellyseerr</title>"));
        assert!(!answers_as_app(8096, b""));
        let mut late = vec![b' '; MAX_ANSWER];
        late.extend_from_slice(b"Jellyfin");
        assert!(!answers_as_app(8096, &late));
    }

    #[test]
    fn the_request_is_a_plain_get() {
        assert_eq!(
            app_request("192.0.2.5", 8989).unwrap(),
            "GET /Content/manifest.json HTTP/1.1\r\nHost: 192.0.2.5:8989\r\nAccept: */*\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(app_request("192.0.2.5", 22), None);
    }

    #[test]
    fn only_a_plain_ssh_line_is_kept() {
        assert_eq!(
            ssh_greeting(b"SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5\r\n").as_deref(),
            Some("SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5")
        );
        assert_eq!(
            ssh_greeting(b"SSH-2.0-dropbear\n").as_deref(),
            Some("SSH-2.0-dropbear")
        );
        // No line end yet, a banner first, control bytes, too long: nothing.
        assert_eq!(ssh_greeting(b"SSH-2.0-OpenSSH"), None);
        assert_eq!(ssh_greeting(b"Welcome!\r\nSSH-2.0-x\r\n"), None);
        assert_eq!(ssh_greeting(b"SSH-2.0-\x1b[31mred\r\n"), None);
        assert_eq!(ssh_greeting(b"SSH-2.0-caf\xc3\xa9\r\n"), None);
        let long = [b"SSH-2.0-".as_slice(), &[b'a'; 250], b"\r\n"].concat();
        assert_eq!(ssh_greeting(&long), None);
        // An older Bottleship's report has no `ssh`; one without it reads.
        let old = r#"{"mac":"aa:bb:cc:dd:ee:ff","ip":"10.0.0.2","ports":[22]}"#;
        let read: Answered = serde_json::from_str(old).unwrap();
        assert_eq!(read.ssh, None);
        assert_eq!(serde_json::to_string(&read).unwrap(), old);
    }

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
