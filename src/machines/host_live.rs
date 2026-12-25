//! A host's 1 minute view: its figures a second at a time, asked for while
//! someone looks, kept in memory for the last minute and never stored.
//!
//! Many viewers share one stream: asks to a Ghostship go one at a time per
//! host, and a sample younger than [`REUSE_MILLIS`] is shared instead of
//! asking again. When nobody has looked for [`IDLE_DROP`] the samples are
//! dropped, and after a failure nothing is asked again for [`BACKOFF`].
//! The samples are one stream per host, whoever looks: container use comes
//! in them every few seconds (Ghostship reads it apart and says how often,
//! only where the host allows `containers`), and which containers a viewer
//! sees is decided when the page is drawn, as for every other range, so what
//! one viewer's page asks for is never in the way of another's.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use ghostship_proto::ToGhostship;
use ghostship_proto::host_live::{FEATURE_HOST_LIVE, HostLive, HostLiveRequest};

use super::live::{Answer, Hub, Place, Reply};
use super::{RateTotals, Reading};

/// How far back the view reaches (seconds), and the most points kept.
pub const WINDOW_SECONDS: i64 = 60;
const MOST_SAMPLES: usize = 75;
/// A sample younger than this answers every viewer who comes by.
const REUSE_MILLIS: u128 = 800;
/// How long Ghostship gets to answer one ask; a view that waits longer is stale.
const ASK_SECONDS: u64 = 3;
/// Samples nobody has looked at for this long are dropped.
const IDLE_DROP: Duration = Duration::from_secs(30);
/// After a failed ask, nothing is asked for this long.
const BACKOFF: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Ring {
    samples: VecDeque<Reading>,
    /// When the newest sample arrived.
    fetched: Option<Instant>,
    /// When a viewer last came by.
    viewed: Option<Instant>,
    /// The failure to give again until the backoff is over.
    failed: Option<(Instant, Answer)>,
    /// When the container round in the newest sample that has one was read.
    containers_at: i64,
    /// Seconds between container rounds, 0 when they are not read.
    containers_every: u32,
}

static RINGS: LazyLock<Mutex<HashMap<Place, Ring>>> = LazyLock::new(Mutex::default);
/// One ask at a time per host.
static GATES: LazyLock<Mutex<HashMap<Place, Arc<tokio::sync::Mutex<()>>>>> =
    LazyLock::new(Mutex::default);

fn rings() -> std::sync::MutexGuard<'static, HashMap<Place, Ring>> {
    RINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether this host's Ghostship offers the 1 minute view and the host
/// allows it (an older Ghostship doesn't, and the page leaves the choice out).
pub fn offered(machine: &super::Machine) -> bool {
    super::asks::refusal(machine, FEATURE_HOST_LIVE, "stats").is_none()
}

/// A reading made from one live answer, for the charts that already draw
/// readings. Only what the answer carries is filled.
pub fn reading_of(live: &HostLive) -> Reading {
    let stats = &live.stats;
    let totals = (!stats.network.is_empty() || !stats.disk_io.is_empty()).then(|| {
        #[allow(clippy::cast_precision_loss)]
        RateTotals {
            receive: stats.network.iter().map(|n| n.receive as f64).sum(),
            send: stats.network.iter().map(|n| n.send as f64).sum(),
            read: stats.disk_io.iter().map(|d| d.read as f64).sum(),
            write: stats.disk_io.iter().map(|d| d.write as f64).sum(),
        }
    });
    let tame = |value: f32| {
        if value.is_finite() {
            f64::from(value)
        } else {
            0.0
        }
    };
    let whole = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    let total = whole(stats.memory_total);
    Reading {
        at: live.at_ms.div_euclid(1000),
        cpu: tame(stats.cpu_percent).clamp(0.0, 100.0),
        memory_used: whole(stats.memory_used).min(total),
        memory_total: total,
        load1: tame(stats.load[0]).max(0.0),
        load5: Some(tame(stats.load[1]).max(0.0)),
        load15: Some(tame(stats.load[2]).max(0.0)),
        memory_cache: stats.memory_cache.map(|c| whole(c).min(total)),
        uptime: whole(stats.uptime_seconds),
        disks: Vec::new(),
        temperatures: stats.temperatures.clone(),
        gpus: stats.gpus.clone(),
        drives: Vec::new(),
        drives_read: None,
        swap_used: whole(stats.swap_used),
        swap_total: whole(stats.swap_total),
        network: stats.network.clone(),
        disk_io: stats.disk_io.clone(),
        container_usage: containers_of(stats),
        cpu_cores: stats.cpu_cores.clone(),
        fans: stats.fans.clone(),
        batteries: stats.batteries.clone(),
        pools: Vec::new(),
        checks: Vec::new(),
        updates: None,
        totals,
    }
}

/// The containers of an answer, as many as one reading carries, with
/// figures that can be drawn.
fn containers_of(stats: &ghostship_proto::Stats) -> Vec<ghostship_proto::ContainerUsage> {
    stats
        .container_usage
        .iter()
        .take(ghostship_proto::MAX_USAGE)
        .map(|one| {
            let mut one = one.clone();
            if !one.cpu_percent.is_finite() || one.cpu_percent < 0.0 {
                one.cpu_percent = 0.0;
            }
            one
        })
        .collect()
}

/// Adds `reading` to `ring` and drops what is out of the window or over the
/// count. Whether it was kept: one that isn't newer, by the second, than the
/// last is not.
fn add(ring: &mut Ring, reading: Reading) -> bool {
    if ring
        .samples
        .back()
        .is_some_and(|last| last.at >= reading.at)
    {
        return false;
    }
    let newest = reading.at;
    ring.samples.push_back(reading);
    while ring
        .samples
        .front()
        .is_some_and(|first| newest - first.at > WINDOW_SECONDS)
        || ring.samples.len() > MOST_SAMPLES
    {
        ring.samples.pop_front();
    }
    true
}

/// Puts one live answer in the ring. A first answer has no speeds: nothing
/// to draw yet. The container figures come in rounds of their own: a reading
/// carries one only the first time it is seen, so the charts have a point
/// for each round and no more.
fn take_answer(ring: &mut Ring, live: &HostLive, containers_allowed: bool) {
    let mut reading = reading_of(live);
    let new_round = containers_allowed
        && live.containers_at_ms != 0
        && live.containers_at_ms != ring.containers_at;
    if !new_round {
        reading.container_usage.clear();
    }
    if live.ready {
        let round = new_round.then(|| reading.container_usage.clone());
        let kept = add(ring, reading);
        if let Some(round) = round {
            // Two asks in one second: the second's reading is dropped, so its
            // round goes into the sample that stayed (it is the newer round)
            // instead of being seen and lost.
            if !kept && let Some(last) = ring.samples.back_mut() {
                last.container_usage = round;
            }
            ring.containers_at = live.containers_at_ms;
        }
    }
    ring.containers_every = if containers_allowed {
        live.containers_every
    } else {
        0
    };
}

impl Hub {
    /// Seconds between container readings in a host's 1 minute view, 0 when
    /// there are none (not allowed, an older Ghostship, or not looked at).
    #[must_use]
    pub fn host_live_containers_every(&self, machine: &str) -> u32 {
        rings()
            .get(&self.place(machine))
            .map_or(0, |ring| ring.containers_every)
    }

    /// The host's last minute, a second apart, asking Ghostship for a new
    /// point only if the newest is older than a second: any number of viewers
    /// cost one ask a second. `Err` when this Ghostship doesn't offer the view
    /// (an older one), isn't connected, or is being left alone after a failure.
    pub async fn host_live(&self, machine: &str) -> Result<Vec<Reading>, Answer> {
        let known = self
            .checked_machine(machine, FEATURE_HOST_LIVE, "stats")
            .await?;
        let containers_allowed = known.allowed.iter().any(|word| word == "containers");
        let place = self.place(machine);
        let gate = GATES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(place.clone())
            .or_default()
            .clone();
        // Whoever comes next waits here, then finds the sample the first one fetched.
        let _one_at_a_time = gate.lock().await;
        let started = Instant::now();
        {
            let mut all = rings();
            // Hosts nobody is looking at any more.
            all.retain(|_, ring| {
                ring.viewed
                    .is_some_and(|at| started.duration_since(at) < IDLE_DROP)
            });
            // Their gates too, once nobody waits on one.
            GATES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .retain(|key, gate| all.contains_key(key) || Arc::strong_count(gate) > 1);
            let ring = all.entry(place.clone()).or_default();
            ring.viewed = Some(started);
            if let Some((at, why)) = &ring.failed {
                if started.duration_since(*at) < BACKOFF {
                    return Err(why.clone());
                }
                ring.failed = None;
            }
            if ring
                .fetched
                .is_some_and(|at| started.duration_since(at).as_millis() < REUSE_MILLIS)
            {
                return Ok(ring.samples.iter().cloned().collect());
            }
        }
        let asked = self
            .ask_reply_within(machine, ASK_SECONDS, |id| {
                ToGhostship::HostLive(HostLiveRequest {
                    id,
                    at: crate::web::now(),
                })
            })
            .await;
        let mut all = rings();
        let ring = all.entry(place).or_default();
        match asked {
            Ok(Reply::HostLive(live)) => {
                ring.fetched = Some(Instant::now());
                take_answer(ring, &live, containers_allowed);
                Ok(ring.samples.iter().cloned().collect())
            }
            Ok(_) | Err(_) => {
                let why = asked.err().unwrap_or(Answer::NoAnswer);
                ring.failed = Some((Instant::now(), why.clone()));
                Err(why)
            }
        }
    }
}

#[cfg(test)]
#[path = "host_live_tests.rs"]
mod tests;
