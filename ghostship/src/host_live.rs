//! The 1 minute view's readings (see [`ghostship_proto::host_live`]): the
//! quick figures, read when asked and nothing more. This keeps its own
//! earlier readings, apart from the ones the stored readings and alerts are
//! counted from, so a page being open changes nothing there. Nothing runs
//! between asks: if the hub stops asking, so does this.

use std::sync::{LazyLock, Mutex};

use ghostship_proto::host_live::{BASELINE_MILLIS, HostLive, LEAST_MILLIS_BETWEEN};

use crate::config::Settings;
use crate::stats::{Before, read_live};

#[derive(Default)]
struct State {
    before: Before,
    /// The last answer and when it was read, for an ask that comes too soon.
    last: Option<HostLive>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

/// Now, in milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

/// The figures at `at_ms`. An ask within [`LEAST_MILLIS_BETWEEN`] of the last
/// gets the last answer; a pause longer than [`BASELINE_MILLIS`] starts over
/// (the first answer then has `ready` false).
pub fn answer(settings: &Settings, at_ms: i64) -> HostLive {
    let mut state = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    answer_with(&mut state, settings, at_ms)
}

fn answer_with(state: &mut State, settings: &Settings, at_ms: i64) -> HostLive {
    if let Some(last) = &state.last {
        let age = at_ms - last.at_ms;
        if (0..LEAST_MILLIS_BETWEEN).contains(&age) {
            return last.clone();
        }
        if !(0..=BASELINE_MILLIS).contains(&age) {
            state.before = Before::default();
        }
    }
    let (stats, ready) = read_live(settings, &mut state.before, at_ms);
    let live = HostLive {
        at_ms,
        ready,
        stats,
        containers_every: 0,
        containers_at_ms: 0,
    };
    state.last = Some(live.clone());
    live
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn fresh() -> State {
        State {
            before: Before::default(),
            last: None,
        }
    }

    /// `proc` and `sys` sit under `dir`; the fake files go in `dir/proc`.
    fn host(dir: &std::path::Path) -> Settings {
        crate::stats::test_settings(dir)
    }

    fn write_proc(dir: &std::path::Path, user: u64, received: u64) {
        let dir = &dir.join("proc");
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join("stat"),
            format!(
                "cpu  {user} 0 {user} {} 0 0 0 0 0 0\ncpu0 {user} 0 {user} {} 0 0 0 0 0 0\n",
                user * 3,
                user * 3
            ),
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("net")).unwrap();
        std::fs::write(
            dir.join("net/dev"),
            format!(
                "Inter-|   Receive\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets\n  eth0: {received} 1 0 0 0 0 0 0 {received} 1 0 0 0 0 0 0\n"
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("meminfo"),
            "MemTotal: 1000 kB\nMemAvailable: 400 kB\nCached: 100 kB\n",
        )
        .unwrap();
        std::fs::write(dir.join("loadavg"), "0.5 0.4 0.3 1/100 5\n").unwrap();
        std::fs::write(dir.join("uptime"), "100.0 50.0\n").unwrap();
    }

    #[test]
    fn the_first_answer_is_not_ready_and_the_next_gives_speeds_over_the_real_time() {
        let dir = tempfile::tempdir().unwrap();
        let settings = host(dir.path());
        let mut state = fresh();
        write_proc(dir.path(), 100, 1_000);
        let first = answer_with(&mut state, &settings, 10_000);
        assert!(!first.ready);
        assert!(first.stats.network.is_empty());
        write_proc(dir.path(), 200, 3_000);
        // Half a second later: 2000 bytes in 500 ms is 4000 a second.
        let second = answer_with(&mut state, &settings, 10_500);
        assert!(second.ready);
        assert_eq!(second.stats.network[0].receive, 4_000);
        assert!(second.stats.cpu_percent > 0.0);
    }

    #[test]
    fn an_ask_too_soon_gets_the_last_answer_and_reads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let settings = host(dir.path());
        let mut state = fresh();
        write_proc(dir.path(), 100, 1_000);
        let first = answer_with(&mut state, &settings, 10_000);
        write_proc(dir.path(), 900, 9_000);
        let again = answer_with(&mut state, &settings, 10_100);
        assert_eq!(again, first);
    }

    #[test]
    fn a_long_pause_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let settings = host(dir.path());
        let mut state = fresh();
        write_proc(dir.path(), 100, 1_000);
        answer_with(&mut state, &settings, 10_000);
        write_proc(dir.path(), 200, 3_000);
        answer_with(&mut state, &settings, 11_000);
        write_proc(dir.path(), 300, 5_000);
        let after = answer_with(&mut state, &settings, 60_000);
        assert!(
            !after.ready,
            "speeds over fifty seconds are not a live figure"
        );
        assert!(after.stats.network.is_empty());
    }

    #[test]
    fn nothing_slow_is_part_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = host(dir.path());
        settings.allowed = vec![
            "stats".into(),
            "drives".into(),
            "containers".into(),
            "disks".into(),
        ];
        write_proc(dir.path(), 100, 1_000);
        let mut state = fresh();
        let live = answer_with(&mut state, &settings, 1_000);
        assert!(live.stats.drives.is_empty());
        assert!(live.stats.container_usage.is_empty());
        assert!(live.stats.disks.is_empty());
        assert!(live.stats.pools.is_empty());
        assert!(live.stats.checks.is_empty());
    }

    #[test]
    fn the_stored_readings_baseline_is_not_touched() {
        let dir = tempfile::tempdir().unwrap();
        let settings = host(dir.path());
        write_proc(dir.path(), 100, 1_000);
        let mut stored = Before::default();
        crate::stats::read(&settings, &mut stored, 50);
        let kept = format!("{stored:?}");
        let mut state = fresh();
        answer_with(&mut state, &settings, 10_000);
        write_proc(dir.path(), 200, 2_000);
        answer_with(&mut state, &settings, 11_000);
        assert_eq!(format!("{stored:?}"), kept);
    }
}
