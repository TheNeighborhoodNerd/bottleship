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
    /// The engine gave a network count at all (Podman gives none to a
    /// container on the host's network).
    pub network_known: bool,
    /// Bytes read and written since the container started, when the engine
    /// gave block counts (see [`no_counts_is_none`] for an answer without).
    pub disk: Option<(u64, u64)>,
    /// The container's processor time so far, nanoseconds.
    pub cpu_total: u64,
    /// When the engine read these numbers (nanoseconds since 1970).
    pub read_ns: Option<i128>,
    pub cores: u32,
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
    // Docker's formula needs the answer's own previous sample. Podman sends
    // none (and its machine count is busy time only), so the share then
    // comes from two of our own rounds, see `share_between`.
    let cpu_percent = match (
        used.checked_sub(used_before),
        machine.checked_sub(machine_before),
    ) {
        (Some(container), Some(whole)) if whole > 0 && machine_before > 0 => {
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
        network_known: stats
            .networks
            .as_ref()
            .is_some_and(|found| !found.is_empty()),
        disk: block_counts(stats),
        cpu_total: used,
        read_ns: read_at(stats),
        cores: cpu.online_cpus.unwrap_or(1).max(1),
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
    /// Each container's sample at that measurement.
    counts: HashMap<String, Sample>,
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
                let before = counts_before.get(&name);
                let (received, sent) =
                    before.map_or((taken.received, taken.sent), |b| (b.received, b.sent));
                let wall = wall_between(before.and_then(|b| b.read_ns), taken.read_ns, seconds);
                let cpu_percent =
                    before.map_or(taken.cpu_percent, |b| round_share(b, &taken, seconds));
                usage.push(ContainerUsage {
                    name: name.clone(),
                    cpu_percent,
                    memory_used: taken.memory_used,
                    memory_limit: taken.memory_limit,
                    receive: rate(received, taken.received, wall),
                    send: rate(sent, taken.sent, wall),
                    network_missing: !taken.network_known,
                    // A container's first measurement has nothing to compare
                    // with, so it reads 0, as its network does.
                    disk_read: disk_rate(
                        before.and_then(|b| b.disk),
                        taken.disk,
                        wall,
                        |(read, _)| read,
                    ),
                    disk_write: disk_rate(
                        before.and_then(|b| b.disk),
                        taken.disk,
                        wall,
                        |(_, written)| written,
                    ),
                });
                kept.counts.insert(name, taken);
            }
            kept.usage = usage;
            kept.at = Some(Instant::now());
            MEASURING.store(false, Ordering::Release);
        });
    }
    last
}

/// The container rounds of the 1 minute view (see
/// `ghostship_proto::host_live`): kept apart from the 15 second measurement
/// above, so a page being open changes nothing there.
#[derive(Default)]
struct LiveKept {
    /// When the last round finished.
    at: Option<Instant>,
    at_ms: i64,
    every: u32,
    usage: Vec<ContainerUsage>,
    counts: HashMap<String, Sample>,
}

static LIVE_KEPT: std::sync::LazyLock<Mutex<LiveKept>> = std::sync::LazyLock::new(Default::default);
static LIVE_MEASURING: AtomicBool = AtomicBool::new(false);
/// The longest one container is waited for in a live round (the engine's
/// one-shot answer takes milliseconds; a slow one is left out of the round).
const LIVE_EACH_LIMIT: Duration = Duration::from_secs(2);
/// A round older than this is dropped: nobody has asked for a while, and
/// speeds need two rounds close together.
const LIVE_BASELINE: Duration = Duration::from_secs(10);

fn live_kept() -> std::sync::MutexGuard<'static, LiveKept> {
    LIVE_KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The newest container round for the 1 minute view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveRound {
    pub usage: Vec<ContainerUsage>,
    /// Seconds between rounds.
    pub every: u32,
    /// When the newest round was read (milliseconds since 1970), 0 for none.
    pub at_ms: i64,
}

/// One container's use between its last round's sample and this one, from
/// the engine's own read stamps (the one-shot answer has no earlier sample
/// of its own, and Docker's takes none of our time to wait for one).
pub fn live_usage(name: &str, before: &Sample, now: &Sample, seconds: u64) -> ContainerUsage {
    let wall = wall_between(before.read_ns, now.read_ns, seconds);
    ContainerUsage {
        name: name.to_owned(),
        cpu_percent: share_between(before.cpu_total, now.cpu_total, wall, now.cores),
        memory_used: now.memory_used,
        memory_limit: now.memory_limit,
        receive: rate(before.received, now.received, wall),
        send: rate(before.sent, now.sent, wall),
        network_missing: !now.network_known,
        disk_read: disk_rate(before.disk, now.disk, wall, |(read, _)| read),
        disk_write: disk_rate(before.disk, now.disk, wall, |(_, written)| written),
    }
}

/// One way of a disk speed between two samples' block counts: none when
/// the newer has no counts, 0 when only the older lacks them.
pub fn disk_rate(
    before: Option<(u64, u64)>,
    now: Option<(u64, u64)>,
    wall: i128,
    way: fn((u64, u64)) -> u64,
) -> Option<u64> {
    let now = way(now?);
    Some(rate(before.map_or(now, way), now, wall))
}

/// The last round, and a new one started (apart) when it is `every` seconds
/// old. Only one round runs at a time; the caller never waits. A container
/// seen for the first time has no figures until the next round.
pub fn live_without_waiting(docker: &Docker) -> LiveRound {
    let (old, last) = {
        let mut kept = live_kept();
        if kept.at.is_some_and(|at| at.elapsed() >= LIVE_BASELINE) {
            *kept = LiveKept::default();
        }
        let every = Duration::from_secs(u64::from(kept.every.max(1)));
        (
            kept.at.is_none_or(|at| at.elapsed() >= every),
            LiveRound {
                usage: kept.usage.clone(),
                every: kept.every.max(1),
                at_ms: kept.at_ms,
            },
        )
    };
    if old && !LIVE_MEASURING.swap(true, Ordering::AcqRel) {
        let docker = docker.clone();
        tokio::spawn(async move {
            // Rounds are spaced from when one starts, so a caller that comes
            // by every second gets one every `every` seconds, not one more.
            let started = Instant::now();
            let (names, found) = measure_one_shot(&docker).await;
            let mut kept = live_kept();
            let seconds = kept.at.map_or(1, |at| at.elapsed().as_secs());
            let before = std::mem::take(&mut kept.counts);
            let mut usage = Vec::new();
            for (name, taken) in found {
                if let Some(earlier) = before.get(&name) {
                    usage.push(live_usage(&name, earlier, &taken, seconds));
                }
                kept.counts.insert(name, taken);
            }
            kept.every = ghostship_proto::host_live::containers_every_seconds(names);
            kept.usage = usage;
            kept.at = Some(started);
            kept.at_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0));
            LIVE_MEASURING.store(false, Ordering::Release);
        });
    }
    last
}

/// How many containers run, and each one's stats by the engine's one-shot
/// call (answered at once, nothing waited for), a few at a time.
async fn measure_one_shot(docker: &Docker) -> (usize, Vec<(String, Sample)>) {
    let options = ListContainersOptionsBuilder::default().all(false).build();
    let Ok(running) = docker.list_containers(Some(options)).await else {
        return (0, Vec::new());
    };
    let names: Vec<String> = running
        .into_iter()
        .filter_map(|summary| summary.names?.into_iter().next())
        .map(|name| name.trim_start_matches('/').to_string())
        .filter(|name| crate::containers::name_ok(name) && !crate::pods::is_infra(name))
        .take(MAX_USAGE)
        .collect();
    let count = names.len();
    let podman = engine_is_podman(docker).await;
    let mut found: Vec<(String, Sample)> = futures_util::stream::iter(names)
        .map(|name| async move {
            let options = StatsOptionsBuilder::new()
                .stream(false)
                .one_shot(true)
                .build();
            let mut stream = std::pin::pin!(docker.stats(&name, Some(options)));
            match tokio::time::timeout(LIVE_EACH_LIMIT, stream.next()).await {
                Ok(Some(Ok(stats))) => sample(&stats).map(|taken| (name, taken)),
                _ => None,
            }
        })
        .buffer_unordered(AT_ONCE)
        .filter_map(|found| async move { found })
        .collect()
        .await;
    no_counts_is_none(&mut found, podman);
    (count, found)
}

/// Nanoseconds between two read stamps, or `seconds` when either is
/// missing or they go backwards. Every rate and share between two answers
/// uses this one time: Docker's one-shot stats call itself waits about a
/// second, so the time asked for is not the time that passed.
pub fn wall_between(before: Option<i128>, now: Option<i128>, seconds: u64) -> i128 {
    match (before, now) {
        (Some(a), Some(b)) if b > a => b - a,
        _ => i128::from(seconds.max(1)) * 1_000_000_000,
    }
}

/// Bytes a second from two counts `wall` nanoseconds apart; a counter that
/// went back (a restart) reads 0.
pub fn rate(before: u64, now: u64, wall: i128) -> u64 {
    if wall <= 0 {
        return 0;
    }
    let per_second = i128::from(now.saturating_sub(before)).saturating_mul(1_000_000_000) / wall;
    u64::try_from(per_second).unwrap_or(u64::MAX)
}

/// The processor share between the last round's sample and this one: the
/// time between from the engine's read stamps, or `seconds` without them.
pub fn round_share(before: &Sample, now: &Sample, seconds: u64) -> f32 {
    let wall = wall_between(before.read_ns, now.read_ns, seconds);
    share_between(before.cpu_total, now.cpu_total, wall, now.cores)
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
        .filter(|name| crate::containers::name_ok(name) && !crate::pods::is_infra(name))
        .take(MAX_USAGE)
        .collect();
    let podman = engine_is_podman(docker).await;
    let mut found: Vec<(String, Sample)> = futures_util::stream::iter(names)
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
        .await;
    no_counts_is_none(&mut found, podman);
    found
}

/// Bytes read and written so far, from the block I/O counts (cgroup v1
/// says "Read", v2 "read"). None when the answer has no read or write
/// entry at all.
fn block_counts(stats: &ContainerStatsResponse) -> Option<(u64, u64)> {
    let mut counts = None::<(u64, u64)>;
    for entry in stats
        .blkio_stats
        .as_ref()
        .and_then(|b| b.io_service_bytes_recursive.as_ref())
        .into_iter()
        .flatten()
    {
        let value = entry.value.unwrap_or(0);
        let sums = counts.get_or_insert((0, 0));
        match entry.op.as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("read") => sums.0 = sums.0.saturating_add(value),
            Some("write") => sums.1 = sums.1.saturating_add(value),
            _ => {}
        }
    }
    counts
}

/// Whether the engine is Podman, asked once: the engine behind the socket
/// does not change while Ghostship runs, and the live view measures every
/// second. An engine that does not answer is asked again next time.
async fn engine_is_podman(docker: &Docker) -> bool {
    static PODMAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if let Some(podman) = PODMAN.get() {
        return *podman;
    }
    let Ok(version) = docker.version().await else {
        return false;
    };
    let podman = version
        .components
        .iter()
        .flatten()
        .any(|component| component.name.to_ascii_lowercase().contains("podman"));
    *PODMAN.get_or_init(|| podman)
}

/// What an answer without block counts means depends on the engine. Docker
/// (cgroup v2) sends no list for a container that has not read or written
/// anything yet: that is 0. Rootless Podman without the I/O controller sends
/// an empty list however much the container writes (seen 2026-12-21, Podman
/// 5.4): that is not reported. So no counts is 0 on Docker and none on
/// Podman, where a container that has not used its disk yet also says
/// "not reported" until it does.
pub fn no_counts_is_none(found: &mut [(String, Sample)], podman: bool) {
    if podman {
        return;
    }
    for (_, taken) in found {
        taken.disk.get_or_insert((0, 0));
    }
}

/// Nanoseconds since 1970 of an answer's `read` time, when it has one.
fn read_at(stats: &ContainerStatsResponse) -> Option<i128> {
    let read = stats.read.as_ref()?.to_string();
    let at: jiff::Timestamp = read.parse().ok()?;
    Some(at.as_nanosecond()).filter(|ns| *ns > 0)
}

/// Processor time `before`..`now` (ns) over `wall` ns, as a percent of one
/// core, at most `cores` whole cores.
pub fn share_between(before: u64, now: u64, wall: i128, cores: u32) -> f32 {
    if wall <= 0 {
        return 0.0;
    }
    // Nanosecond counts over seconds: f64 holds them.
    #[allow(clippy::cast_precision_loss)]
    let share = now.saturating_sub(before) as f64 / wall as f64 * 100.0;
    #[allow(clippy::cast_possible_truncation)]
    let share = share.clamp(0.0, f64::from(cores.max(1)) * 100.0) as f32;
    share
}

/// The processor share between two answers: the container's processor time
/// over the time that passed, as a percent of one core (150 = one and a
/// half cores). Not Docker's formula: Podman's `system_cpu_usage` counts
/// only the machine's busy time, which made a one-core loop read 380 to
/// 480 % (measured 2026-12-13). The time between comes from the answers'
/// own `read` times, or `seconds` when they lack them.
pub fn cpu_between(
    first: &ContainerStatsResponse,
    second: &ContainerStatsResponse,
    seconds: u64,
) -> f32 {
    let total = |stats: &ContainerStatsResponse| {
        stats
            .cpu_stats
            .as_ref()
            .and_then(|c| c.cpu_usage.as_ref())
            .and_then(|u| u.total_usage)
    };
    let (Some(before), Some(now)) = (total(first), total(second)) else {
        return 0.0;
    };
    let wall = wall_between(read_at(first), read_at(second), seconds);
    let cores = second
        .cpu_stats
        .as_ref()
        .and_then(|c| c.online_cpus)
        .unwrap_or(1);
    share_between(before, now, wall, cores)
}

/// One container's use from two stats answers `seconds` apart (C1, spec
/// 3.3). A stopped container has no use: "not running".
pub fn live_from(
    name: &str,
    running: bool,
    first: &ContainerStatsResponse,
    second: &ContainerStatsResponse,
    seconds: u64,
    at: i64,
) -> Result<ghostship_proto::inspect::ContainerLive, String> {
    if !running {
        return Err("not running".to_owned());
    }
    let (Some(before), Some(now)) = (sample(first), sample(second)) else {
        return Err(format!("the engine gave no numbers for {name}"));
    };
    let network_reported = second
        .networks
        .as_ref()
        .is_some_and(|found| !found.is_empty());
    let (read_before, written_before) = block_counts(first).unwrap_or_default();
    let (read_now, written_now) = block_counts(second).unwrap_or_default();
    let cpu_percent = cpu_between(first, second, seconds);
    let wall = wall_between(read_at(first), read_at(second), seconds);
    Ok(ghostship_proto::inspect::ContainerLive {
        at,
        usage: ContainerUsage {
            name: name.to_owned(),
            cpu_percent,
            memory_used: now.memory_used,
            memory_limit: now.memory_limit,
            receive: rate(before.received, now.received, wall),
            send: rate(before.sent, now.sent, wall),
            network_missing: !network_reported,
            disk_read: Some(rate(read_before, read_now, wall)),
            disk_write: Some(rate(written_before, written_now, wall)),
        },
        network_reported,
        block_read: rate(read_before, read_now, wall),
        block_write: rate(written_before, written_now, wall),
        pids: second
            .pids_stats
            .as_ref()
            .and_then(|p| p.current)
            .unwrap_or(0),
    })
}

/// One stats answer for a container, waited for at most a few seconds.
pub async fn one_stats(docker: &Docker, id: &str) -> Result<ContainerStatsResponse, String> {
    let options = StatsOptionsBuilder::new().stream(false).build();
    let mut stream = docker.stats(id, Some(options));
    match tokio::time::timeout(EACH_LIMIT, stream.next()).await {
        Ok(Some(Ok(stats))) => Ok(stats),
        Ok(Some(Err(error))) => Err(format!("the engine refused stats: {error}")),
        Ok(None) => Err("the engine sent no stats".to_owned()),
        Err(_) => Err("the engine did not send stats in time".to_owned()),
    }
}

/// `target`'s use now: two answers one second apart. The caller has checked
/// the allow word.
pub async fn live(
    docker: &Docker,
    target: &crate::containers::Target,
) -> Result<ghostship_proto::inspect::ContainerLive, String> {
    let found = docker
        .inspect_container(
            &target.id,
            None::<bollard::query_parameters::InspectContainerOptions>,
        )
        .await
        .map_err(|error| format!("can't read {}: {error}", target.name))?;
    let running = found.state.and_then(|s| s.running).unwrap_or(false);
    if !running {
        return Err("not running".to_owned());
    }
    let first = one_stats(docker, &target.id).await?;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let second = one_stats(docker, &target.id).await?;
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        });
    live_from(&target.name, running, &first, &second, 1, at)
}

#[cfg(test)]
#[path = "usage_live_tests.rs"]
mod live_tests;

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
        assert_eq!(taken.disk, None, "no block counts sent: not reported");
    }

    #[test]
    fn disk_speed_comes_from_the_block_counts() {
        let stats: ContainerStatsResponse = serde_json::from_str(&DOCKER.replace(
            r#""networks""#,
            r#""blkio_stats": {"io_service_bytes_recursive": [
                {"major": 8, "minor": 0, "op": "read", "value": 8192},
                {"major": 8, "minor": 16, "op": "Read", "value": 4096},
                {"major": 8, "minor": 0, "op": "write", "value": 2048},
                {"major": 8, "minor": 0, "op": "Total", "value": 14336}]},
               "networks""#,
        ))
        .unwrap();
        assert_eq!(sample(&stats).unwrap().disk, Some((12_288, 2048)));
        // No entry, as an empty list or none: what it means is the
        // engine's (see `no_counts_is_none`).
        let empty: ContainerStatsResponse = serde_json::from_str(&DOCKER.replace(
            r#""networks""#,
            r#""blkio_stats": {"io_service_bytes_recursive": []}, "networks""#,
        ))
        .unwrap();
        assert_eq!(sample(&empty).unwrap().disk, None);
        let none: ContainerStatsResponse = serde_json::from_str(&DOCKER.replace(
            r#""networks""#,
            r#""blkio_stats": {"io_service_bytes_recursive": null}, "networks""#,
        ))
        .unwrap();
        assert_eq!(sample(&none).unwrap().disk, None);
        let mut found = vec![
            ("idle".to_owned(), sample(&none).unwrap()),
            ("busy".to_owned(), sample(&stats).unwrap()),
        ];
        no_counts_is_none(&mut found, true);
        assert_eq!(found[0].1.disk, None, "Podman: not reported");
        no_counts_is_none(&mut found, false);
        assert_eq!(found[0].1.disk, Some((0, 0)), "Docker: nothing yet");
        assert_eq!(found[1].1.disk, Some((12_288, 2048)), "counts are kept");
        // Two seconds apart: 4 KiB more read is 2 KiB a second; the first
        // sample has nothing before it; a restart reads 0; no counts now is none.
        let way = |(read, _): (u64, u64)| read;
        assert_eq!(
            disk_rate(Some((4096, 0)), Some((8192, 0)), 2_000_000_000, way),
            Some(2048)
        );
        assert_eq!(
            disk_rate(None, Some((8192, 0)), 2_000_000_000, way),
            Some(0)
        );
        assert_eq!(
            disk_rate(Some((8192, 0)), Some((10, 0)), 2_000_000_000, way),
            Some(0)
        );
        assert_eq!(disk_rate(Some((8192, 0)), None, 2_000_000_000, way), None);
    }

    #[test]
    fn a_live_round_is_counted_over_the_engines_own_read_times() {
        let one = Sample {
            cpu_percent: 0.0,
            memory_used: 10,
            memory_limit: 100,
            received: 1000,
            sent: 0,
            network_known: true,
            disk: Some((4096, 0)),
            cpu_total: 1_000_000_000,
            read_ns: Some(10_000_000_000),
            cores: 4,
        };
        let two = Sample {
            received: 3000,
            sent: 500,
            cpu_total: 1_500_000_000,
            read_ns: Some(12_000_000_000),
            memory_used: 20,
            ..one.clone()
        };
        // Two seconds apart, though the rounds were asked 1 second apart.
        let used = live_usage("web", &one, &two, 1);
        assert_eq!(used.name, "web");
        assert!(
            (used.cpu_percent - 25.0).abs() < 0.01,
            "{}",
            used.cpu_percent
        );
        assert_eq!((used.receive, used.send), (1000, 250));
        assert_eq!(used.memory_used, 20);
        // `two` has the same block counts as `one`: nothing read or written.
        assert_eq!((used.disk_read, used.disk_write), (Some(0), Some(0)));
        // A restart (counters back) is no traffic and no negative share.
        let restarted = Sample {
            received: 5,
            cpu_total: 10,
            read_ns: Some(14_000_000_000),
            ..two.clone()
        };
        let after = live_usage("web", &two, &restarted, 1);
        assert_eq!((after.receive, after.send, after.cpu_percent), (0, 0, 0.0));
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
