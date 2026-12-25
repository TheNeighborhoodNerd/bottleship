//! The host's figures right now, asked about once a second while somebody
//! looks at a host's 1 minute view. Nothing here is stored by either side,
//! and the slow readings (drive health, services, graphics cards that need a
//! program run) are never part of it. Container use is, when the host allows
//! `containers`: read apart from the host's figures, every few seconds
//! (see [`HostLive::containers_every`]), never holding the host's figures up.
use serde::{Deserialize, Serialize};

use crate::Stats;

/// Listed in Hello by a Ghostship that answers [`HostLiveRequest`]; needs `stats`.
pub const FEATURE_HOST_LIVE: &str = "host_live";

/// Two asks nearer than this get the last answer again (a hub that asks
/// faster, or two hubs, cannot make Ghostship read more than about twice a second).
pub const LEAST_MILLIS_BETWEEN: i64 = 400;
/// What one container costs the engine to read once, in milliseconds
/// (measured on Docker and Podman at 1.3 to 2 ms; this is the margin).
pub const CONTAINER_READ_MILLIS: u64 = 3;
/// The engine time the container rounds may take out of each second, in
/// milliseconds: a round is spaced so that its cost stays under this.
pub const CONTAINER_BUDGET_MILLIS: u64 = 50;

/// Seconds between container rounds for `running` containers: at least 1,
/// and more as the count grows (16 containers every second, 80 every 5).
#[must_use]
pub fn containers_every_seconds(running: usize) -> u32 {
    let cost = u64::try_from(running)
        .unwrap_or(u64::MAX)
        .saturating_mul(CONTAINER_READ_MILLIS);
    u32::try_from(cost.div_ceil(CONTAINER_BUDGET_MILLIS).max(1)).unwrap_or(u32::MAX)
}

/// A live baseline older than this is dropped: the first answer after a pause
/// is [`HostLive::ready`] false, since a rate needs two readings close together.
pub const BASELINE_MILLIS: i64 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostLiveRequest {
    pub id: u64,
    pub at: i64,
}

/// One reading for the 1 minute view. `stats` carries only the figures read
/// from `/proc` and `/sys` (processor, cores, memory, swap, load, network and
/// disk speed, temperatures, fans, batteries, AMD cards); everything else
/// in it is empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostLive {
    /// When it was read, in milliseconds.
    pub at_ms: i64,
    /// False when there was no earlier reading close enough to give speeds:
    /// the figures that are speeds are empty then and must not be drawn as zero.
    pub ready: bool,
    pub stats: Stats,
    /// Seconds between container readings, 0 when containers are not read
    /// (not allowed, or no engine). `stats.container_usage` is the newest
    /// round, empty until two rounds have been read.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub containers_every: u32,
    /// When that round was read, in milliseconds (0 without one). Equal in
    /// two answers means the same round.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub containers_at_ms: i64,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_are_spaced_by_the_count() {
        assert_eq!(containers_every_seconds(0), 1);
        assert_eq!(containers_every_seconds(16), 1);
        assert_eq!(containers_every_seconds(17), 2);
        assert_eq!(containers_every_seconds(50), 3);
        assert_eq!(containers_every_seconds(80), 5);
    }
}
