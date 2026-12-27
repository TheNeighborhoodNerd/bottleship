//! Scheduled container jobs (containers C4, spec section 12): exactly two
//! kinds, removing unused images and updating in the window. Both run in
//! Bottleship, inside each machine's update window (C2): Ghostship keeps no
//! schedule and no scripts. Each runs once per window opening ("every
//! week" at most once in 6.5 days). The update job only queues every
//! updatable container; C2's runner updates them one at a time, with its
//! skip rules and put-back.

use std::time::Duration;

use ghostship_proto::storage::PruneWhat;
use ghostship_proto::updates::UpdateState;
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::Db;
use crate::events::EventKind;
use crate::machines::update_window::{self, Window};
use crate::machines::{Answer, Hub};

/// The two kinds; the table's `CHECK` allows no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    PruneImages,
    UpdateWindow,
}

impl JobKind {
    pub const ALL: [Self; 2] = [Self::PruneImages, Self::UpdateWindow];

    pub fn key(self) -> &'static str {
        match self {
            Self::PruneImages => "prune_images",
            Self::UpdateWindow => "update_window",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// The allow word the machine must give for this job.
    pub fn word(self) -> &'static str {
        match self {
            Self::PruneImages => "prune",
            Self::UpdateWindow => "update",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Every {
    Day,
    Week,
}

impl Every {
    pub fn key(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            _ => None,
        }
    }
}

/// 6.5 days: a weekly job whose window opens at a slightly different time
/// each week still runs once a week.
pub const WEEK_SECONDS: i64 = 13 * 12 * 3600;

/// Whether a job runs now: its window is open (`window` gives when this
/// opening started), it hasn't run since, and a weekly job last ran at
/// least 6.5 days ago.
pub fn due(every: Every, window: Option<i64>, last_run: Option<i64>, now: i64) -> bool {
    let Some(opened) = window else {
        return false;
    };
    if opened > now {
        return false;
    }
    match last_run {
        None => true,
        Some(last) if last >= opened => false,
        Some(last) => every == Every::Day || now - last >= WEEK_SECONDS,
    }
}

/// When the window open at `now` started, if one is.
pub fn opened_at(window: &Window, now: i64, zone: &jiff::tz::TimeZone) -> Option<i64> {
    update_window::open_at(window, now, zone).map(|end| end - i64::from(window.hours) * 3600)
}

/// A machine's job, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub machine: String,
    pub kind: JobKind,
    pub every: Every,
    pub on: bool,
    pub last_run_at: Option<i64>,
    pub last_result: Option<String>,
}

fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Job>> {
    let kind: String = row.get(1)?;
    let every: String = row.get(2)?;
    let (Some(kind), Some(every)) = (JobKind::from_key(&kind), Every::from_key(&every)) else {
        return Ok(None);
    };
    Ok(Some(Job {
        machine: row.get(0)?,
        kind,
        every,
        on: row.get(3)?,
        last_run_at: row.get(4)?,
        last_result: row.get(5)?,
    }))
}

const COLUMNS: &str = "machine_id, kind, every, enabled, last_run_at, last_result";

/// A machine's jobs (only those ever set).
pub fn of_machine(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Job>> {
    let rows = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM container_jobs WHERE machine_id = ?1 ORDER BY kind"
        ))?
        .query_map([machine], from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().flatten().collect())
}

/// Every job switched on.
pub fn all_on(db: &Connection) -> rusqlite::Result<Vec<Job>> {
    let rows = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM container_jobs WHERE enabled = 1 ORDER BY machine_id, kind"
        ))?
        .query_map([], from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().flatten().collect())
}

/// Switches a job on or off and sets how often (kept when off).
pub fn set(
    db: &Connection,
    machine: &str,
    kind: JobKind,
    on: bool,
    every: Every,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO container_jobs (machine_id, kind, every, enabled) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (machine_id, kind) DO UPDATE SET every = excluded.every,
             enabled = excluded.enabled",
        params![machine, kind.key(), every.key(), on],
    )?;
    Ok(())
}

pub fn note_run(
    db: &Connection,
    machine: &str,
    kind: JobKind,
    at: i64,
    result: &str,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE container_jobs SET last_run_at = ?3, last_result = ?4
         WHERE machine_id = ?1 AND kind = ?2",
        params![machine, kind.key(), at, super::clean(result, 300)],
    )?;
    Ok(())
}

/// The containers on a machine the update job queues: those with a newer
/// image that C2 says can be updated, and that wasn't put back before.
pub fn updatable(db: &Connection, machine: &str) -> rusqlite::Result<Vec<String>> {
    let held = crate::machines::updates::held_back(db, machine)?;
    Ok(crate::machines::updates::all(db)?
        .into_iter()
        .filter(|row| {
            row.machine_id == machine && row.can_update && row.state == UpdateState::Newer
        })
        .filter(|row| !held.contains(&row.container))
        .map(|row| row.container)
        .collect())
}

/// The containers that would be queued but for having been put back, so the
/// job's result can say so.
fn left_out(db: &Connection, machine: &str) -> rusqlite::Result<Vec<String>> {
    let held = crate::machines::updates::held_back(db, machine)?;
    Ok(crate::machines::updates::all(db)?
        .into_iter()
        .filter(|row| {
            row.machine_id == machine && row.can_update && row.state == UpdateState::Newer
        })
        .map(|row| row.container)
        .filter(|name| held.contains(name))
        .collect())
}

pub const LOG_SUBJECT: &str = "Scheduled job";

/// Each minute: every job switched on whose machine's window is open and
/// that hasn't run in this opening runs, one machine at a time.
pub async fn keep_running(db: Db) {
    let mut minutely = tokio::time::interval(Duration::from_secs(60));
    minutely.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        minutely.tick().await;
        let now = crate::web::now();
        let found = db
            .read(move |db| {
                let zone = crate::uptime::maintenance::site_zone(db)?;
                let mut due_now = Vec::new();
                for job in all_on(db)? {
                    let window = update_window::get(db, &job.machine)?;
                    let opened = window
                        .as_ref()
                        .and_then(|window| opened_at(window, now, &zone));
                    if due(job.every, opened, job.last_run_at, now) {
                        due_now.push(job);
                    }
                }
                Ok(due_now)
            })
            .await;
        let due_now = match found {
            Ok(due_now) => due_now,
            Err(error) => {
                eprintln!("Bottleship couldn't read the scheduled jobs: {error}");
                continue;
            }
        };
        let hub = Hub::new(db.clone());
        for job in due_now {
            // An offline machine misses this opening: the next one tries.
            if !hub.is_connected(&job.machine) {
                continue;
            }
            run(&db, &hub, &job).await;
        }
    }
}

/// Runs one job, notes and logs how it went, and alerts on a failure.
pub async fn run(db: &Db, hub: &Hub, job: &Job) {
    let outcome = match job.kind {
        JobKind::PruneImages => match hub
            .prune(
                &job.machine,
                PruneWhat::UnusedImages {
                    untagged_only: false,
                },
            )
            .await
        {
            Ok(pruned) => Ok(super::words::job_pruned(pruned.removed.len(), pruned.freed)),
            Err(answer) => Err(answer_words(&answer)),
        },
        JobKind::UpdateWindow => {
            let (machine, now) = (job.machine.clone(), crate::web::now());
            db.call(move |db| {
                let mut queued: usize = 0;
                for container in updatable(db, &machine)? {
                    if update_window::queue(db, &machine, &container, None, now)? {
                        queued += 1;
                    }
                }
                Ok((queued, left_out(db, &machine)?))
            })
            .await
            .map(|(queued, held)| {
                let mut said = super::words::job_queued(queued);
                if !held.is_empty() {
                    said.push_str(&super::words::job_held(&held));
                }
                said
            })
            .map_err(|error| error.to_string())
        }
    };
    let (machine, kind, at) = (job.machine.clone(), job.kind, crate::web::now());
    let (failed, result) = match outcome {
        Ok(result) => (false, result),
        Err(why) => (true, super::words::job_failed(&why)),
    };
    let recorded = db
        .call(move |db| {
            note_run(db, &machine, kind, at, &result)?;
            let name = crate::machines::get(db, &machine)?
                .map(|machine| machine.name)
                .unwrap_or_default();
            let what = super::words::job_log(kind, &name, &result);
            crate::auth::record_system_change(
                db,
                at,
                crate::auth::Event::SettingChanged,
                LOG_SUBJECT,
                ("", &what),
                None,
            )?;
            if failed {
                let subject: String = format!("{} on {name}", super::words::job_name(kind))
                    .chars()
                    .take(200)
                    .collect();
                crate::events::record(db, EventKind::ContainerJobFailed, &subject, at)?;
            }
            Ok(())
        })
        .await;
    if let Err(error) = recorded {
        eprintln!("Bottleship couldn't record a scheduled job: {error}");
    }
}

fn answer_words(answer: &Answer) -> String {
    crate::machines::words::answer(answer).1
}

/// The last run of a machine's job, if one is stored.
pub fn last_of(db: &Connection, machine: &str, kind: JobKind) -> rusqlite::Result<Option<Job>> {
    let found = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM container_jobs WHERE machine_id = ?1 AND kind = ?2"
        ))?
        .query_row(params![machine, kind.key()], from_row)
        .optional()?;
    Ok(found.flatten())
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
