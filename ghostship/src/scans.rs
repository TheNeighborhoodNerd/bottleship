//! The sweeps' history and "scan now" (Scanopy port, P3 Scan; see
//! `ghostship_proto::scan`). Kept in memory only: a restart forgets it, and a
//! run that was going on when Ghostship stopped is simply gone.
//!
//! Only the host's own `sweep` and `GHOSTSHIP_SUBNET` let any sweep run;
//! Bottleship can ask for one sooner than the hourly schedule, never for
//! other subnets, and never while one runs or within a minute of the last.

use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex};

use ghostship_proto::scan::{MAX_RUNS, ScanPhase, ScanReport, ScanRun, ScanWarning};
use tokio::sync::Notify;

/// The newest run first.
static RUNS: LazyLock<Mutex<VecDeque<ScanRun>>> = LazyLock::new(Mutex::default);
/// Wakes the sweep loop for an asked run.
pub static NOW: LazyLock<Notify> = LazyLock::new(Notify::new);
/// Whether the next run was asked for (cleared when it starts).
/// An asked run waiting to begin, and whether it is a full one.
static ASKED: LazyLock<Mutex<Option<bool>>> = LazyLock::new(Mutex::default);

/// The least time between the start of one run and an asked one.
const MIN_GAP_SECONDS: i64 = 60;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Asks for a run now. False when one is running, started within the last
/// minute, or the host doesn't sweep (`sweeps` false). `full`: the service
/// check follows the sweep (the caller has checked the host allows it).
pub fn ask(sweeps: bool, full: bool) -> bool {
    if !sweeps {
        return false;
    }
    let Ok(runs) = RUNS.lock() else {
        return false;
    };
    if let Some(last) = runs.front()
        && (last.phase.running() || now() - last.started_at < MIN_GAP_SECONDS)
    {
        return false;
    }
    drop(runs);
    if let Ok(mut asked) = ASKED.lock() {
        *asked = Some(full);
    }
    NOW.notify_one();
    true
}

/// A new run begins; returns whether it is a full one (only an asked run
/// can be).
pub fn begin(subnets: &[(std::net::Ipv4Addr, u8)], total: u32) -> bool {
    let asked = ASKED.lock().map(|mut asked| asked.take()).unwrap_or(None);
    let full = asked == Some(true);
    if let Ok(mut runs) = RUNS.lock() {
        runs.push_front(ScanRun {
            started_at: now(),
            finished_at: None,
            asked: asked.is_some(),
            full,
            subnets: subnets
                .iter()
                .map(|(network, prefix)| format!("{network}/{prefix}"))
                .collect(),
            total,
            done: 0,
            found: 0,
            phase: ScanPhase::Scanning,
            warnings: Vec::new(),
        });
        runs.truncate(MAX_RUNS);
    }
    full
}

/// Changes the run going on now.
fn update(change: impl FnOnce(&mut ScanRun)) {
    if let Ok(mut runs) = RUNS.lock()
        && let Some(run) = runs.front_mut()
        && run.phase.running()
    {
        change(run);
    }
}

pub fn progress(done: u32) {
    update(|run| run.done = done.min(run.total));
}

pub fn warn(warning: ScanWarning) {
    update(|run| {
        if !run.warnings.contains(&warning) {
            run.warnings.push(warning);
        }
    });
}

pub fn naming() {
    update(|run| run.phase = ScanPhase::Naming);
}

/// The run ends: `found` devices on its subnets, or failed.
pub fn finish(found: u32, failed: bool) {
    update(|run| {
        run.found = found;
        run.finished_at = Some(now().max(run.started_at));
        run.phase = if failed {
            ScanPhase::Failed
        } else {
            ScanPhase::Complete
        };
    });
}

/// The answer to an ask.
pub fn report(id: u64, at: i64, started: bool, every: u64) -> ScanReport {
    ScanReport {
        id,
        at,
        started,
        every: u32::try_from(every).unwrap_or(u32::MAX),
        runs: RUNS
            .lock()
            .map(|runs| runs.iter().cloned().collect())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_run_is_recorded_from_start_to_end_and_asks_wait_for_it() {
        let subnets = [(std::net::Ipv4Addr::new(192, 168, 1, 0), 24)];
        assert!(
            !ask(false, false),
            "a host that doesn't sweep is never asked"
        );
        assert!(ask(true, true));
        assert!(begin(&subnets, 254), "an asked full run begins full");
        assert!(!ask(true, false), "not while one runs");
        progress(100);
        warn(ScanWarning::SomeUnreachable);
        warn(ScanWarning::SomeUnreachable);
        naming();
        finish(12, false);
        let report = report(7, 1, false, 3600);
        let run = &report.runs[0];
        assert_eq!((run.total, run.done, run.found), (254, 100, 12));
        assert!(
            run.asked && run.full && run.phase == ScanPhase::Complete && run.finished_at.is_some()
        );
        assert_eq!(run.warnings, vec![ScanWarning::SomeUnreachable]);
        assert!(!ask(true, false), "not within a minute of the last start");
    }
}
