//! How much processor, memory and network each running container uses (what
//! Beszel shows for each container), from the Docker or Podman API, only with
//! `containers` allowed. A measurement takes a second or two for each
//! container, so it is made apart, every [`EVERY`], and the link is only ever
//! handed the last one: it never waits.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bollard::Docker;
use bollard::models::ContainerStatsResponse;
use bollard::query_parameters::{ListContainersOptionsBuilder, StatsOptionsBuilder};
use futures_util::StreamExt;
use ghostship_proto::{ContainerUsage, MAX_USAGE};

/// A new measurement is started when the last is this old.
const EVERY: Duration = Duration::from_secs(15);
/// The longest one container is waited for.
const EACH_LIMIT: Duration = Duration::from_secs(6);
/// How many containers are asked at once.
const AT_ONCE: usize = 8;

/// What one container's stats say, before network speed (that needs the last
/// measurement too).
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub cpu_percent: f32,
    pub memory_used: u64,
    pub memory_limit: u64,
    /// Bytes received and sent since the container started, all interfaces.
    pub received: u64,
    pub sent: u64,
}

/// Docker's own sum: the container's processor time since the last sample
/// over the whole machine's, times its cores, as a percent.
pub fn sample(stats: &ContainerStatsResponse) -> Option<Sample> {
    let cpu = stats.cpu_stats.as_ref()?;
    let before = stats.precpu_stats.as_ref();
    let used = cpu.cpu_usage.as_ref()?.total_usage?;
    let used_before = before
        .and_then(|b| b.cpu_usage.as_ref())
        .and_then(|u| u.total_usage)
        .unwrap_or(0);
    let machine = cpu.system_cpu_usage.unwrap_or(0);
    let machine_before = before.and_then(|b| b.system_cpu_usage).unwrap_or(0);
    let cores = f64::from(cpu.online_cpus.unwrap_or(1).max(1));
    let cpu_percent = match (
        used.checked_sub(used_before),
        machine.checked_sub(machine_before),
    ) {
        (Some(container), Some(whole)) if whole > 0 => {
            // Counts of nanoseconds over a second or two: f64 holds them.
            #[allow(clippy::cast_precision_loss)]
            let share = container as f64 / whole as f64 * cores * 100.0;
            #[allow(clippy::cast_possible_truncation)]
            let share = share.clamp(0.0, cores * 100.0) as f32;
            share
        }
        _ => 0.0,
    };
    let memory = stats.memory_stats.as_ref();
    let usage = memory.and_then(|m| m.usage).unwrap_or(0);
    // What Docker's own command shows: the cache the kernel can take back is
    // not use.
    let cache = memory
        .and_then(|m| m.stats.as_ref())
        .and_then(|s| {
            s.get("inactive_file")
                .or_else(|| s.get("total_inactive_file"))
                .or_else(|| s.get("cache"))
                .copied()
        })
        .unwrap_or(0);
    let (mut received, mut sent) = (0u64, 0u64);
    for network in stats.networks.iter().flat_map(HashMap::values) {
        received = received.saturating_add(network.rx_bytes.unwrap_or(0));
        sent = sent.saturating_add(network.tx_bytes.unwrap_or(0));
    }
    Some(Sample {
        cpu_percent,
        memory_used: usage.saturating_sub(cache),
        memory_limit: memory.and_then(|m| m.limit).unwrap_or(0),
        received,
        sent,
    })
}

/// Speed in bytes a second from two counts `seconds` apart; a counter that
/// went backwards (the container restarted) is no traffic.
pub fn speed(before: u64, now: u64, seconds: u64) -> u64 {
    now.saturating_sub(before) / seconds.max(1)
}

#[derive(Default)]
struct Kept {
    at: Option<Instant>,
    usage: Vec<ContainerUsage>,
    /// Each container's counts at that measurement.
    counts: HashMap<String, (u64, u64)>,
}

static KEPT: std::sync::LazyLock<Mutex<Kept>> = std::sync::LazyLock::new(Default::default);
static MEASURING: AtomicBool = AtomicBool::new(false);

fn kept() -> std::sync::MutexGuard<'static, Kept> {
    KEPT.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The last measurement, and a new one started (apart) if it is old.
/// Empty until the first finishes.
pub fn read_without_waiting(docker: &Docker) -> Vec<ContainerUsage> {
    let (old, last) = {
        let kept = kept();
        (
            kept.at.is_none_or(|at| at.elapsed() >= EVERY),
            kept.usage.clone(),
        )
    };
    if old && !MEASURING.swap(true, Ordering::AcqRel) {
        let docker = docker.clone();
        tokio::spawn(async move {
            let found = measure(&docker).await;
            let mut kept = kept();
            let seconds = kept.at.map_or(1, |at| at.elapsed().as_secs());
            let counts_before = std::mem::take(&mut kept.counts);
            let mut usage = Vec::new();
            for (name, taken) in found {
                let (received, sent) = counts_before
                    .get(&name)
                    .map_or((taken.received, taken.sent), |(r, s)| (*r, *s));
                usage.push(ContainerUsage {
                    name: name.clone(),
                    cpu_percent: taken.cpu_percent,
                    memory_used: taken.memory_used,
                    memory_limit: taken.memory_limit,
                    receive: speed(received, taken.received, seconds),
                    send: speed(sent, taken.sent, seconds),
                });
                kept.counts.insert(name, (taken.received, taken.sent));
            }
            kept.usage = usage;
            kept.at = Some(Instant::now());
            MEASURING.store(false, Ordering::Release);
        });
    }
    last
}

/// Each running container's stats, a few at a time, none waited for long.
async fn measure(docker: &Docker) -> Vec<(String, Sample)> {
    let options = ListContainersOptionsBuilder::default().all(false).build();
    let Ok(running) = docker.list_containers(Some(options)).await else {
        return Vec::new();
    };
    let names: Vec<String> = running
        .into_iter()
        .filter_map(|summary| summary.names?.into_iter().next())
        .map(|name| name.trim_start_matches('/').to_string())
        .filter(|name| crate::containers::name_ok(name))
        .take(MAX_USAGE)
        .collect();
    futures_util::stream::iter(names)
        .map(|name| async move {
            let options = StatsOptionsBuilder::new()
                .stream(false)
                .one_shot(false)
                .build();
            let mut stream = std::pin::pin!(docker.stats(&name, Some(options)));
            let first = tokio::time::timeout(EACH_LIMIT, stream.next()).await;
            match first {
                Ok(Some(Ok(stats))) => sample(&stats).map(|taken| (name, taken)),
                _ => None,
            }
        })
        .buffer_unordered(AT_ONCE)
        .filter_map(|found| async move { found })
        .collect()
        .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The shape Docker answers with (cgroup v2), trimmed to what is read.
    const DOCKER: &str = r#"{
        "name": "/jellyfin",
        "cpu_stats": {"cpu_usage": {"total_usage": 3000000000}, "system_cpu_usage": 100000000000, "online_cpus": 4},
        "precpu_stats": {"cpu_usage": {"total_usage": 2000000000}, "system_cpu_usage": 90000000000, "online_cpus": 4},
        "memory_stats": {"usage": 1000000, "limit": 8000000, "stats": {"inactive_file": 300000}},
        "networks": {"eth0": {"rx_bytes": 5000, "tx_bytes": 700}, "eth1": {"rx_bytes": 1000, "tx_bytes": 300}}
    }"#;

    #[test]
    fn docker_stats_become_a_sample() {
        let stats: ContainerStatsResponse = serde_json::from_str(DOCKER).unwrap();
        let taken = sample(&stats).unwrap();
        // 1 s of processor time over 10 s of the machine's 4 cores' worth.
        assert!(
            (taken.cpu_percent - 40.0).abs() < 0.01,
            "{}",
            taken.cpu_percent
        );
        assert_eq!(
            taken.memory_used, 700_000,
            "without the cache the kernel can take back"
        );
        assert_eq!(taken.memory_limit, 8_000_000);
        assert_eq!((taken.received, taken.sent), (6000, 1000));
    }

    #[test]
    fn missing_or_backwards_numbers_are_zero_not_a_crash() {
        let stats: ContainerStatsResponse = serde_json::from_str(
            r#"{"cpu_stats": {"cpu_usage": {"total_usage": 5}, "system_cpu_usage": 1},
                "precpu_stats": {"cpu_usage": {"total_usage": 9}, "system_cpu_usage": 9}}"#,
        )
        .unwrap();
        let taken = sample(&stats).unwrap();
        assert_eq!(taken.cpu_percent, 0.0);
        assert_eq!((taken.memory_used, taken.received), (0, 0));
        assert!(sample(&ContainerStatsResponse::default()).is_none());
        assert_eq!(speed(100, 50, 10), 0, "a restarted container");
        assert_eq!(speed(100, 1100, 10), 100);
        assert_eq!(speed(0, 5, 0), 5, "never a division by zero");
    }

    /// Against a real Docker (or Podman) socket: `GHOSTSHIP_REAL_SOCKET=/var/run/docker.sock
    /// cargo test -p ghostship real_containers -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "needs a real container socket"]
    async fn real_containers_are_measured() {
        let socket = std::env::var("GHOSTSHIP_REAL_SOCKET").unwrap_or_default();
        let docker = crate::containers::connect(&socket).unwrap();
        let found = measure(&docker).await;
        for (name, taken) in &found {
            eprintln!(
                "{name}: cpu {:.1} %, memory {} of {}, net {} in {} out",
                taken.cpu_percent,
                taken.memory_used,
                taken.memory_limit,
                taken.received,
                taken.sent
            );
        }
        assert!(!found.is_empty(), "no running container was measured");
        assert!(
            found
                .iter()
                .all(|(_, taken)| taken.cpu_percent.is_finite() && taken.cpu_percent >= 0.0)
        );
        assert!(found.iter().any(|(_, taken)| taken.memory_used > 0));
    }
}
