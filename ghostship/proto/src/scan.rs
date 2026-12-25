//! Network scans on request, and their history (the Scanopy port, P3 Scan:
//! its discovery sessions, `server/discovery`, <https://github.com/scanopy/scanopy>,
//! AGPL-3.0-only, the same licence as this crate).
//!
//! Ghostship already sweeps its home subnets once an hour when the host
//! allows `sweep` (`ghostship/src/neighbours.rs`). This adds:
//!
//! - [`ScanAsk`]: Bottleship asks for the state of the sweeps, and, with
//!   `start`, for one to begin now (only if none is running);
//! - [`ScanReport`]: the answer, the run going on now (with its progress)
//!   and the last [`MAX_RUNS`] runs, newest first, as Ghostship remembers them.
//!
//! Asked for only of a Ghostship whose Hello lists [`FEATURE_SCAN`]: an
//! unknown message ends an older peer's connection. Nothing in a report
//! names a device: the sweep's findings go to Bottleship as before, in the
//! neighbour table; a run carries only counts, times and subnets.

use serde::{Deserialize, Serialize};

pub const FEATURE_SCAN: &str = "scan_now";
/// The most runs in one report.
pub const MAX_RUNS: usize = 20;
/// The most subnets one run names.
pub const MAX_SUBNETS: usize = 8;
/// The most warnings one run carries.
pub const MAX_WARNINGS: usize = 8;
/// The most addresses one run may cover (eight /22 subnets).
pub const MAX_ADDRESSES: u32 = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanAsk {
    pub id: u64,
    pub at: i64,
    /// Begin a sweep now, unless one is running.
    pub start: bool,
    /// With `start`: a full run, the sweep and then the service check (only
    /// if the host allows `services`). Light, the sweep and names, otherwise.
    #[serde(default, skip_serializing_if = "is_false")]
    pub full: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if hands a reference
fn is_false(value: &bool) -> bool {
    !*value
}

/// The state of the sweeps, as of the ask.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanReport {
    pub id: u64,
    pub at: i64,
    /// Whether the asked start was taken (false when not asked, when one was
    /// already running, or when the host doesn't allow `sweep`).
    pub started: bool,
    /// Newest first; the first may still be running.
    pub runs: Vec<ScanRun>,
    /// Seconds between scheduled sweeps, as the host set them
    /// (`GHOSTSHIP_SWEEP_EVERY`); 0 from an older Ghostship: an hour.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub every: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if hands a reference
fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanPhase {
    /// Sending to each address.
    #[default]
    Scanning,
    /// Asking names for what answered.
    Naming,
    Complete,
    Failed,
}

impl ScanPhase {
    pub fn word(self) -> &'static str {
        match self {
            Self::Scanning => "scanning",
            Self::Naming => "naming",
            Self::Complete => "complete",
            Self::Failed => "failed",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "scanning" => Some(Self::Scanning),
            "naming" => Some(Self::Naming),
            "complete" => Some(Self::Complete),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn running(self) -> bool {
        matches!(self, Self::Scanning | Self::Naming)
    }
}

/// Something that cut a run short or that the person should know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanWarning {
    /// A subnet wider than a /22 was skipped.
    SubnetTooLarge,
    /// The socket for the sweep couldn't be opened.
    NoSocket,
    /// Some addresses couldn't be sent to (no route, a full buffer).
    SomeUnreachable,
    /// Ghostship restarted during the run; it was never finished.
    Interrupted,
}

impl ScanWarning {
    pub fn word(self) -> &'static str {
        match self {
            Self::SubnetTooLarge => "subnet_too_large",
            Self::NoSocket => "no_socket",
            Self::SomeUnreachable => "some_unreachable",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "subnet_too_large" => Some(Self::SubnetTooLarge),
            "no_socket" => Some(Self::NoSocket),
            "some_unreachable" => Some(Self::SomeUnreachable),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }
}

/// One sweep of the machine's subnets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanRun {
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// Started from Bottleship ("Scan now"), not by the hourly schedule.
    pub asked: bool,
    /// A full run: the service check after the sweep and names.
    #[serde(default, skip_serializing_if = "is_false")]
    pub full: bool,
    /// The subnets swept, as `192.168.1.0/24`.
    pub subnets: Vec<String>,
    /// Addresses to send to, and sent to so far.
    pub total: u32,
    pub done: u32,
    /// Devices in the neighbour table on those subnets when the run ended.
    pub found: u32,
    pub phase: ScanPhase,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<ScanWarning>,
}

/// A subnet as Ghostship writes it: an IPv4 network address and a prefix of
/// 8 to 32.
pub fn subnet_ok(text: &str) -> bool {
    let Some((network, prefix)) = text.split_once('/') else {
        return false;
    };
    network.parse::<std::net::Ipv4Addr>().is_ok()
        && prefix.len() <= 2
        && prefix
            .parse::<u8>()
            .is_ok_and(|prefix| (8..=32).contains(&prefix))
}

/// The run as Bottleship keeps it, or `None` if it doesn't add up: times in
/// order, counts within the total, known subnets, few warnings.
pub fn checked(run: &ScanRun, now: i64) -> Option<ScanRun> {
    let sane_time = |at: i64| at > 0 && at <= now + 300;
    if !sane_time(run.started_at)
        || run
            .finished_at
            .is_some_and(|end| !sane_time(end) || end < run.started_at)
        || run.finished_at.is_some() == run.phase.running()
        || run.total > MAX_ADDRESSES
        || run.done > run.total
        || run.found > run.total.max(1) * 2
        || run.subnets.len() > MAX_SUBNETS
        || !run.subnets.iter().all(|subnet| subnet_ok(subnet))
        || run.warnings.len() > MAX_WARNINGS
    {
        return None;
    }
    let mut kept = run.clone();
    kept.warnings.dedup();
    Some(kept)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn run() -> ScanRun {
        ScanRun {
            started_at: 1_000,
            finished_at: Some(1_060),
            asked: true,
            full: false,
            subnets: vec!["192.168.1.0/24".into()],
            total: 254,
            done: 254,
            found: 12,
            phase: ScanPhase::Complete,
            warnings: vec![],
        }
    }

    #[test]
    fn a_finished_run_is_kept() {
        assert_eq!(checked(&run(), 2_000), Some(run()));
    }

    #[test]
    fn a_run_that_does_not_add_up_is_refused() {
        let mut ended_before = run();
        ended_before.finished_at = Some(900);
        let mut over = run();
        over.done = 300;
        let mut running_but_ended = run();
        running_but_ended.phase = ScanPhase::Scanning;
        let mut odd_subnet = run();
        odd_subnet.subnets = vec!["192.168.1.0/33".into()];
        let mut future = run();
        future.started_at = 9_000;
        future.finished_at = None;
        future.phase = ScanPhase::Scanning;
        for bad in [ended_before, over, running_but_ended, odd_subnet, future] {
            assert_eq!(checked(&bad, 2_000), None, "{bad:?}");
        }
    }

    #[test]
    fn words_read_back() {
        for phase in [
            ScanPhase::Scanning,
            ScanPhase::Naming,
            ScanPhase::Complete,
            ScanPhase::Failed,
        ] {
            assert_eq!(ScanPhase::from_word(phase.word()), Some(phase));
        }
        for warning in [
            ScanWarning::SubnetTooLarge,
            ScanWarning::NoSocket,
            ScanWarning::SomeUnreachable,
            ScanWarning::Interrupted,
        ] {
            assert_eq!(ScanWarning::from_word(warning.word()), Some(warning));
        }
        assert!(subnet_ok("10.0.0.0/22") && !subnet_ok("10.0.0.0") && !subnet_ok("x/24"));
    }
}
