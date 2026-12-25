//! A weekly update window per machine, and the updates queued for it
//! (containers C2 task 14, spec 4.4). Kept in Bottleship, which already
//! keeps time, alerts and Activity: a queued update waits while Bottleship
//! is down. Times are in the site's time zone; a start that doesn't exist
//! that night (spring forward) starts at the first minute after the gap,
//! and one that happens twice (fall back) starts at the first.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use ghostship_proto::ContainerAction;
use jiff::Timestamp;
use jiff::civil::{Date, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use rusqlite::{Connection, OptionalExtension};

use super::live::{Answer, Hub};
use super::words;
use crate::auth::{AccountId, Event, Record};
use crate::db::Db;

/// The most hours a window lasts.
pub const MAX_HOURS: u8 = 12;
/// How far ahead the next window is looked for.
const LOOK_AHEAD_DAYS: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Bit 0 is Monday, bit 6 Sunday.
    pub days: u8,
    pub start_minute: u16,
    pub hours: u8,
}

impl Window {
    /// A window as a form gives it, checked.
    pub fn checked(days: u8, start_minute: u16, hours: u8) -> Result<Window, &'static str> {
        if days & 0x7f == 0 {
            return Err(words::WINDOW_NEEDS_DAY);
        }
        if start_minute >= 24 * 60 || hours == 0 || hours > MAX_HOURS {
            return Err(words::WINDOW_BAD_TIME);
        }
        Ok(Window {
            days: days & 0x7f,
            start_minute,
            hours,
        })
    }

    fn picks(&self, date: Date) -> bool {
        let day = date.weekday().to_monday_zero_offset();
        u8::try_from(day).is_ok_and(|day| self.days & (1 << day) != 0)
    }
}

/// When the window starting on `date` starts, as a time (see the module's
/// note on clock changes).
fn start_on(date: Date, start_minute: u16, zone: &TimeZone) -> Option<Timestamp> {
    let hour = i8::try_from(start_minute / 60).ok()?;
    let minute = i8::try_from(start_minute % 60).ok()?;
    let local = date.to_datetime(Time::new(hour, minute, 0, 0).ok()?);
    match zone.to_ambiguous_timestamp(local).offset() {
        AmbiguousOffset::Unambiguous { offset } | AmbiguousOffset::Fold { before: offset, .. } => {
            offset.to_timestamp(local).ok()
        }
        AmbiguousOffset::Gap { before, .. } => {
            // Read with the offset before the gap, it lands after the
            // change; the change itself is the first minute that exists.
            let after = before.to_timestamp(local).ok()?;
            zone.preceding(after)
                .next()
                .map(|change| change.timestamp())
        }
    }
}

fn date_of(at: i64, zone: &TimeZone) -> Option<Date> {
    Some(
        Timestamp::from_second(at)
            .ok()?
            .to_zoned_datetime(zone.clone())
            .date(),
    )
}

/// The end of the window open at `at`, if one is (one started yesterday
/// evening still counts).
pub fn open_at(window: &Window, at: i64, zone: &TimeZone) -> Option<i64> {
    let today = date_of(at, zone)?;
    let length = i64::from(window.hours) * 3600;
    [today.yesterday().ok()?, today]
        .into_iter()
        .filter(|date| window.picks(*date))
        .filter_map(|date| start_on(date, window.start_minute, zone))
        .map(|start| (start.as_second(), start.as_second() + length))
        .find(|(start, end)| *start <= at && at < *end)
        .map(|(_, end)| end)
}

/// When the next window starts after `at`, within eight days.
pub fn next_open(window: &Window, at: i64, zone: &TimeZone) -> Option<i64> {
    let today = date_of(at, zone)?;
    (0..=LOOK_AHEAD_DAYS)
        .filter_map(|days| today.checked_add(jiff::Span::new().days(days)).ok())
        .filter(|date| window.picks(*date))
        .filter_map(|date| start_on(date, window.start_minute, zone))
        .map(|start| start.as_second())
        .find(|start| *start > at)
}

/// A time as the pages show a window: "Sat 03:00".
pub fn shown(at: i64, zone: &TimeZone) -> String {
    Timestamp::from_second(at)
        .map(|at| {
            at.to_zoned_datetime(zone.clone())
                .strftime("%a %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

pub fn get(db: &Connection, machine: &str) -> rusqlite::Result<Option<Window>> {
    db.query_row(
        "SELECT days, start_minute, hours FROM update_windows WHERE machine_id = ?1",
        [machine],
        |row| {
            Ok(Window {
                days: row.get(0)?,
                start_minute: row.get(1)?,
                hours: row.get(2)?,
            })
        },
    )
    .optional()
}

pub fn set(db: &Connection, machine: &str, window: &Window) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO update_windows (machine_id, days, start_minute, hours) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (machine_id) DO UPDATE SET days = ?2, start_minute = ?3, hours = ?4",
        rusqlite::params![machine, window.days, window.start_minute, window.hours],
    )?;
    Ok(())
}

pub fn clear(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM update_windows WHERE machine_id = ?1",
        [machine],
    )?;
    Ok(())
}

/// Queues an update; `false` when that container already has one waiting
/// or running.
pub fn queue(
    db: &Connection,
    machine: &str,
    container: &str,
    account: Option<AccountId>,
    now: i64,
) -> rusqlite::Result<bool> {
    let added = db.execute(
        "INSERT OR IGNORE INTO queued_updates (machine_id, container, queued_by, queued_at, state)
         VALUES (?1, ?2, ?3, ?4, 'waiting')",
        rusqlite::params![machine, container, account.map(AccountId::get), now],
    )?;
    Ok(added == 1)
}

/// Cancels a waiting update on that machine; `false` if there is none.
pub fn cancel(db: &Connection, id: i64, machine: &str, now: i64) -> rusqlite::Result<bool> {
    let changed = db.execute(
        "UPDATE queued_updates SET state = 'cancelled', finished_at = ?3
         WHERE id = ?1 AND machine_id = ?2 AND state = 'waiting'",
        rusqlite::params![id, machine, now],
    )?;
    Ok(changed == 1)
}

/// One update waiting for its machine's window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub id: i64,
    pub container: String,
    pub queued_by: Option<AccountId>,
    pub queued_at: i64,
    pub missed: bool,
}

/// A machine's waiting updates, oldest first.
pub fn waiting(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Queued>> {
    let mut statement = db.prepare(
        "SELECT id, container, queued_by, queued_at, missed FROM queued_updates
         WHERE machine_id = ?1 AND state = 'waiting' ORDER BY queued_at, id",
    )?;
    let rows = statement.query_map([machine], |row| {
        Ok(Queued {
            id: row.get(0)?,
            container: row.get(1)?,
            queued_by: row.get::<_, Option<i64>>(2)?.map(AccountId::new),
            queued_at: row.get(3)?,
            missed: row.get(4)?,
        })
    })?;
    rows.collect()
}

fn finish(db: &Connection, id: i64, state: &str, outcome: &str, now: i64) -> rusqlite::Result<()> {
    let outcome: String = words::redact(outcome).chars().take(300).collect();
    db.execute(
        "UPDATE queued_updates SET state = ?2, outcome = ?3, finished_at = ?4 WHERE id = ?1",
        rusqlite::params![id, state, outcome, now],
    )?;
    Ok(())
}

/// Machines with a window and something waiting.
fn due(db: &Connection) -> rusqlite::Result<Vec<(String, Window)>> {
    let mut statement = db.prepare(
        "SELECT w.machine_id, w.days, w.start_minute, w.hours FROM update_windows w
         WHERE EXISTS (SELECT 1 FROM queued_updates q WHERE q.machine_id = w.machine_id AND q.state = 'waiting')",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            Window {
                days: row.get(1)?,
                start_minute: row.get(2)?,
                hours: row.get(3)?,
            },
        ))
    })?;
    rows.collect()
}

/// Why a queued item may not be sent now, if it may not: the machine
/// doesn't allow update any more, or a Co-Admin queued it on a machine the
/// Admin added.
fn refusal(db: &Connection, machine: &str, item: &Queued) -> rusqlite::Result<Option<String>> {
    let Some(found) = super::get(db, machine)? else {
        return Ok(Some(words::NOT_CONNECTED.to_string()));
    };
    if !found.allowed.iter().any(|word| word == "update") {
        return Ok(Some(words::not_allowed("update")));
    }
    if let Some(account) = item.queued_by
        && crate::auth::co_admin_name(db, account)?.is_some()
        && super::made_by_owner(db, machine)? == Some(true)
    {
        return Ok(Some(words::LOGS_OWNER_ONLY.to_string()));
    }
    Ok(None)
}

/// Machines whose queue is being worked now (one worker each).
static WORKING: std::sync::LazyLock<Mutex<HashSet<String>>> =
    std::sync::LazyLock::new(Mutex::default);

/// Every minute: each machine whose window is open, connected, runs its
/// waiting updates one at a time until the window ends. Waiting updates on
/// a machine that is offline in its window are marked missed and keep
/// waiting.
pub async fn keep_running(db: Db) {
    // Anything left running when Bottleship stopped waits again.
    let reset = db
        .call(|db| {
            db.execute(
                "UPDATE queued_updates SET state = 'waiting' WHERE state = 'running'",
                [],
            )
            .map(|_| ())
        })
        .await;
    if let Err(error) = reset {
        eprintln!("Bottleship couldn't reset the update queue: {error}");
    }
    let mut minutely = tokio::time::interval(Duration::from_secs(60));
    minutely.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        minutely.tick().await;
        let now = crate::web::now();
        let found = db
            .read(|db| Ok((crate::uptime::maintenance::site_zone(db)?, due(db)?)))
            .await;
        let (zone, due) = match found {
            Ok(found) => found,
            Err(error) => {
                eprintln!("Bottleship couldn't read the update windows: {error}");
                continue;
            }
        };
        let hub = Hub::new(db.clone());
        for (machine, window) in due {
            let Some(end) = open_at(&window, now, &zone) else {
                continue;
            };
            if !hub.is_connected(&machine) {
                let id = machine.clone();
                let marked = db
                    .call(move |db| {
                        db.execute(
                            "UPDATE queued_updates SET missed = 1 WHERE machine_id = ?1 AND state = 'waiting'",
                            [id],
                        )
                        .map(|_| ())
                    })
                    .await;
                if let Err(error) = marked {
                    eprintln!("Bottleship couldn't mark a missed window: {error}");
                }
                continue;
            }
            let started = WORKING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(machine.clone());
            if !started {
                continue;
            }
            let (hub, db) = (hub.clone(), db.clone());
            tokio::spawn(async move {
                work_queue(&hub, &db, &machine, end).await;
                WORKING
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&machine);
            });
        }
    }
}

/// Runs a machine's waiting updates, oldest first, until none is left or
/// the window ends.
async fn work_queue(hub: &Hub, db: &Db, machine: &str, end: i64) {
    while crate::web::now() < end {
        let id = machine.to_string();
        let next = db
            .read(move |db| {
                let Some(item) = waiting(db, &id)?.into_iter().next() else {
                    return Ok(None);
                };
                let refused = refusal(db, &id, &item)?;
                let name = super::get(db, &id)?.map(|m| m.name).unwrap_or_default();
                Ok(Some((item, refused, name)))
            })
            .await;
        let (item, refused, name) = match next {
            Ok(Some(next)) => next,
            Ok(None) => return,
            Err(error) => {
                eprintln!("Bottleship couldn't read the update queue: {error}");
                return;
            }
        };
        let (state, outcome) = if let Some(why) = refused {
            ("refused", why)
        } else {
            let id = item.id;
            let marked = db
                .call(move |db| {
                    db.execute(
                        "UPDATE queued_updates SET state = 'running', missed = 0 WHERE id = ?1 AND state = 'waiting'",
                        [id],
                    )
                })
                .await;
            if !matches!(marked, Ok(1)) {
                // Cancelled meanwhile.
                continue;
            }
            match hub
                .act_and_wait(machine, ContainerAction::Update, &item.container)
                .await
            {
                Answer::Done(said) => ("done", said),
                Answer::Refused(why) => ("refused", why),
                Answer::NoAnswer | Answer::NotConnected => {
                    ("refused", words::NO_ANSWER_WINDOW.to_string())
                }
            }
        };
        let what = words::window_log(&item.container, state, &outcome);
        let (id, who, now) = (item.id, item.queued_by, crate::web::now());
        let recorded = db
            .call(move |db| {
                finish(db, id, state, &outcome, now)?;
                let entry = Record::new(Event::SettingChanged, who, None)
                    .subject(words::LOG_SUBJECT)
                    .change(&name, &what);
                crate::auth::record(db, now, entry)
            })
            .await;
        if let Err(error) = recorded {
            eprintln!("Bottleship couldn't record a queued update: {error}");
            return;
        }
    }
}

#[cfg(test)]
#[path = "update_window_tests.rs"]
mod tests;
