//! The service check (step 52, f152): with `services` in the host's own
//! `GHOSTSHIP_ALLOW` (Bottleship can't turn it on), and `devices` and
//! `GHOSTSHIP_SUBNET`, once a day Ghostship tries a fixed list of TCP ports
//! ([`SERVICE_PORTS`]) on the devices in its own neighbour table inside that
//! subnet: connect only, nothing sent. Never a range, never another port.
//! The result is kept here and sent only when Bottleship asks.

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ghostship_proto::Neighbour;
use ghostship_proto::services::{Answered, MAX_CHECKED, SERVICE_PORTS, ServicesReport};

/// First check this long after start, then once a day.
const FIRST_SECONDS: u64 = 600;
const EVERY_SECONDS: u64 = 24 * 60 * 60;
/// Each try's limit, how many may be open at once, how many start a second,
/// and the whole run's limit.
const TRY_MILLIS: u64 = 1000;
const AT_ONCE: usize = 20;
const PER_SECOND: u64 = 20;
const RUN_SECONDS: u64 = 600;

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

/// One run: every listed port on every target, paced, within the limit.
pub async fn run(targets: Vec<(String, Ipv4Addr)>) -> Vec<Answered> {
    let found: Arc<Mutex<Vec<(usize, u16)>>> = Arc::default();
    let places = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    let pause = Duration::from_millis(1000 / PER_SECOND);
    let work = async {
        let mut tries = tokio::task::JoinSet::new();
        for (index, (_, ip)) in targets.iter().enumerate() {
            for (port, _) in SERVICE_PORTS {
                let Ok(place) = Arc::clone(&places).acquire_owned().await else {
                    return;
                };
                let (found, ip) = (Arc::clone(&found), *ip);
                tries.spawn(async move {
                    let _place = place;
                    let tried = tokio::time::timeout(
                        Duration::from_millis(TRY_MILLIS),
                        tokio::net::TcpStream::connect((ip, port)),
                    )
                    .await;
                    if matches!(tried, Ok(Ok(_)))
                        && let Ok(mut found) = found.lock()
                    {
                        found.push((index, port));
                    }
                });
                tokio::time::sleep(pause).await;
            }
        }
        while tries.join_next().await.is_some() {}
    };
    let _ = tokio::time::timeout(Duration::from_secs(RUN_SECONDS), work).await;
    let found = found.lock().map(|f| f.clone()).unwrap_or_default();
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
            (!ports.is_empty()).then(|| Answered {
                mac: mac.clone(),
                ip: ip.to_string(),
                ports,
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
        let neighbours = crate::neighbours::read(&settings.proc_dir);
        let found = run(targets(&neighbours, &settings.subnets)).await;
        if let Ok(mut last) = LAST.lock() {
            *last = Some((crate::link::now(), found));
        }
    }
}

/// The answer to an ask: the last run, if any.
pub fn report(id: u64, now: i64) -> ServicesReport {
    let last = LAST.lock().ok().and_then(|last| last.clone());
    let (checked_at, found) = last.unwrap_or_default();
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
            ptr: None,
            mdns: None,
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
        let found = run(vec![("02:00:00:00:00:01".into(), Ipv4Addr::LOCALHOST)]).await;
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

    #[test]
    fn nothing_is_answered_before_a_run() {
        // `run` alone never fills the answer; only the daily task does.
        let report = report(7, 100);
        assert_eq!((report.id, report.checked_at), (7, 0));
        assert!(report.found.is_empty());
    }

    #[test]
    fn not_allowed_without_the_word_a_subnet_or_a_pairing() {
        let data = tempfile::tempdir().unwrap();
        let mut settings = crate::config::Settings {
            bottleship: String::new(),
            allowed: vec!["devices".into(), "services".into()],
            data: data.path().to_path_buf(),
            proc_dir: std::path::PathBuf::new(),
            sys_dir: std::path::PathBuf::new(),
            disks_dir: std::path::PathBuf::new(),
            socket: String::new(),
            systemd: None,
            subnets: vec![(Ipv4Addr::new(192, 168, 1, 0), 24)],
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            heartbeat: None,
            suricata_eve: None,
            units: Vec::new(),
            checks: Vec::new(),
        };
        // Not paired.
        assert!(!allowed_now(&settings));
        settings.subnets = Vec::new();
        assert!(!allowed_now(&settings));
    }
}
