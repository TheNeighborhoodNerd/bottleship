//! Network → Scan's data (Scanopy port, P3): each sweep a machine's
//! Ghostship ran, from its answers to [`ScanAsk`], and "Scan now".
//!
//! Follows Scanopy's discovery sessions (`server/discovery`,
//! <https://github.com/scanopy/scanopy>, AGPL-3.0-only): a run has a phase,
//! progress, what it found, when it began and ended, and warnings. Unlike
//! Scanopy, there is no scan job to set up: a machine sweeps the subnets its
//! host gave it (`GHOSTSHIP_SUBNET`, with `sweep` allowed) once an hour, and
//! Bottleship can only ask for that sweep sooner.

use std::sync::atomic::{AtomicU64, Ordering};

use ghostship_proto::scan::{
    MAX_RUNS, ScanAsk, ScanPhase, ScanReport, ScanRun, ScanWarning, checked,
};
use ghostship_proto::{KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

/// Ask ids, apart from the others' (`vms` 9 << 60, switch ports 7 << 60, …).
static NEXT_ID: AtomicU64 = AtomicU64::new(11 << 59);

/// The most runs kept for one machine.
pub const KEEP_RUNS: i64 = 200;

/// When each machine was last asked from the Scan tab.
static ASKED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, i64>>> =
    std::sync::LazyLock::new(Default::default);

/// Whether the Scan tab may ask this machine for its runs now: at most once
/// every `seconds` (notes it).
pub fn may_ask(machine: &str, now: i64, seconds: i64) -> bool {
    let Ok(mut asked) = ASKED.lock() else {
        return false;
    };
    asked.retain(|_, at| *at > now - 120);
    if asked.get(machine).is_some_and(|at| *at > now - seconds) {
        return false;
    }
    asked.insert(machine.to_string(), now);
    true
}

/// Each machine's sweep pace, as its Ghostship last said.
/// shortcut: kept in memory only, so it shows a few seconds after a restart
/// (the tab asks every connected machine at once); store it if that shows.
static EVERY: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, u32>>> =
    std::sync::LazyLock::new(Default::default);

/// The fewest and most seconds a sweep pace can be (Ghostship's own range).
const EVERY_RANGE: std::ops::RangeInclusive<u32> = 15 * 60..=24 * 3600;

fn remember_every(machine: &str, every: u32) {
    if let Ok(mut known) = EVERY.lock() {
        if EVERY_RANGE.contains(&every) {
            known.insert(machine.to_string(), every);
        } else {
            known.remove(machine);
        }
    }
}

/// Seconds between a machine's scheduled sweeps, if its Ghostship said.
pub fn every(machine: &str) -> Option<u32> {
    EVERY.lock().ok()?.get(machine).copied()
}

/// What Ghostship said to a "Scan now".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Started,
    /// A run is going.
    Busy,
    /// The last run began under a minute ago.
    Recent,
    /// Its host doesn't sweep (any more).
    Refused,
}

/// Answers to asks, by ask id, until read; only the last few.
static OUTCOMES: std::sync::LazyLock<std::sync::Mutex<std::collections::VecDeque<(u64, Outcome)>>> =
    std::sync::LazyLock::new(Default::default);

fn remember_outcome(report: &ScanReport, now: i64) {
    let last = report.runs.first();
    let outcome = if report.started {
        Outcome::Started
    } else if last.is_some_and(|run| run.phase.running()) {
        Outcome::Busy
    } else if last.is_some_and(|run| now - run.started_at < 70) {
        Outcome::Recent
    } else {
        Outcome::Refused
    };
    if let Ok(mut outcomes) = OUTCOMES.lock() {
        outcomes.push_front((report.id, outcome));
        outcomes.truncate(32);
    }
}

/// What the answer to ask `id` said, once it has come.
pub fn outcome(id: u64) -> Option<Outcome> {
    let outcomes = OUTCOMES.lock().ok()?;
    outcomes
        .iter()
        .find(|(asked, _)| *asked == id)
        .map(|(_, outcome)| *outcome)
}

/// A new ask; with `start`, "Scan now" (`full`: then the service check too).
/// Its answer is taken only for its id.
pub fn request(now: i64, start: bool, full: bool) -> (u64, ToGhostship) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let full = start && full;
    (
        id,
        ToGhostship::ScanAsk(ScanAsk {
            id,
            at: now,
            start,
            full,
        }),
    )
}

fn words(list: &[ScanWarning]) -> String {
    list.iter()
        .map(|warning| warning.word())
        .collect::<Vec<_>>()
        .join(",")
}

/// Keeps a machine's report: each checked run is added or brought up to
/// date; a run kept as still going that the report no longer lists ended
/// with Ghostship (it restarted): failed, `interrupted`. False when the
/// machine or its key is no longer the one paired.
pub fn record(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    report: &ScanReport,
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    let paired: Option<String> = transaction
        .query_row(
            "SELECT id FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| row.get(0),
        )
        .optional()?;
    if paired.is_none() {
        return Ok(false);
    }
    remember_every(machine, report.every);
    remember_outcome(report, now);
    let runs: Vec<ScanRun> = report
        .runs
        .iter()
        .take(MAX_RUNS)
        .filter_map(|run| checked(run, now))
        .collect();
    for run in &runs {
        transaction.execute(
            "INSERT INTO scan_runs
                (machine, started_at, finished_at, asked, subnets, total, done, found,
                 phase, warnings, updated, full)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT (machine, started_at) DO UPDATE SET
                finished_at = excluded.finished_at, total = excluded.total,
                done = excluded.done, found = excluded.found, phase = excluded.phase,
                warnings = excluded.warnings, updated = excluded.updated
             WHERE scan_runs.phase IN ('scanning', 'naming')",
            rusqlite::params![
                machine,
                run.started_at,
                run.finished_at,
                run.asked,
                run.subnets.join(","),
                run.total,
                run.done,
                run.found,
                run.phase.word(),
                words(&run.warnings),
                now,
                run.full,
            ],
        )?;
    }
    // Runs left going that this report doesn't list (only when it lists
    // anything, so an empty answer never ends a run).
    if let Some(oldest) = runs.iter().map(|run| run.started_at).min() {
        let listed: Vec<i64> = runs.iter().map(|run| run.started_at).collect();
        let mut statement = transaction.prepare(
            "SELECT started_at FROM scan_runs
             WHERE machine = ?1 AND phase IN ('scanning', 'naming') AND started_at >= ?2",
        )?;
        let open: Vec<i64> = statement
            .query_map((machine, oldest), |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        drop(statement);
        for started_at in open.into_iter().filter(|at| !listed.contains(at)) {
            transaction.execute(
                "UPDATE scan_runs SET phase = 'failed', finished_at = MAX(updated, started_at),
                    warnings = CASE warnings WHEN '' THEN 'interrupted' ELSE warnings || ',interrupted' END
                 WHERE machine = ?1 AND started_at = ?2",
                (machine, started_at),
            )?;
        }
    }
    transaction.execute(
        "DELETE FROM scan_runs WHERE machine = ?1 AND started_at NOT IN
            (SELECT started_at FROM scan_runs WHERE machine = ?1
             ORDER BY started_at DESC LIMIT ?2)",
        (machine, KEEP_RUNS),
    )?;
    transaction.commit()?;
    Ok(true)
}

/// A kept run, with its machine's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub machine: String,
    pub machine_name: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub asked: bool,
    /// The service check followed the sweep ("Full scan").
    pub full: bool,
    pub subnets: Vec<String>,
    pub total: u32,
    pub done: u32,
    pub found: u32,
    pub phase: ScanPhase,
    pub warnings: Vec<ScanWarning>,
    /// When the last report about it came.
    pub updated: i64,
}

impl Run {
    /// How long it took, or has taken so far.
    pub fn seconds(&self, now: i64) -> i64 {
        (self.finished_at.unwrap_or(now) - self.started_at).max(0)
    }

    /// Progress in percent (sent of the addresses to send to).
    pub fn percent(&self) -> u32 {
        if self.total == 0 {
            return if self.phase.running() { 0 } else { 100 };
        }
        let share = u64::from(self.done) * 100 / u64::from(self.total);
        u32::try_from(share).unwrap_or(100)
    }

    /// Seconds left while sending, at the sweep's pace (50 a second).
    pub fn seconds_left(&self) -> Option<u32> {
        (self.phase == ScanPhase::Scanning).then(|| self.total.saturating_sub(self.done) / 50)
    }
}

/// The newest runs of every machine, at most `limit`.
pub fn list(db: &Connection, limit: usize) -> rusqlite::Result<Vec<Run>> {
    let mut statement = db.prepare(
        "SELECT r.machine, m.name, r.started_at, r.finished_at, r.asked, r.subnets, r.total,
                r.done, r.found, r.phase, r.warnings, r.updated, r.full
         FROM scan_runs r JOIN machines m ON m.id = r.machine
         ORDER BY r.started_at DESC, m.name LIMIT ?1",
    )?;
    let rows = statement.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
        let split = |text: String| -> Vec<String> {
            text.split(',')
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect()
        };
        let phase: String = row.get(9)?;
        let warnings: String = row.get(10)?;
        Ok(Run {
            machine: row.get(0)?,
            machine_name: row.get(1)?,
            started_at: row.get(2)?,
            finished_at: row.get(3)?,
            asked: row.get(4)?,
            full: row.get(12)?,
            subnets: split(row.get(5)?),
            total: row.get(6)?,
            done: row.get(7)?,
            found: row.get(8)?,
            phase: ScanPhase::from_word(&phase).unwrap_or(ScanPhase::Failed),
            warnings: warnings
                .split(',')
                .filter_map(ScanWarning::from_word)
                .collect(),
            updated: row.get(11)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn db_with_machine() -> (Connection, String, [u8; KEY_LEN]) {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let (id, _) = crate::machines::add(&db, "Server", 0).unwrap().unwrap();
        let key = [7u8; KEY_LEN];
        db.execute(
            "UPDATE machines SET ghostship_key = ?2, allowed = 'devices,sweep' WHERE id = ?1",
            (&id, key.as_slice()),
        )
        .unwrap();
        (db, id, key)
    }

    fn run(started_at: i64, phase: ScanPhase, done: u32) -> ScanRun {
        ScanRun {
            started_at,
            finished_at: (!phase.running()).then_some(started_at + 10),
            asked: true,
            full: true,
            subnets: vec!["192.168.1.0/24".into()],
            total: 254,
            done,
            found: 9,
            phase,
            warnings: vec![],
        }
    }

    fn report(runs: Vec<ScanRun>) -> ScanReport {
        ScanReport {
            id: 1,
            at: 2_000,
            started: false,
            runs,
            every: 1800,
        }
    }

    #[test]
    fn a_running_scan_is_updated_then_kept_as_finished() {
        let (db, id, key) = db_with_machine();
        assert!(
            record(
                &db,
                &id,
                &key,
                &report(vec![run(1_000, ScanPhase::Scanning, 50)]),
                1_005
            )
            .unwrap()
        );
        let listed = list(&db, 10).unwrap();
        assert_eq!(
            (
                listed[0].done,
                listed[0].phase,
                listed[0].machine_name.as_str()
            ),
            (50, ScanPhase::Scanning, "Server")
        );
        assert!(
            record(
                &db,
                &id,
                &key,
                &report(vec![run(1_000, ScanPhase::Complete, 254)]),
                1_020
            )
            .unwrap()
        );
        let listed = list(&db, 10).unwrap();
        assert_eq!(
            (listed[0].done, listed[0].phase, listed[0].percent()),
            (254, ScanPhase::Complete, 100)
        );
        // A finished run is never rewritten.
        assert!(
            record(
                &db,
                &id,
                &key,
                &report(vec![run(1_000, ScanPhase::Scanning, 3)]),
                1_030
            )
            .unwrap()
        );
        assert_eq!(list(&db, 10).unwrap()[0].phase, ScanPhase::Complete);
    }

    #[test]
    fn a_run_ghostship_forgot_ends_as_interrupted() {
        let (db, id, key) = db_with_machine();
        record(
            &db,
            &id,
            &key,
            &report(vec![run(1_000, ScanPhase::Scanning, 50)]),
            1_005,
        )
        .unwrap();
        // Ghostship restarted: its next report knows only a newer run.
        record(
            &db,
            &id,
            &key,
            &report(vec![
                run(1_500, ScanPhase::Complete, 254),
                run(990, ScanPhase::Complete, 254),
            ]),
            1_600,
        )
        .unwrap();
        let old = list(&db, 10)
            .unwrap()
            .into_iter()
            .find(|run| run.started_at == 1_000)
            .unwrap();
        assert_eq!(old.phase, ScanPhase::Failed);
        assert_eq!(old.warnings, vec![ScanWarning::Interrupted]);
    }

    #[test]
    fn a_wrong_key_or_a_bad_run_keeps_nothing() {
        let (db, id, _) = db_with_machine();
        assert!(
            !record(
                &db,
                &id,
                &[1u8; KEY_LEN],
                &report(vec![run(1_000, ScanPhase::Complete, 254)]),
                1_100
            )
            .unwrap()
        );
        let (db, id, key) = db_with_machine();
        let mut bad = run(1_000, ScanPhase::Complete, 254);
        bad.done = 999;
        record(&db, &id, &key, &report(vec![bad]), 1_100).unwrap();
        assert!(list(&db, 10).unwrap().is_empty());
        assert_eq!(
            every(&id),
            Some(1800),
            "the pace is kept even when no run is"
        );
    }

    #[test]
    fn a_scan_now_answer_says_why_it_did_not_start() {
        let said = |id: u64, started: bool, runs: Vec<ScanRun>, now: i64| {
            let mut answer = report(runs);
            (answer.id, answer.started) = (id, started);
            remember_outcome(&answer, now);
            outcome(id)
        };
        let over = run(1_000, ScanPhase::Complete, 254);
        assert_eq!(
            said(90_001, true, vec![over.clone()], 5_000),
            Some(Outcome::Started)
        );
        assert_eq!(
            said(
                90_002,
                false,
                vec![run(4_990, ScanPhase::Scanning, 10)],
                5_000
            ),
            Some(Outcome::Busy)
        );
        assert_eq!(
            said(
                90_003,
                false,
                vec![run(4_950, ScanPhase::Complete, 254)],
                5_000
            ),
            Some(Outcome::Recent)
        );
        assert_eq!(
            said(90_004, false, vec![over], 5_000),
            Some(Outcome::Refused)
        );
        assert_eq!(outcome(90_005), None, "an ask not answered yet");
    }

    #[test]
    fn asks_are_spaced() {
        assert!(may_ask("spaced", 100, 5));
        assert!(!may_ask("spaced", 103, 5));
        assert!(may_ask("spaced", 106, 5));
        assert!(matches!(
            request(1, true, true).1,
            ToGhostship::ScanAsk(ScanAsk {
                start: true,
                full: true,
                ..
            })
        ));
    }
}
