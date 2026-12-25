//! Services that aren't the web, each named by its own protocol's harmless
//! first step: what it says when connected to, or its answer to one question
//! about its version or abilities.
//!
//! Never a sign-in, not even an anonymous one, and nothing that changes or
//! fetches anything. So these are left out: MQTT, Kerberos, SNMP, iSCSI,
//! Bacula, IKE and OpenVPN (asking already starts a sign-in or a session),
//! DHCP and TFTP, printers' LPD, and every industrial-control protocol
//! (Modbus, S7, BACnet, DNP3, EtherNet/IP, OPC UA, EPICS), where even a
//! question can upset a device.
//!
//! libvirt is asked only which sign-ins it takes, and a Docker Swarm manager
//! nothing: it is known by the certificate it shows.
//!
//! MySQL and MariaDB (3306) are left out too, though they greet first: a
//! server counts every visitor that hangs up before signing in, per host, and
//! the count never ages. At `max_connect_errors` (100) it refuses that host
//! for good, real apps on it included. Seen on MariaDB 13.1 on 2026-12-21.
//!
//! # Source
//!
//! The ports, and the first messages for AMQP, Cassandra, Kafka, MongoDB, SQL
//! Server, NFS, SMB, ZeroMQ, Zabbix, LLMNR and Apple's, and the words in a
//! swarm's certificate, follow Scanopy's
//! `backend/src/daemon/utils/app_probe` (see [`super`] for its version and
//! licence; the credit is in THIRD-PARTY-NOTICES.md). Changes: written out as
//! bytes, no codec crates; LDAP is asked about itself without the anonymous
//! bind Scanopy sends; SMB stops after the version step, before the session;
//! Oracle's listener gets its own `PING`; and a few answers also name the
//! software.

/// The most of an answer read.
pub const MAX_READ: usize = 4096;

/// The ports asked, with the names each can give.
const ASKS: &[(u16, &[&str])] = &[
    (21, &["FTP server", "FileZilla Server"]),
    (23, &["Telnet"]),
    (53, &["DNS server", "Unbound DNS"]),
    (111, &["RPC portmapper"]),
    (123, &["NTP server"]),
    (389, &["LDAP server", "OpenLDAP", "Active Directory"]),
    (445, &["File server (SMB)"]),
    (1433, &["Microsoft SQL Server"]),
    (1521, &["Oracle Database"]),
    (2049, &["File server (NFS)"]),
    (2377, &["Docker Swarm"]),
    (4505, &["Salt master"]),
    (4506, &["Salt master"]),
    (5060, &["SIP server", "Asterisk"]),
    (5355, &["LLMNR"]),
    (5432, &["PostgreSQL"]),
    (5672, &["AMQP broker", "RabbitMQ"]),
    (6379, &["Redis"]),
    (6556, &["Checkmk agent"]),
    (9042, &["Apache Cassandra"]),
    (9092, &["Apache Kafka"]),
    (10050, &["Zabbix agent"]),
    (16509, &["libvirt"]),
    (27017, &["MongoDB"]),
    (45876, &["Beszel agent"]),
    (62078, &["Apple mobile device"]),
];

/// Every port asked and each name it can give.
pub(super) fn every() -> impl Iterator<Item = (&'static str, u16)> {
    ASKS.iter()
        .flat_map(|(port, names)| names.iter().map(move |name| (*name, *port)))
}

/// Whether this port is asked its protocol's question instead of a web one.
pub fn is_asked(port: u16) -> bool {
    ASKS.iter().any(|(known, _)| *known == port)
}

/// Whether it is asked over UDP: only the time.
pub fn over_udp(port: u16) -> bool {
    port == 123
}

/// Whether it is known by the certificate it shows, not by an answer: a
/// swarm's manager names itself there. Nothing is sent after the TLS hello,
/// and [`recognise`] gets the certificate's organisational unit.
pub fn by_certificate(port: u16) -> bool {
    port == 2377
}

/// Sent with a question and repeated in its answer, so another stream isn't
/// taken for one.
const MARK: [u8; 4] = [0x42, 0x6f, 0x74, 0x73];

/// ONC RPC's NULL call (RFC 5531): "is this program here?", no credentials.
fn rpc_null(program: u32, version: u32) -> Vec<u8> {
    let mut call = 0x8000_0028u32.to_be_bytes().to_vec();
    call.extend_from_slice(&MARK);
    for word in [0, 2, program, version, 0, 0, 0, 0, 0] {
        call.extend_from_slice(&u32::to_be_bytes(word));
    }
    call
}

/// An SMB2 NEGOTIATE for versions 2.0.2 and 2.1 (MS-SMB2 2.2.3).
fn smb_negotiate() -> Vec<u8> {
    let mut message = vec![0u8; 104];
    message[3] = 104;
    message[4..8].copy_from_slice(b"\xfeSMB");
    message[8] = 64;
    message[18] = 1; // one credit
    message[68] = 36;
    message[70] = 2; // two versions
    message[72] = 1; // signing understood
    message.extend_from_slice(&[0x02, 0x02, 0x10, 0x02]);
    message
}

/// MongoDB's `hello`, which it answers before any sign-in.
fn mongo_hello() -> Vec<u8> {
    let mut message = 58i32.to_le_bytes().to_vec();
    message.extend_from_slice(&MARK);
    message.extend_from_slice(&[0; 4]);
    message.extend_from_slice(&2004i32.to_le_bytes());
    message.extend_from_slice(&[0; 4]);
    message.extend_from_slice(b"admin.$cmd\0");
    message.extend_from_slice(&[0; 4]);
    message.extend_from_slice(&(-1i32).to_le_bytes());
    message.extend_from_slice(b"\x10\0\0\0\x10hello\0\x01\0\0\0\0");
    let length = i32::try_from(message.len()).unwrap_or_default();
    message[..4].copy_from_slice(&length.to_le_bytes());
    message
}

/// Oracle's listener: `PING`, as `tnsping` sends it. Asks for no database.
fn oracle_ping() -> Vec<u8> {
    let ask = b"(CONNECT_DATA=(COMMAND=PING))";
    let mut message = vec![0u8; 58];
    message[4] = 1; // connect
    // Version, the oldest it accepts, sizes, and where the text is.
    message[8..12].copy_from_slice(&[0x01, 0x36, 0x01, 0x2c]);
    message[14..22].copy_from_slice(&[0x08, 0x00, 0x7f, 0xff, 0x4f, 0x98, 0x00, 0x00]);
    message[22..24].copy_from_slice(&[0x00, 0x01]);
    message[25] = u8::try_from(ask.len()).unwrap_or_default();
    message[27] = 58;
    message[33] = 1;
    message.extend_from_slice(ask);
    message[1] = u8::try_from(message.len()).unwrap_or_default();
    message
}

/// An LDAP search for the directory's description of itself (the root DSE,
/// RFC 4512 5.1), without a bind: two attributes that say which server it is.
fn ldap_about() -> Vec<u8> {
    let mut search = b"\x04\0\x0a\x01\0\x0a\x01\0\x02\x01\x01\x02\x01\x03\x01\x01\0".to_vec();
    search.extend_from_slice(b"\x87\x0bobjectClass");
    search.extend_from_slice(b"\x30\x24\x04\x0bobjectClass\x04\x15supportedCapabilities");
    let length = u8::try_from(search.len()).unwrap_or_default();
    let mut message = vec![0x30, length + 5, 0x02, 0x01, 0x01, 0x63, length];
    message.extend_from_slice(&search);
    message
}

/// LLMNR's question (RFC 4795) over TCP, to this one device: the name of its
/// own address, the only one it is sure to answer for.
fn llmnr_own_name(host: &str) -> Vec<u8> {
    let mut message = vec![MARK[0], MARK[1], 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in host.rsplit('.').chain(["in-addr", "arpa"]) {
        message.push(u8::try_from(label.len()).unwrap_or_default());
        message.extend_from_slice(label.as_bytes());
    }
    message.extend_from_slice(&[0, 0, 12, 0, 1]);
    let length = u16::try_from(message.len()).unwrap_or_default();
    [&length.to_be_bytes(), &message[..]].concat()
}

/// libvirt's "which sign-ins do you take?" (`AUTH_LIST`), its first call,
/// before any of them starts and before anything is opened.
fn libvirt_sign_ins() -> Vec<u8> {
    let mut call = 28u32.to_be_bytes().to_vec();
    for word in [0x2000_8086, 1, 66, 0] {
        call.extend_from_slice(&u32::to_be_bytes(word));
    }
    call.extend_from_slice(&MARK);
    call.extend_from_slice(&[0; 4]);
    call
}

/// Apple's "what are you?" (`QueryType`), which needs no pairing.
fn apple_query() -> Vec<u8> {
    let ask = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" ",
        "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
        "<plist version=\"1.0\"><dict><key>Label</key><string>check</string>",
        "<key>Request</key><string>QueryType</string></dict></plist>\n"
    );
    let length = u32::try_from(ask.len()).unwrap_or_default();
    [&length.to_be_bytes(), ask.as_bytes()].concat()
}

/// What is sent first, if anything: `None` where the server speaks first.
/// `host`: the device's IPv4 address, for SIP and LLMNR.
pub fn first(port: u16, host: &str) -> Option<Vec<u8>> {
    Some(match port {
        // Which version it runs (`version.bind`), over TCP.
        53 => [
            &[0, 30, MARK[0], MARK[1], 0, 0, 0, 1, 0, 0, 0, 0, 0, 0][..],
            b"\x07version\x04bind\0\0\x10\0\x03",
        ]
        .concat(),
        111 => rpc_null(100_000, 2),
        // The time (RFC 5905): a client's question, all else empty.
        123 => {
            let mut ask = vec![0u8; 48];
            ask[0] = 0x23;
            ask[40..44].copy_from_slice(&MARK);
            ask
        }
        389 => ldap_about(),
        445 => smb_negotiate(),
        // TDS PRELOGIN, with an empty version.
        1433 => b"\x12\x01\0\x14\0\0\0\0\0\0\x06\0\x06\xff\0\0\0\0\0\0".to_vec(),
        1521 => oracle_ping(),
        2049 => rpc_null(100_003, 3),
        // ZeroMQ's greeting, version 3.1.
        4505 | 4506 => {
            let mut greeting = b"\xff\0\0\0\0\0\0\0\x01\x7f\x03\x01NULL".to_vec();
            greeting.resize(64, 0);
            greeting
        }
        5060 => [
            "OPTIONS sip:",
            host,
            " SIP/2.0\r\nVia: SIP/2.0/TCP check.invalid;branch=z9hG4bKcheck\r\n",
            "Max-Forwards: 1\r\nFrom: <sip:check@check.invalid>;tag=check\r\nTo: <sip:",
            host,
            ">\r\nCall-ID: check@check.invalid\r\nCSeq: 1 OPTIONS\r\nContent-Length: 0\r\n\r\n",
        ]
        .concat()
        .into_bytes(),
        5355 => llmnr_own_name(host),
        // Whether it takes TLS (SSLRequest).
        5432 => vec![0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f],
        5672 => b"AMQP\0\0\x09\x01".to_vec(),
        6379 => b"PING\r\n".to_vec(),
        // CQL's OPTIONS, protocol version 4.
        9042 => vec![4, 0, 0, 0x2a, 5, 0, 0, 0, 0],
        // Which requests it takes (ApiVersions).
        9092 => [&[0, 0, 0, 10, 0, 18, 0, 0][..], &MARK, &[0xff, 0xff]].concat(),
        10050 => b"ZBXD\x01\x0a\0\0\0\0\0\0\0agent.ping".to_vec(),
        16509 => libvirt_sign_ins(),
        27017 => mongo_hello(),
        62078 => apple_query(),
        _ => return None,
    })
}

/// The name an answer gives, once enough of it is here; always one of the
/// port's own in [`ASKS`].
pub fn recognise(port: u16, answer: &[u8]) -> Option<&'static str> {
    let answer = &answer[..answer.len().min(MAX_READ)];
    let has = |text: &[u8]| {
        answer
            .windows(text.len())
            .any(|w| w.eq_ignore_ascii_case(text))
    };
    let at = |from: usize, bytes: &[u8]| answer.get(from..from + bytes.len()) == Some(bytes);
    let name = |fits: bool, name: &'static str| fits.then_some(name);
    let either =
        |fits: bool, named: bool, software, any| fits.then_some(if named { software } else { any });
    match port {
        21 => either(
            (at(0, b"220 ") || at(0, b"220-")) && has(b"\n"),
            has(b"FileZilla Server"),
            "FileZilla Server",
            "FTP server",
        ),
        // It negotiates options first: IAC, then WILL, WON'T, DO or DON'T.
        23 => name(
            answer.first() == Some(&255) && matches!(answer.get(1), Some(251..=254)),
            "Telnet",
        ),
        // Even "I won't say" is a DNS answer.
        53 => either(
            whole(answer, 0) && at(2, &MARK[..2]) && answer.get(4).is_some_and(|b| b & 0x80 != 0),
            has(b"unbound"),
            "Unbound DNS",
            "DNS server",
        ),
        111 | 2049 => name(
            at(4, &MARK) && at(8, &[0, 0, 0, 1]),
            if port == 111 {
                "RPC portmapper"
            } else {
                "File server (NFS)"
            },
        ),
        123 => name(
            answer.len() >= 48 && answer[0] & 7 == 4 && at(24, &MARK),
            "NTP server",
        ),
        389 => {
            let (inside, length) = ber(answer)?;
            let fits = answer.len() >= inside + length
                && at(inside, &[0x02, 0x01, 0x01])
                && matches!(answer.get(inside + 3), Some(0x64 | 0x65));
            // The capability every Active Directory server lists (MS-ADTS
            // 3.1.1.3.4.3).
            if fits && has(b"1.2.840.113556.1.4.800") {
                return Some("Active Directory");
            }
            either(fits, has(b"OpenLDAProotDSE"), "OpenLDAP", "LDAP server")
        }
        445 => name(at(4, b"\xfeSMB") || at(4, b"\xffSMB"), "File server (SMB)"),
        1433 => name(
            at(0, &[4, 1]) && answer.len() > 8 && whole_from(answer, 2, 0),
            "Microsoft SQL Server",
        ),
        // Accept, refuse, redirect or "send that again".
        1521 => name(
            answer.len() >= 8 && whole_from(answer, 0, 0) && matches!(answer[4], 2 | 4 | 5 | 11),
            "Oracle Database",
        ),
        4505 | 4506 => name(
            answer.len() >= 32
                && answer[0] == 0xff
                && answer[9] == 0x7f
                && answer[10] == 3
                && (at(12, b"NULL\0") || at(12, b"CURVE\0") || at(12, b"PLAIN\0")),
            "Salt master",
        ),
        5060 => either(
            at(0, b"SIP/2.0 ") && has(b"\r\n\r\n"),
            has(b"Asterisk"),
            "Asterisk",
            "SIP server",
        ),
        2377 => name(
            matches!(answer, b"swarm-manager" | b"swarm-worker"),
            "Docker Swarm",
        ),
        5355 => name(
            whole(answer, 0) && at(2, &MARK[..2]) && answer.get(4).is_some_and(|b| b & 0x80 != 0),
            "LLMNR",
        ),
        5432 => name(matches!(answer, b"S" | b"N"), "PostgreSQL"),
        // connection.start, or its own version of the header.
        5672 => either(
            at(0, b"AMQP") || (at(0, &[1, 0, 0]) && at(7, &[0, 10, 0, 10])),
            has(b"RabbitMQ"),
            "RabbitMQ",
            "AMQP broker",
        ),
        6379 => name(
            at(0, b"+PONG\r\n") || at(0, b"-NOAUTH ") || at(0, b"-DENIED Redis"),
            "Redis",
        ),
        6556 => name(at(0, b"<<<check_mk>>>"), "Checkmk agent"),
        9042 => name(
            answer.first().is_some_and(|b| b & 0x80 != 0)
                && at(2, &[0, 0x2a])
                && matches!(answer.get(4), Some(0 | 6)),
            "Apache Cassandra",
        ),
        9092 => name(at(4, &MARK) && at(0, &[0, 0]), "Apache Kafka"),
        10050 => name(at(0, b"ZBXD"), "Zabbix agent"),
        // The same call, answered.
        16509 => name(
            at(4, &0x2000_8086u32.to_be_bytes())
                && at(12, &[0, 0, 0, 66, 0, 0, 0, 1])
                && at(20, &MARK),
            "libvirt",
        ),
        27017 => name(at(8, &MARK) && at(12, &[1, 0, 0, 0]), "MongoDB"),
        45876 => name(at(0, b"SSH-2.0-beszel"), "Beszel agent"),
        62078 => name(has(b"com.apple.mobile.lockdown"), "Apple mobile device"),
        _ => None,
    }
}

/// Whether all of a message is here whose two-byte length at `at` counts what
/// follows it.
fn whole(answer: &[u8], at: usize) -> bool {
    whole_from(answer, at, at + 2)
}

/// The same for a length that counts from `from`.
fn whole_from(answer: &[u8], at: usize, from: usize) -> bool {
    answer.get(at..at + 2).is_some_and(|b| {
        let length = usize::from(u16::from_be_bytes([b[0], b[1]]));
        length > 0 && answer.len() >= from + length
    })
}

/// Where a BER sequence's contents start and how long they are.
fn ber(answer: &[u8]) -> Option<(usize, usize)> {
    if answer.first() != Some(&0x30) {
        return None;
    }
    match *answer.get(1)? {
        short @ 0..=0x7f => Some((2, usize::from(short))),
        long @ 0x81..=0x84 => {
            let end = 2 + usize::from(long & 0x7f);
            let length = answer.get(2..end)?;
            let length = length.iter().fold(0, |sum, b| sum << 8 | usize::from(*b));
            Some((end, length))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn no_printer_control_system_sign_in_or_mysql_port_is_asked() {
        for port in [
            102, 502, 515, 1883, 3306, 4840, 5064, 8883, 9100, 20000, 44818, 47808,
        ] {
            assert!(!super::super::ports().contains(&port), "{port}");
            assert_eq!(first(port, "192.0.2.1"), None);
        }
    }

    #[test]
    fn every_length_in_a_question_is_right() {
        let be = |bytes: &[u8]| bytes.iter().fold(0, |sum, b| sum << 8 | usize::from(*b));
        let sent = |port| first(port, "192.0.2.1").unwrap();
        assert_eq!(be(&sent(53)[..2]) + 2, sent(53).len());
        assert_eq!(be(&sent(111)[2..4]) + 4, sent(111).len());
        let ldap = sent(389);
        assert_eq!(ber(&ldap).unwrap().1 + 2, ldap.len());
        assert_eq!(usize::from(ldap[6]) + 7, ldap.len());
        assert_eq!(be(&sent(445)[1..4]) + 4, sent(445).len());
        assert_eq!(be(&sent(1433)[2..4]), sent(1433).len());
        assert_eq!(be(&sent(1521)[..2]), sent(1521).len());
        assert_eq!(be(&sent(9092)[..4]) + 4, sent(9092).len());
        assert_eq!(be(&sent(5355)[..2]) + 2, sent(5355).len());
        let own_name: &[u8] = b"\x011\x012\x010\x03192\x07in-addr\x04arpa";
        assert!(sent(5355).windows(own_name.len()).any(|w| w == own_name));
        assert_eq!(be(&sent(16509)[..4]), sent(16509).len());
        assert_eq!(usize::from(sent(27017)[0]), sent(27017).len());
        assert_eq!(be(&sent(62078)[..4]) + 4, sent(62078).len());
        assert_eq!(sent(4505).len(), 64);
        // These speak first.
        for port in [21, 23, 2377, 6556, 45876] {
            assert_eq!(first(port, "192.0.2.1"), None, "{port}");
        }
    }

    #[test]
    fn a_first_answer_names_its_service() {
        let same = |port, answer: &[u8], name| assert_eq!(recognise(port, answer), name, "{port}");
        same(21, b"220 (vsFTPd 3.0.5)\r\n", Some("FTP server"));
        same(
            21,
            b"220-FileZilla Server 1.8\r\n",
            Some("FileZilla Server"),
        );
        same(21, b"SSH-2.0-OpenSSH_9.6\r\n", None);
        same(23, &[255, 253, 1], Some("Telnet"));
        same(5432, b"N", Some("PostgreSQL"));
        same(5432, b"Not me", None);
        same(6379, b"-NOAUTH Authentication required.\r\n", Some("Redis"));
        same(6379, b"HTTP/1.1 400 Bad Request\r\n", None);
        same(45876, b"SSH-2.0-beszel_0.18.8\r\n", Some("Beszel agent"));
        same(45876, b"SSH-2.0-OpenSSH_9.6\r\n", None);
        same(
            6556,
            b"<<<check_mk>>>\nVersion: 2.3\n",
            Some("Checkmk agent"),
        );
        same(
            9042,
            &[0x84, 0, 0, 0x2a, 6, 0, 0, 0, 0],
            Some("Apache Cassandra"),
        );
        // Another stream's answer.
        same(9042, &[0x84, 0, 0, 0x2b, 6, 0, 0, 0, 0], None);
        same(
            389,
            &[0x30, 0x0c, 2, 1, 1, 0x65, 7, 10, 1, 1, 4, 0, 4, 0],
            Some("LDAP server"),
        );
        // Only half of it is here yet.
        same(389, &[0x30, 0x0c, 2, 1, 1, 0x64], None);
        same(1521, &[0, 9, 0, 0, 4, 0, 0, 0, 0], Some("Oracle Database"));
        // As a swarm's manager and a libvirt 11 sent them.
        same(2377, b"swarm-manager", Some("Docker Swarm"));
        same(2377, b"Example Ltd", None);
        same(
            16509,
            b"\0\0\0\x24\x20\0\x80\x86\0\0\0\x01\0\0\0\x42\0\0\0\x01Bots\0\0\0\0\0\0\0\x01\0\0\0\x01",
            Some("libvirt"),
        );
        same(5355, b"\0\x0cBo\x80\0\0\x01\0\0\0\0\0\0", Some("LLMNR"));
        same(5355, b"\0\x0cXx\x80\0\0\x01\0\0\0\0\0\0", None);
        same(8080, b"220 hello\r\n", None);
        for (port, _) in ASKS {
            same(*port, b"", None);
            same(*port, b"HTTP/1.1 400 Bad Request\r\n\r\n", None);
        }
    }
}
