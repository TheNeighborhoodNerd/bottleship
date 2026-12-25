//! The service check (step 52, f152): with `services` in the host's own
//! `GHOSTSHIP_ALLOW` (Bottleship can't turn it on), and `devices` and
//! `GHOSTSHIP_SUBNET`, once a day Ghostship tries a fixed list of TCP ports
//! ([`SERVICE_PORTS`]) on the devices in its own neighbour table inside that
//! subnet: connect only, nothing sent. Never a range, never another port.
//! The result is kept here and sent only when Bottleship asks.
//!
//! On port 22 alone it also reads what the server says first, still sending
//! nothing: SSH servers open with an identification line (RFC 4253 4.2,
//! like `SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5`), which names the
//! software and often the system. Only that line is kept
//! ([`ghostship_proto::services::ssh_greeting`]), and it goes to Bottleship
//! only after `GreetingsWanted`. Unlike Scanopy's SSH probe, a server that
//! closes at once is not tried again, so a busy server is asked once a day.
//!
//! With the host's own `identify` word too (off unless the host adds it),
//! each open app port in [`APP_QUESTIONS`] is asked one plain GET for a fixed
//! path, and the answer is matched against that app's text here: only "this
//! port answered as its app" goes to Bottleship (after `IdentifyWanted`),
//! never the answer. Scanopy asks every web port many paths; this asks one
//! question per known app port, once a day, over plain HTTP only.
//!
//! # Source
//!
//! Reading what an SSH server says first (its identification line) follows
//! Scanopy's SSH probe; the first step asked of camera, remote desktop, UPS
//! monitor and VNC ports, and the VNC sign-in ways read, follow its client
//! probes and VNC probe.
//! Scanopy: <https://github.com/scanopy/scanopy>, 0.20.5, read at commit
//! `0b6e79d`; copyright (C) 2025 mayanayza (as its LICENSE.md names it); GNU
//! Affero General Public License v3, AGPL-3.0-only (its `backend/Cargo.toml`
//! says "AGPL-3.0-only OR LicenseRef-Scanopy-Commercial"; the commercial
//! licence is a separate one we do not use). The licence text is
//! `licenses/AGPL-3.0-scanopy.txt`; the credit is in THIRD-PARTY-NOTICES.md.
//! Changes from Scanopy: only the identification line is kept, never a banner
//! before it; one try, not Scanopy's retries (a server that closes at once is
//! not tried again, so a busy server is asked once a day).

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ghostship_proto::Neighbour;
use ghostship_proto::services::{
    Answered, CERT_PORTS, MAX_ANSWER, MAX_CHECKED, MAX_GREETING, PROBE_PORTS, PortCert,
    SERVICE_PORTS, ServicesReport, answers_as_app, app_request, probe_answered, probe_request,
    ssh_greeting, vnc_no_password, vnc_reply, vnc_version,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// First check this long after start, then once a day.
const FIRST_SECONDS: u64 = 600;
const EVERY_SECONDS: u64 = 24 * 60 * 60;
/// Each try's limit, how many may be open at once, how many start a second,
/// and the whole run's limit.
const TRY_MILLIS: u64 = 1000;
const AT_ONCE: usize = 20;
const PER_SECOND: u64 = 20;
const RUN_SECONDS: u64 = 600;
/// How long to wait for an SSH server's first line once connected.
const GREETING_MILLIS: u64 = 2000;
/// How long an app port has to answer its one question.
const ANSWER_MILLIS: u64 = 3000;

/// The last run: when, and what answered.
static LAST: Mutex<Option<(i64, Vec<Answered>)>> = Mutex::new(None);

/// Whether the host and the pairing still allow the check now (`devices`
/// can be taken away from Bottleship, so it is asked every time).
pub fn allowed_now(settings: &crate::config::Settings) -> bool {
    settings.allows("services")
        && !settings.subnets.is_empty()
        && crate::config::Paired::load(&settings.state_file())
            .is_some_and(|paired| paired.allowed(settings).iter().any(|w| w == "devices"))
}

fn in_subnet(ip: Ipv4Addr, (network, prefix): (Ipv4Addr, u8)) -> bool {
    let mask = u32::MAX << (32 - u32::from(prefix));
    u32::from(ip) & mask == u32::from(network)
}

/// The devices to check: neighbours inside the subnet, each once, at most
/// [`MAX_CHECKED`].
pub fn targets(neighbours: &[Neighbour], subnets: &[(Ipv4Addr, u8)]) -> Vec<(String, Ipv4Addr)> {
    let mut out: Vec<(String, Ipv4Addr)> = Vec::new();
    for neighbour in neighbours {
        let Ok(ip) = neighbour.ip.parse::<Ipv4Addr>() else {
            continue;
        };
        if !subnets.iter().any(|subnet| in_subnet(ip, *subnet))
            || out.iter().any(|(_, seen)| *seen == ip)
        {
            continue;
        }
        out.push((neighbour.mac.clone(), ip));
        if out.len() >= MAX_CHECKED {
            break;
        }
    }
    out
}

/// The first line an SSH server sends, read until a line end, at most
/// [`MAX_GREETING`] bytes, within [`GREETING_MILLIS`].
async fn read_greeting(stream: &mut tokio::net::TcpStream) -> Option<String> {
    let mut bytes = Vec::with_capacity(MAX_GREETING);
    let reading = async {
        let mut chunk = [0u8; MAX_GREETING];
        while bytes.len() < MAX_GREETING && !bytes.contains(&b'\n') {
            let room = MAX_GREETING - bytes.len();
            match stream.read(&mut chunk[..room]).await {
                Ok(0) | Err(_) => break,
                Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_millis(GREETING_MILLIS), reading).await;
    ssh_greeting(&bytes)
}

/// Asks an open app port its one question ([`app_request`]) and reads at
/// most [`MAX_ANSWER`] bytes within [`ANSWER_MILLIS`]: whether it answered as
/// its app. Nothing of the answer is kept.
async fn answers_as(stream: &mut tokio::net::TcpStream, ip: Ipv4Addr, port: u16) -> bool {
    let Some(request) = app_request(&ip.to_string(), port) else {
        return false;
    };
    let asking = async {
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut answer = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        while answer.len() < MAX_ANSWER {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => answer.extend_from_slice(&chunk[..n.min(MAX_ANSWER - answer.len())]),
            }
            if answers_as_app(port, &answer) {
                return Some(true);
            }
        }
        Some(answers_as_app(port, &answer))
    };
    tokio::time::timeout(Duration::from_millis(ANSWER_MILLIS), asking)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// Identifies a [`PROBE_PORTS`] port by its protocol's first step (S3):
/// `None` when it didn't answer as one, else whether it lets anyone in
/// without a password (only a VNC server can say so). Nothing is kept of
/// the answer, and no sign-in is ever chosen.
async fn probe(stream: &mut tokio::net::TcpStream, ip: Ipv4Addr, port: u16) -> Option<bool> {
    let asking = async {
        if let Some(request) = probe_request(port, &ip.to_string()) {
            stream.write_all(&request).await.ok()?;
        }
        let first = read_some(stream, 512).await;
        if !probe_answered(port, &first) {
            return None;
        }
        if port != 5900 {
            return Some(false);
        }
        // VNC: say which version Ghostship speaks, and read the ways the
        // server takes to sign in. Then hang up.
        let server = vnc_version(&first)?;
        stream.write_all(vnc_reply(server)).await.ok()?;
        let sent = read_some(stream, 64).await;
        Some(vnc_no_password(server, &sent).unwrap_or(false))
    };
    tokio::time::timeout(Duration::from_millis(ANSWER_MILLIS), asking)
        .await
        .ok()
        .flatten()
}

/// What arrives in one read, at most `most` bytes (enough for every first
/// answer probed).
async fn read_some(stream: &mut tokio::net::TcpStream, most: usize) -> Vec<u8> {
    let mut answer = vec![0u8; most];
    match stream.read(&mut answer).await {
        Ok(read) => answer.truncate(read),
        Err(_) => answer.clear(),
    }
    answer
}

/// One run: every listed port on every target, paced, within the limit.
/// `identify`: also ask open app ports their one question.
pub async fn run(targets: Vec<(String, Ipv4Addr)>, identify: bool) -> Vec<Answered> {
    let found: Arc<Mutex<Vec<(usize, u16)>>> = Arc::default();
    let greetings: Arc<Mutex<Vec<(usize, String)>>> = Arc::default();
    let identified: Arc<Mutex<Vec<(usize, u16)>>> = Arc::default();
    let open: Arc<Mutex<Vec<(usize, u16)>>> = Arc::default();
    let certs: Arc<Mutex<Vec<(usize, PortCert)>>> = Arc::default();
    let places = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    let pause = Duration::from_millis(1000 / PER_SECOND);
    let work = async {
        let mut tries = tokio::task::JoinSet::new();
        for (index, (_, ip)) in targets.iter().enumerate() {
            for (port, _) in SERVICE_PORTS {
                let Ok(place) = Arc::clone(&places).acquire_owned().await else {
                    return;
                };
                let (found, greetings, identified, open, certs, ip) = (
                    Arc::clone(&found),
                    Arc::clone(&greetings),
                    Arc::clone(&identified),
                    Arc::clone(&open),
                    Arc::clone(&certs),
                    *ip,
                );
                tries.spawn(async move {
                    let _place = place;
                    let tried = tokio::time::timeout(
                        Duration::from_millis(TRY_MILLIS),
                        tokio::net::TcpStream::connect((ip, port)),
                    )
                    .await;
                    let Ok(Ok(mut stream)) = tried else {
                        return;
                    };
                    if let Ok(mut found) = found.lock() {
                        found.push((index, port));
                    }
                    if port == 22
                        && let Some(line) = read_greeting(&mut stream).await
                        && let Ok(mut greetings) = greetings.lock()
                    {
                        greetings.push((index, line));
                    }
                    if identify && PROBE_PORTS.contains(&port) {
                        if let Some(no_password) = probe(&mut stream, ip, port).await {
                            if let Ok(mut identified) = identified.lock() {
                                identified.push((index, port));
                            }
                            if no_password && let Ok(mut open) = open.lock() {
                                open.push((index, port));
                            }
                        }
                    } else if identify
                        && answers_as(&mut stream, ip, port).await
                        && let Ok(mut identified) = identified.lock()
                    {
                        identified.push((index, port));
                    }
                    // The https ports: one more step on the same connection,
                    // the certificate (S1). Last, since it uses the stream up.
                    if CERT_PORTS.contains(&port)
                        && let Some(cert) = crate::certs::read(stream, ip, port).await
                        && let Ok(mut certs) = certs.lock()
                    {
                        certs.push((index, cert));
                    }
                });
                tokio::time::sleep(pause).await;
            }
        }
        while tries.join_next().await.is_some() {}
    };
    let _ = tokio::time::timeout(Duration::from_secs(RUN_SECONDS), work).await;
    let found = found.lock().map(|f| f.clone()).unwrap_or_default();
    let greetings = greetings.lock().map(|g| g.clone()).unwrap_or_default();
    let identified = identified.lock().map(|i| i.clone()).unwrap_or_default();
    let open = open.lock().map(|o| o.clone()).unwrap_or_default();
    let certs = certs.lock().map(|c| c.clone()).unwrap_or_default();
    targets
        .iter()
        .enumerate()
        .filter_map(|(index, (mac, ip))| {
            let mut ports: Vec<u16> = found
                .iter()
                .filter(|(at, _)| *at == index)
                .map(|(_, port)| *port)
                .collect();
            ports.sort_unstable();
            ports.dedup();
            let ssh = greetings
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, line)| line.clone());
            let mut apps: Vec<u16> = identified
                .iter()
                .filter(|(at, port)| *at == index && ports.contains(port))
                .map(|(_, port)| *port)
                .collect();
            apps.sort_unstable();
            apps.dedup();
            let mut no_password: Vec<u16> = open
                .iter()
                .filter(|(at, port)| *at == index && apps.contains(port))
                .map(|(_, port)| *port)
                .collect();
            no_password.dedup();
            let mut own_certs: Vec<PortCert> = certs
                .iter()
                .filter(|(at, cert)| *at == index && ports.contains(&cert.port))
                .map(|(_, cert)| cert.clone())
                .collect();
            own_certs.sort_by_key(|cert| cert.port);
            own_certs.dedup_by_key(|cert| cert.port);
            (!ports.is_empty()).then(|| Answered {
                mac: mac.clone(),
                ip: ip.to_string(),
                ports,
                ssh,
                identified: apps,
                open: no_password,
                certs: own_certs,
            })
        })
        .collect()
}

/// Runs for as long as Ghostship does, apart from its connection (like the
/// sweep): a dropped link can't set the pace.
pub async fn keep_checking(settings: crate::config::Settings) {
    if !settings.allows("services") {
        return;
    }
    let mut every = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(FIRST_SECONDS),
        Duration::from_secs(EVERY_SECONDS),
    );
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        if !allowed_now(&settings) {
            continue;
        }
        check(&settings, &crate::neighbours::read(&settings.proc_dir)).await;
    }
}

/// One check of the neighbours inside the subnet, kept as the last run. Also
/// a full scan's last step (P3 Scan).
pub async fn check(settings: &crate::config::Settings, neighbours: &[Neighbour]) {
    let found = run(
        targets(neighbours, &settings.subnets),
        settings.allows("identify"),
    )
    .await;
    if let Ok(mut last) = LAST.lock() {
        *last = Some((crate::link::now(), found));
    }
}

/// Drops the SSH lines unless Bottleship reads them.
fn keep_greetings(found: &mut [Answered], wanted: bool) {
    if !wanted {
        for answered in found {
            answered.ssh = None;
        }
    }
}

/// Drops which ports answered as their app unless Bottleship reads them and
/// the host still allows `identify`.
fn keep_identified(found: &mut [Answered], wanted: bool) {
    if !wanted {
        for answered in found {
            answered.identified.clear();
            answered.open.clear();
        }
    }
}

/// Drops the certificates unless Bottleship reads them.
fn keep_certs(found: &mut [Answered], wanted: bool) {
    if !wanted {
        for answered in found {
            answered.certs.clear();
        }
    }
}

/// The answer to an ask: the last run, if any. SSH lines only when
/// Bottleship said it reads them; identified app ports only when it said so
/// and the host allows `identify`; certificates only when it said it reads
/// them.
pub fn report(
    id: u64,
    now: i64,
    greetings_wanted: bool,
    identify_wanted: bool,
    certs_wanted: bool,
) -> ServicesReport {
    let last = LAST.lock().ok().and_then(|last| last.clone());
    let (checked_at, mut found) = last.unwrap_or_default();
    keep_greetings(&mut found, greetings_wanted);
    keep_identified(&mut found, identify_wanted);
    keep_certs(&mut found, certs_wanted);
    ServicesReport {
        id,
        at: now,
        checked_at,
        found,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn neighbour(mac: &str, ip: &str) -> Neighbour {
        Neighbour {
            mac: mac.into(),
            ip: ip.into(),
            ..Neighbour::default()
        }
    }

    #[test]
    fn only_devices_inside_the_subnet_are_checked_once() {
        let subnet = (Ipv4Addr::new(192, 168, 1, 0), 24);
        let list = vec![
            neighbour("02:00:00:00:00:01", "192.168.1.10"),
            neighbour("02:00:00:00:00:02", "192.168.1.10"),
            neighbour("02:00:00:00:00:03", "192.168.2.10"),
            neighbour("02:00:00:00:00:04", "192.168.104.1"),
            neighbour("02:00:00:00:00:05", "nonsense"),
        ];
        assert_eq!(
            targets(&list, &[subnet]),
            vec![(
                "02:00:00:00:00:01".to_string(),
                Ipv4Addr::new(192, 168, 1, 10)
            )]
        );
    }

    #[test]
    fn at_most_256_devices() {
        let subnet = (Ipv4Addr::new(192, 168, 112, 0), 22);
        let list: Vec<Neighbour> = (0..1000u32)
            .map(|n| {
                neighbour(
                    "02:00:00:00:00:01",
                    &Ipv4Addr::from(u32::from(Ipv4Addr::new(192, 168, 112, 1)) + n).to_string(),
                )
            })
            .collect();
        assert_eq!(targets(&list, &[subnet]).len(), MAX_CHECKED);
    }

    #[tokio::test]
    async fn a_listening_port_is_found() {
        // Only ports in the list are ever tried: listen on one (if something
        // already does, it answers just the same).
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 8096))
            .await
            .ok();
        let accepting = listener.map(|listener| {
            tokio::spawn(async move {
                loop {
                    let _ = listener.accept().await;
                }
            })
        });
        let found = run(
            vec![("02:00:00:00:00:01".into(), Ipv4Addr::LOCALHOST)],
            false,
        )
        .await;
        if let Some(accepting) = accepting {
            accepting.abort();
        }
        assert_eq!(found.len(), 1);
        assert!(found[0].ports.contains(&8096));
        assert!(
            found[0]
                .ports
                .iter()
                .all(|p| ghostship_proto::services::is_service_port(*p))
        );
    }

    #[tokio::test]
    async fn the_ssh_line_is_read_and_kept_only_when_wanted() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let serving = tokio::spawn(async move {
            for said in [
                b"SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5\r\n".as_slice(),
                b"Welcome\r\n",
                b"",
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                // In two pieces, as a slow server would.
                let (first, rest) = said.split_at(said.len() / 2);
                stream.write_all(first).await.unwrap();
                stream.write_all(rest).await.unwrap();
            }
        });
        let mut lines = Vec::new();
        for _ in 0..3 {
            let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
            lines.push(read_greeting(&mut stream).await);
        }
        serving.await.unwrap();
        assert_eq!(
            lines,
            vec![
                Some("SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5".to_string()),
                None,
                None
            ]
        );
        let mut found = vec![Answered {
            mac: "02:00:00:00:00:01".into(),
            ip: "10.0.0.2".into(),
            ports: vec![22],
            ssh: lines[0].clone(),
            identified: Vec::new(),
            open: Vec::new(),
            certs: Vec::new(),
        }];
        keep_greetings(&mut found, true);
        assert!(found[0].ssh.is_some());
        keep_greetings(&mut found, false);
        assert_eq!(found[0].ssh, None);
    }

    #[tokio::test]
    async fn an_app_port_is_asked_once_and_only_its_app_matches() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let serving = tokio::spawn(async move {
            let mut asked = Vec::new();
            for answer in [
                b"HTTP/1.1 200 OK\r\n\r\n{\"ProductName\":\"Jellyfin Server\"}".as_slice(),
                b"HTTP/1.1 200 OK\r\n\r\n<title>Something else</title>",
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = vec![0u8; 512];
                let n = stream.read(&mut request).await.unwrap();
                asked.push(String::from_utf8_lossy(&request[..n]).into_owned());
                stream.write_all(answer).await.unwrap();
            }
            asked
        });
        let mut answers = Vec::new();
        for _ in 0..2 {
            let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
            // The question is chosen by the app port (8096: Jellyfin).
            answers.push(answers_as(&mut stream, Ipv4Addr::LOCALHOST, 8096).await);
        }
        let asked = serving.await.unwrap();
        assert_eq!(answers, vec![true, false]);
        assert!(asked[0].starts_with("GET /System/Info/Public HTTP/1.1\r\n"));
        let mut found = vec![Answered {
            mac: "02:00:00:00:00:01".into(),
            ip: "10.0.0.2".into(),
            ports: vec![8096],
            ssh: None,
            identified: vec![8096],
            open: Vec::new(),
            certs: Vec::new(),
        }];
        keep_identified(&mut found, true);
        assert_eq!(found[0].identified, vec![8096]);
        keep_identified(&mut found, false);
        assert!(found[0].identified.is_empty());
    }

    #[test]
    fn nothing_is_answered_before_a_run() {
        // `run` alone never fills the answer; only the daily task does.
        let report = report(7, 100, true, true, true);
        assert_eq!((report.id, report.checked_at), (7, 0));
        assert!(report.found.is_empty());
    }

    #[test]
    fn not_allowed_without_the_word_a_subnet_or_a_pairing() {
        let data = tempfile::tempdir().unwrap();
        let mut settings = crate::config::Settings {
            stack_bind_roots: Vec::new(),
            stacks_host: Vec::new(),
            bottleship: String::new(),
            allowed: vec!["devices".into(), "services".into()],
            data: data.path().to_path_buf(),
            proc_dir: std::path::PathBuf::new(),
            sys_dir: std::path::PathBuf::new(),
            disks_dir: std::path::PathBuf::new(),
            socket: String::new(),
            systemd: None,
            subnets: vec![(Ipv4Addr::new(192, 168, 1, 0), 24)],
            sweep_every: crate::neighbours::SWEEP_SECONDS,
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            autoupdate_file: None,
            registry_auth: Vec::new(),
            registry_hosts: Vec::new(),
            heartbeat: None,
            suricata_eve: None,
            units: Vec::new(),
            snmp: Vec::new(),
            checks: Vec::new(),
            stacks: Vec::new(),
            compose_stacks: None,
        };
        // Not paired.
        assert!(!allowed_now(&settings));
        settings.subnets = Vec::new();
        assert!(!allowed_now(&settings));
    }
}
