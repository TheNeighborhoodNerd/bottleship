//! "Update Ghostship": each host's update of its own Ghostship, kept in the
//! database. The host is away in the middle of it, and Bottleship may be
//! restarted meanwhile, so nothing that has to be true later lives only in
//! memory.
//!
//! One press is a run of one or more hosts, done in order, each only after
//! the one before ended well. What the host itself reports always wins over
//! what Bottleship worked out by waiting.

use ghostship_proto::progress::Step;
use ghostship_proto::self_update::{Blocked, Ended, Outcome, RunsAs, Status};
use rusqlite::{Connection, OptionalExtension, Row};
use serde::Serialize;

/// How long a host may be off the line during its update. Its own helper
/// gives the new Ghostship five minutes, then puts the old one back.
pub const AWAY_SECONDS: i64 = 10 * 60;
/// How long an update may take in all, a slow download included. After that
/// it isn't called "updating" any more, even with the host on the line.
pub const MOST_SECONDS: i64 = 60 * 60;
/// How long an update that ended is kept.
pub const KEPT_DAYS: i64 = 30;

const LOST: &str = "lost";
const REFUSED: &str = "refused";
const NOT_ASKED: &str = "not_asked";

/// How one ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// As the host itself reported.
    Host(Ended),
    /// The host said no, and why.
    Refused(Blocked),
    /// It wasn't on the line when its turn came.
    NotAsked,
    /// Nothing heard in time. The host's own report takes its place when it
    /// comes.
    Lost,
}

impl End {
    /// The next host of the run may be asked.
    pub fn went_well(self) -> bool {
        matches!(self, Self::Host(Ended::Updated | Ended::AlreadyNewest))
    }

    /// The old Ghostship runs again.
    pub fn put_back(self) -> bool {
        matches!(self, Self::Host(Ended::DidntStart | Ended::DidntReach))
    }

    fn words(self) -> (String, Option<String>) {
        match self {
            Self::Host(ended) => (word(&ended), None),
            Self::Refused(why) => (REFUSED.to_owned(), Some(word(&why))),
            Self::NotAsked => (NOT_ASKED.to_owned(), None),
            Self::Lost => (LOST.to_owned(), None),
        }
    }

    fn from_words(outcome: &str, refused: Option<String>) -> Self {
        match outcome {
            LOST => Self::Lost,
            NOT_ASKED => Self::NotAsked,
            REFUSED => Self::Refused(Blocked::from(refused.unwrap_or_default())),
            other => Self::Host(Ended::from(other.to_owned())),
        }
    }
}

/// The word the shared messages use for one of their own names.
fn word(name: &impl Serialize) -> String {
    match serde_json::to_value(name) {
        Ok(serde_json::Value::String(word)) => word,
        _ => String::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Its turn hasn't come.
    Waiting,
    /// The host was asked and hasn't said how it ended.
    Going,
    Ended(End),
    /// A host before it failed, or Bottleship was stopped before its turn.
    NotStarted,
}

/// How far an update is, for its line of steps: download, restart, come
/// back, done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Todo,
    Now,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnUpdate {
    pub id: u64,
    pub run: String,
    pub machine: String,
    /// The host's name now.
    pub name: String,
    pub asked_by: Option<i64>,
    pub state: State,
    pub asked_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub version_before: Option<String>,
    pub version_after: Option<String>,
    pub runs_as: RunsAs,
    /// Its unit or container, already checked to be a plain name.
    pub unit: Option<String>,
    pub auto_update: bool,
}

/// Where a host is in an update that is going on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Now {
    Checking,
    Downloading,
    Restarting,
    /// Off the line: Bottleship waits for the one that comes back.
    Returning,
}

impl Now {
    /// `told`: the last step it told of, which is only in memory.
    pub fn of(told: Option<Step>, connected: bool) -> Self {
        match told {
            _ if !connected => Self::Returning,
            Some(Step::Restarting | Step::Returning) => Self::Restarting,
            Some(Step::Downloading) => Self::Downloading,
            _ => Self::Checking,
        }
    }
}

impl OwnUpdate {
    /// The four steps; none for one that never got to them.
    pub fn marks(&self, now: Now) -> Option<[Mark; 4]> {
        use Mark::{Done, Failed, Now as At, Todo};
        match self.state {
            State::Going => Some(match now {
                Now::Checking | Now::Downloading => [At, Todo, Todo, Todo],
                Now::Restarting => [Done, At, Todo, Todo],
                Now::Returning => [Done, Done, At, Todo],
            }),
            State::Ended(End::Host(Ended::Updated)) => Some([Done; 4]),
            State::Ended(End::Host(Ended::DownloadFailed)) => Some([Failed, Todo, Todo, Todo]),
            State::Ended(End::Host(Ended::DidntStart)) => Some([Done, Failed, Todo, Todo]),
            State::Ended(End::Host(Ended::DidntReach) | End::Lost) => {
                Some([Done, Done, Failed, Todo])
            }
            State::Ended(_) | State::Waiting | State::NotStarted => None,
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Waiting | State::Going)
    }
}

const COLUMNS: &str = "u.id, u.run, u.machine_id, m.name, u.asked_by, u.state, u.asked_at,
    u.ended_at, u.outcome, u.refused, u.version_before, u.version_after, u.runs_as, u.unit,
    u.auto_update
    FROM ghostship_updates u JOIN machines m ON m.id = u.machine_id";

fn read(row: &Row<'_>) -> rusqlite::Result<OwnUpdate> {
    let state = match row.get::<_, String>(5)?.as_str() {
        "waiting" => State::Waiting,
        "going" => State::Going,
        "ended" => State::Ended(End::from_words(
            &row.get::<_, Option<String>>(8)?.unwrap_or_default(),
            row.get(9)?,
        )),
        _ => State::NotStarted,
    };
    Ok(OwnUpdate {
        id: row.get::<_, i64>(0)?.unsigned_abs(),
        run: row.get(1)?,
        machine: row.get(2)?,
        name: row.get(3)?,
        asked_by: row.get(4)?,
        state,
        asked_at: row.get(6)?,
        ended_at: row.get(7)?,
        version_before: row.get(10)?,
        version_after: row.get(11)?,
        runs_as: RunsAs::from(row.get::<_, String>(12)?),
        unit: row.get(13)?,
        auto_update: row.get(14)?,
    })
}

fn select(rest: &str) -> String {
    ["SELECT ", COLUMNS, " ", rest].concat()
}

/// A number no other update has: never 0 or negative, and not in order, so
/// one used before a backup was restored doesn't come again.
fn new_number() -> rusqlite::Result<i64> {
    let mut bytes = [0_u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| rusqlite::Error::InvalidQuery)?;
    Ok((i64::from_le_bytes(bytes) & i64::MAX).max(1))
}

/// Keeps a run for these hosts, in this order, with what each said about how
/// it runs. A host that already has one open is left out; false when that
/// leaves none.
pub fn begin(
    db: &Connection,
    run: &str,
    hosts: &[(String, Status)],
    by: Option<i64>,
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    let mut kept = 0;
    for (place, (machine, status)) in (0_i64..).zip(hosts) {
        let status = status.clone().cleaned();
        kept += transaction.execute(
            "INSERT INTO ghostship_updates
                (id, run, place, machine_id, asked_by, made_at, state, version_before,
                 runs_as, unit, auto_update)
             SELECT ?1, ?2, ?3, id, ?5, ?6, 'waiting', substr(version, 1, 64), ?7, ?8, ?9
               FROM machines WHERE id = ?4
                 ON CONFLICT DO NOTHING",
            (
                new_number()?,
                run,
                place,
                machine,
                by,
                now,
                word(&status.runs_as),
                status.name,
                status.auto_update,
            ),
        )?;
    }
    transaction.commit()?;
    Ok(kept > 0)
}

pub fn of_run(db: &Connection, run: &str) -> rusqlite::Result<Vec<OwnUpdate>> {
    db.prepare(&select("WHERE u.run = ?1 ORDER BY u.place"))?
        .query_map([run], read)?
        .collect()
}

pub fn one(db: &Connection, machine: &str, id: u64) -> rusqlite::Result<Option<OwnUpdate>> {
    // A number too big for the table was never one of ours.
    let Ok(id) = i64::try_from(id) else {
        return Ok(None);
    };
    db.query_row(
        &select("WHERE u.id = ?1 AND u.machine_id = ?2"),
        (id, machine),
        read,
    )
    .optional()
}

/// The newest run that is still going on.
pub fn open_run(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT run FROM ghostship_updates WHERE state IN ('waiting', 'going')
          ORDER BY made_at DESC, rowid DESC LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
}

/// Runs with hosts still waiting and none being asked: the one whose turn it
/// was has been removed, or going on to the next failed.
pub fn stalled(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare(
        "SELECT DISTINCT run FROM ghostship_updates AS waiting
          WHERE state = 'waiting'
            AND NOT EXISTS (SELECT 1 FROM ghostship_updates AS other
                             WHERE other.run = waiting.run AND other.state = 'going')",
    )?
    .query_map([], |row| row.get(0))?
    .collect()
}

/// A host's newest one that was really asked for there, for its page.
pub fn newest(db: &Connection, machine: &str) -> rusqlite::Result<Option<OwnUpdate>> {
    db.query_row(
        &select(
            "WHERE u.machine_id = ?1 AND u.state <> 'not_started'
             ORDER BY u.made_at DESC, u.rowid DESC LIMIT 1",
        ),
        [machine],
        read,
    )
    .optional()
}

/// The next host to ask in a run: only once every one before it ended well.
/// When one didn't, the rest are marked not started and there is none.
pub fn next(db: &Connection, run: &str, now: i64) -> rusqlite::Result<Option<OwnUpdate>> {
    for one in of_run(db, run)? {
        match one.state {
            State::Waiting => return Ok(Some(one)),
            State::Going => return Ok(None),
            State::Ended(end) if end.went_well() => {}
            State::Ended(_) | State::NotStarted => {
                stop(db, run, now)?;
                return Ok(None);
            }
        }
    }
    Ok(None)
}

/// The hosts of a run whose turn hasn't come are not asked any more.
pub fn stop(db: &Connection, run: &str, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE ghostship_updates SET state = 'not_started', ended_at = ?2
          WHERE run = ?1 AND state = 'waiting'",
        (run, now),
    )?;
    Ok(())
}

/// The host is being asked now. False if it no longer waits.
pub fn asked(db: &Connection, one: &OwnUpdate, now: i64) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE ghostship_updates SET state = 'going', asked_at = ?2, heard_at = ?2
          WHERE id = ?1 AND state = 'waiting'",
        (one.id.cast_signed(), now),
    )? == 1)
}

/// How it ended. Only the host it was asked of ends it, once; its own report
/// after [`End::Lost`] takes that one's place.
pub fn end(
    db: &Connection,
    one: &OwnUpdate,
    end: End,
    version_after: Option<&str>,
    now: i64,
) -> rusqlite::Result<bool> {
    let (outcome, refused) = end.words();
    Ok(db.execute(
        "UPDATE ghostship_updates
            SET state = 'ended', outcome = ?3, refused = ?4, version_after = ?5, ended_at = ?6
          WHERE id = ?1 AND machine_id = ?2
            AND (state = 'going' OR (?7 AND state = 'ended' AND outcome = ?8))",
        (
            one.id.cast_signed(),
            &one.machine,
            outcome,
            refused,
            version_after,
            now,
            matches!(end, End::Host(_)),
            LOST,
        ),
    )? == 1)
}

/// What a host reports about its last run; the update it belongs to, if
/// that was still open. A run this database doesn't have changes nothing.
pub fn reported(
    db: &Connection,
    machine: &str,
    outcome: Outcome,
    now: i64,
) -> rusqlite::Result<Option<OwnUpdate>> {
    let outcome = outcome.cleaned();
    let Some(found) = one(db, machine, outcome.run)? else {
        return Ok(None);
    };
    if !end(
        db,
        &found,
        End::Host(outcome.result),
        outcome.to.as_deref(),
        now,
    )? {
        return Ok(None);
    }
    one(db, machine, outcome.run)
}

/// Every minute: notes which hosts are on the line, and ends what waited too
/// long. Returns those, for Activity and the rest of their runs.
pub fn look(
    db: &Connection,
    connected: impl Fn(&str) -> bool,
    now: i64,
) -> rusqlite::Result<Vec<OwnUpdate>> {
    let going: Vec<OwnUpdate> = db
        .prepare(&select("WHERE u.state = 'going'"))?
        .query_map([], read)?
        .collect::<rusqlite::Result<_>>()?;
    let mut lost = Vec::new();
    for one in going {
        if connected(&one.machine) {
            db.execute(
                "UPDATE ghostship_updates SET heard_at = ?2 WHERE id = ?1",
                (one.id.cast_signed(), now),
            )?;
        }
        let too_long: bool = db.query_row(
            "SELECT heard_at <= ?2 OR asked_at <= ?3 FROM ghostship_updates WHERE id = ?1",
            (one.id.cast_signed(), now - AWAY_SECONDS, now - MOST_SECONDS),
            |row| row.get(0),
        )?;
        if too_long && end(db, &one, End::Lost, None, now)? {
            lost.push(OwnUpdate {
                state: State::Ended(End::Lost),
                ended_at: Some(now),
                ..one
            });
        }
    }
    Ok(lost)
}

/// Bottleship was started: hosts whose turn hadn't come are not asked any
/// more. One that was asked goes on by itself and gets its time to report.
pub fn after_a_start(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE ghostship_updates SET state = 'not_started', ended_at = ?1
          WHERE state = 'waiting'",
        [now],
    )?;
    db.execute(
        "UPDATE ghostship_updates SET heard_at = ?1 WHERE state = 'going'",
        [now],
    )?;
    Ok(())
}

pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM ghostship_updates
          WHERE state IN ('ended', 'not_started') AND made_at < ?1",
        [now - KEPT_DAYS * 24 * 60 * 60],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "own_update_tests.rs"]
mod tests;
