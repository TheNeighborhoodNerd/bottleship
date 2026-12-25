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
/// With `services`, the check also reads the certificate on each https port
/// in [`CERT_PORTS`] that answered (S1): who it is for, who issued it, when
/// it ends. Sent only after [`crate::ToGhostship::CertsWanted`].
pub const FEATURE_CERTS: &str = "certs";
/// The only ports a certificate is read from.
pub const CERT_PORTS: [u16; 2] = [443, 8443];
/// The longest name kept from a certificate (it is free text from a device).
pub const MAX_CERT_NAME: usize = 200;
/// The earliest and latest end date kept (1990-01-01 and 2200-01-01, UTC):
/// outside them the certificate is nonsense, or "never" written as a far date.
const EARLIEST_END: i64 = 631_152_000;
const LATEST_END: i64 = 7_258_118_400;
/// The most of an answer read, headers included.
pub const MAX_ANSWER: usize = 32 * 1024;

/// What a device's https port said about itself in its certificate. Never
/// checked against any authority: the point is only when it ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortCert {
    pub port: u16,
    /// Who it is for: the common name, else the organisation.
    pub subject: String,
    /// Who issued it, the same way.
    pub issuer: String,
    /// When it ends, as Unix seconds.
    pub not_after: i64,
}

/// A name from a certificate: control characters taken out, cut to
/// [`MAX_CERT_NAME`] letters. The device wrote it; it is never trusted.
pub fn cert_name(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_CERT_NAME)
        .collect::<String>()
        .trim()
        .to_string()
}

impl PortCert {
    /// The same certificate made safe, or `None` when it can't be kept: not
    /// one of [`CERT_PORTS`], no name, or an end date that can't be real
    /// (one past the year 2200 is kept as the year 2200).
    pub fn checked(&self) -> Option<Self> {
        if !CERT_PORTS.contains(&self.port) || self.not_after < EARLIEST_END {
            return None;
        }
        let subject = cert_name(&self.subject);
        if subject.is_empty() {
            return None;
        }
        Some(Self {
            port: self.port,
            subject,
            issuer: cert_name(&self.issuer),
            not_after: self.not_after.min(LATEST_END),
        })
    }
}

/// The only questions asked, one per port: the port, the path asked for, and
/// the text the answer contains (any case) when that port's usual app answers.
/// Every port is in [`SERVICE_PORTS`]; the paths and texts are Scanopy's
/// (server/services/definitions), the Seerr text covering its older names;
/// the Docker API one is the engine's own `/version`.
pub const APP_QUESTIONS: [(u16, &str, &str); 9] = [
    (2283, "/photos", "immich"),
    // S3: an unencrypted Docker or Podman API answers `/version` with its
    // `ApiVersion`; only that port, only plain HTTP.
    (2375, "/version", "ApiVersion"),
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

/// The ports that aren't the web, each identified by its own protocol's first
/// step (S3), with the `identify` word like [`APP_QUESTIONS`]. Read only: no
/// sign-in is ever tried. MQTT is left out, since even asking means signing
/// in (anonymously).
pub const PROBE_PORTS: [u16; 4] = [554, 3389, 3493, 5900];

/// Whether an open port can be identified: by its app's question, or by its
/// protocol's first step.
pub fn can_identify(port: u16) -> bool {
    app_question(port).is_some() || PROBE_PORTS.contains(&port)
}

/// What Ghostship sends a [`PROBE_PORTS`] port first, if anything (VNC
/// speaks first). `host`: the device's address, for a camera's question.
pub fn probe_request(port: u16, host: &str) -> Option<Vec<u8>> {
    match port {
        // A camera stream: which methods it takes (RFC 2326 10.1).
        554 => Some(format!("OPTIONS rtsp://{host}:554/ RTSP/1.0\r\nCSeq: 1\r\n\r\n").into_bytes()),
        // Remote desktop: an X.224 connection request asking for TLS or
        // network-level sign-in (MS-RDPBCGR 2.2.1.1), nothing else.
        3389 => Some(vec![
            0x03, 0x00, 0x00, 0x13, 0x0e, 0xe0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x08,
            0x00, 0x03, 0x00, 0x00, 0x00,
        ]),
        // A UPS monitor (NUT): its version, which needs no sign-in.
        3493 => Some(b"VER\n".to_vec()),
        _ => None,
    }
}

/// Whether a [`PROBE_PORTS`] port's first answer is its protocol's.
pub fn probe_answered(port: u16, answer: &[u8]) -> bool {
    let has = |text: &[u8]| {
        answer
            .windows(text.len())
            .any(|w| w.eq_ignore_ascii_case(text))
    };
    match port {
        554 => answer.starts_with(b"RTSP/1.0 "),
        // A TPKT, then an X.224 connection confirm.
        3389 => answer.len() >= 11 && answer[0] == 0x03 && answer[1] == 0x00 && answer[5] == 0xd0,
        3493 => has(b"Network UPS Tools") || has(b"upsd"),
        5900 => vnc_version(answer).is_some(),
        _ => false,
    }
}

/// The version a VNC server says first, `RFB 003.008\n` as (3, 8).
pub fn vnc_version(greeting: &[u8]) -> Option<(u16, u16)> {
    let line = greeting.get(..12)?;
    if !line.starts_with(b"RFB ") || line[7] != b'.' || line[11] != b'\n' {
        return None;
    }
    let number = |part: &[u8]| std::str::from_utf8(part).ok()?.parse::<u16>().ok();
    Some((number(&line[4..7])?, number(&line[8..11])?))
}

/// The version Ghostship answers a VNC server with: 3.8, or 3.3 for an
/// older one (RFC 6143 7.1.1).
pub fn vnc_reply(server: (u16, u16)) -> &'static [u8; 12] {
    if server >= (3, 7) {
        b"RFB 003.008\n"
    } else {
        b"RFB 003.003\n"
    }
}

/// Whether the ways a VNC server takes to sign in include none at all
/// (security type 1, RFC 6143 7.1.2): `Some(true)` lets anyone in. What it
/// sent after Ghostship's version, for `server`'s version. Ghostship then
/// hangs up without choosing one.
pub fn vnc_no_password(server: (u16, u16), sent: &[u8]) -> Option<bool> {
    if server >= (3, 7) {
        let (&count, types) = sent.split_first()?;
        let types = types.get(..usize::from(count))?;
        // None offered: the server refused, and says why.
        (count > 0).then(|| types.contains(&1))
    } else {
        let kind = u32::from_be_bytes(sent.get(..4)?.try_into().ok()?);
        (kind != 0).then_some(kind == 1)
    }
}

/// The only TCP ports the service check ever tries, with their plain
/// names: SSH, the web, and the usual ports of the apps people run.
pub const SERVICE_PORTS: [(u16, &str); 24] = [
    (22, "SSH"),
    // S3: other things a home network has, named by their usual port only
    // (a port that is open is not proof of what answers on it).
    (23, "telnet"),
    (53, "DNS"),
    (80, "web"),
    (443, "web (https)"),
    (445, "file sharing"),
    (554, "camera stream"),
    (631, "printing"),
    (1883, "MQTT"),
    (2049, "file sharing (NFS)"),
    (2283, "Immich"),
    (2375, "Docker API"),
    (3389, "remote desktop"),
    (3493, "UPS monitor"),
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
    /// The ports among `identified` that let anyone in without a password
    /// (a VNC server offering no sign-in). Sent only after `IdentifyWanted`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<u16>,
    /// The apps recognised on more ports ([`crate::apps`]), by name: also on
    /// ports that are not among `ports`. Sent only after `IdentifyWanted`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<crate::apps::PortApp>,
    /// The certificates read on [`CERT_PORTS`] (at most one for each).
    /// Sent only after `CertsWanted`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub certs: Vec<PortCert>,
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
    fn protocols_are_known_by_their_first_answer() {
        for port in PROBE_PORTS {
            assert!(is_service_port(port) && can_identify(port) && app_question(port).is_none());
        }
        assert!(!can_identify(1883), "asking MQTT means signing in");
        assert!(probe_answered(554, b"RTSP/1.0 200 OK\r\nCSeq: 1\r\n"));
        assert!(!probe_answered(554, b"HTTP/1.1 400 Bad Request\r\n"));
        let confirm = [
            3, 0, 0, 19, 14, 0xd0, 0, 0, 0x12, 0x34, 0, 2, 0, 8, 0, 2, 0, 0, 0,
        ];
        assert!(probe_answered(3389, &confirm));
        assert!(!probe_answered(3389, b"SSH-2.0-OpenSSH_9.6\r\n"));
        assert!(probe_answered(
            3493,
            b"Network UPS Tools upsd 2.8.1 - https://networkupstools.org/\n"
        ));
        assert!(probe_answered(5900, b"RFB 003.008\n"));
        assert!(!probe_answered(5900, b"RFB 3.8\n"));
        assert!(!probe_answered(22, b"RFB 003.008\n"));
        let rtsp = String::from_utf8(probe_request(554, "192.0.2.7").unwrap()).unwrap();
        assert!(rtsp.starts_with("OPTIONS rtsp://192.0.2.7:554/ RTSP/1.0\r\n"));
        assert_eq!(probe_request(5900, "x"), None, "VNC speaks first");
    }

    #[test]
    fn a_vnc_server_that_takes_no_password_is_told_apart() {
        assert_eq!(vnc_version(b"RFB 003.889\n"), Some((3, 889)));
        assert_eq!(vnc_reply((3, 889)), b"RFB 003.008\n");
        assert_eq!(vnc_reply((3, 3)), b"RFB 003.003\n");
        // 3.8: a count, then the types.
        assert_eq!(vnc_no_password((3, 8), &[2, 2, 1]), Some(true));
        assert_eq!(vnc_no_password((3, 8), &[1, 2]), Some(false));
        assert_eq!(vnc_no_password((3, 8), &[0, 0, 0, 0, 4]), None);
        assert_eq!(vnc_no_password((3, 8), &[3, 1]), None, "cut short");
        // 3.3: the one type the server chose.
        assert_eq!(vnc_no_password((3, 3), &[0, 0, 0, 1]), Some(true));
        assert_eq!(vnc_no_password((3, 3), &[0, 0, 0, 2]), Some(false));
    }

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
    fn a_certificate_is_cleaned_and_kept_only_when_it_can_be_real() {
        let cert = PortCert {
            port: 443,
            subject: "  nas.example\u{7}\u{1b}[31m.test ".into(),
            issuer: "x".repeat(500),
            not_after: 1_988_150_400,
        };
        let kept = cert.checked().unwrap();
        assert_eq!(kept.subject, "nas.example[31m.test");
        assert_eq!(kept.issuer.chars().count(), MAX_CERT_NAME);
        assert_eq!(kept.not_after, 1_988_150_400);
        // Another port, no name, an end before 1990: nothing.
        for bad in [
            PortCert {
                port: 22,
                ..cert.clone()
            },
            PortCert {
                subject: " \u{7} ".into(),
                ..cert.clone()
            },
            PortCert {
                not_after: 0,
                ..cert.clone()
            },
            PortCert {
                not_after: -5,
                ..cert.clone()
            },
        ] {
            assert_eq!(bad.checked(), None, "{bad:?}");
        }
        // "Never" written as the year 9999 is kept as the year 2200.
        let never = PortCert {
            not_after: 253_402_300_799,
            ..cert.clone()
        };
        assert_eq!(never.checked().unwrap().not_after, 7_258_118_400);
        // An older Ghostship's report has no certs; one with them reads, and an
        // unknown field in a certificate is refused.
        let old = r#"{"mac":"aa:bb:cc:dd:ee:ff","ip":"10.0.0.2","ports":[443]}"#;
        assert!(
            serde_json::from_str::<Answered>(old)
                .unwrap()
                .certs
                .is_empty()
        );
        let with = r#"{"port":443,"subject":"a","issuer":"b","not_after":1988150400}"#;
        assert!(serde_json::from_str::<PortCert>(with).is_ok());
        let extra = r#"{"port":443,"subject":"a","issuer":"b","not_after":1,"more":1}"#;
        assert!(serde_json::from_str::<PortCert>(extra).is_err());
    }

    #[test]
    fn a_docker_api_is_recognised_by_its_version_answer() {
        let docker = b"HTTP/1.1 200 OK\r\n\r\n{\"Platform\":{\"Name\":\"Docker Engine\"},\"ApiVersion\":\"1.45\"}";
        assert!(answers_as_app(2375, docker));
        assert!(!answers_as_app(2375, b"HTTP/1.1 401 Unauthorized\r\n\r\n"));
        let request = app_request("192.168.1.9", 2375).unwrap();
        assert!(request.starts_with("GET /version HTTP/1.1\r\n"));
    }

    #[test]
    fn the_certificate_ports_are_service_ports() {
        assert!(CERT_PORTS.iter().all(|port| is_service_port(*port)));
    }

    #[test]
    fn the_port_list_is_fixed() {
        let ports: Vec<u16> = SERVICE_PORTS.iter().map(|(p, _)| *p).collect();
        assert_eq!(
            ports,
            vec![
                22, 23, 53, 80, 443, 445, 554, 631, 1883, 2049, 2283, 2375, 3389, 3493, 5055, 5900,
                7878, 8080, 8096, 8443, 8686, 8989, 9696, 32400
            ]
        );
        assert!(is_service_port(8096) && is_service_port(23) && !is_service_port(21));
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
