//! System services on bare metal (step 49d-2, f137): the state of the
//! systemd units a machine's host named, kept for the machine's page, and
//! the alert when one fails or stops by itself.
//!
//! Everything a Ghostship says is untrusted: Bottleship enforces its own
//! limits (at most [`MAX_UNITS`] rows, names that pass the same checks
//! Ghostship's do, text cleaned and cut), and keeps rows only while the
//! machine allows `units`.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use ghostship_proto::units::{FEATURE_UNITS, MAX_DESCRIPTION, MAX_UNITS, Unit, unit_allowed};
use ghostship_proto::{FromGhostship, KEY_LEN, Ping, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

use super::conditions::{self, Found, Kind, Level};
use super::{clean, words};

/// Whether a Hello says its Ghostship reads system services, so it may be
/// sent [`ToGhostship::UnitsWanted`] and unit actions (an older one would
/// end the connection on a message it doesn't know).
pub fn understood(hello: &FromGhostship) -> bool {
    matches!(hello, FromGhostship::Hello { features, .. }
        if features.iter().take(crate::machines::MAX_FEATURES).any(|word| word == FEATURE_UNITS))
}

/// Sent once a session, after the Hello.
pub fn wanted(now: i64) -> ToGhostship {
    ToGhostship::UnitsWanted(Ping { at: now })
}

/// One kept unit, for the page and the alerts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub description: String,
    pub load: String,
    pub active: String,
    pub sub: String,
    pub since: i64,
}

/// The machine's units, by name.
pub fn list(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Row>> {
    db.prepare(
        "SELECT name, description, load, active, sub, since FROM machine_units
          WHERE machine_id = ?1 ORDER BY name",
    )?
    .query_map([machine], |row| {
        Ok(Row {
            name: row.get(0)?,
            description: row.get(1)?,
            load: row.get(2)?,
            active: row.get(3)?,
            sub: row.get(4)?,
            since: row.get(5)?,
        })
    })?
    .collect()
}

/// Forgets a machine's units and what was wrong with them (it no longer
/// allows `units`).
pub fn forget(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM machine_units WHERE machine_id = ?1", [machine])?;
    db.execute(
        "DELETE FROM machine_conditions WHERE machine_id = ?1 AND kind = 'unit'",
        [machine],
    )?;
    Ok(())
}

/// A state word: lower-case letters and hyphens, short; else "unknown".
fn state(text: &str) -> String {
    let text = clean(text, 20);
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') {
        text
    } else {
        "unknown".to_string()
    }
}

/// What a report says, kept: at most [`MAX_UNITS`], one per name, names a
/// Ghostship may read, text cleaned and cut.
pub fn cleaned(units: &[Unit]) -> Vec<Row> {
    let mut seen = HashSet::new();
    units
        .iter()
        .filter(|unit| unit_allowed(&unit.name) && unit.name.len() <= 100)
        .filter(|unit| seen.insert(unit.name.clone()))
        .take(MAX_UNITS)
        .map(|unit| Row {
            name: unit.name.clone(),
            description: clean(&unit.description, MAX_DESCRIPTION),
            load: state(&unit.load),
            active: state(&unit.active),
            sub: state(&unit.sub),
            since: unit.since.clamp(0, 4_000_000_000),
        })
        .collect()
}

/// Services Bottleship stopped or restarted itself: when it asked, and
/// whether Ghostship has answered. A stop it asked for is no alert.
/// Forgotten once a report shows the unit running, either after the answer
/// (reports come in order on the link, so one after the answer is from after
/// the action, whatever the two clocks say: #185) or with a state change at
/// or after the time asked (an older report, from before the action, can't
/// clear it).
static ASKED_STOP: std::sync::LazyLock<Mutex<HashMap<(String, String), Asked>>> =
    std::sync::LazyLock::new(Default::default);

#[derive(Clone, Copy)]
struct Asked {
    at: i64,
    answered: bool,
}

/// The most remembered (a machine's own list is at most [`MAX_UNITS`]).
const MOST_ASKED: usize = 1000;

/// Bottleship is about to stop or restart a unit (a restart goes through
/// stopped too).
pub fn note_asked(machine: &str, unit: &str, now: i64) {
    let mut asked = ASKED_STOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if asked.len() < MOST_ASKED || asked.contains_key(&(machine.to_string(), unit.to_string())) {
        asked.insert(
            (machine.to_string(), unit.to_string()),
            Asked {
                at: now,
                answered: false,
            },
        );
    }
}

/// Ghostship answered that the action was done: the next report that shows
/// the unit running ends the ask.
pub fn answered_asked(machine: &str, unit: &str) {
    if let Some(asked) = ASKED_STOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_mut(&(machine.to_string(), unit.to_string()))
    {
        asked.answered = true;
    }
}

/// The action was refused or never sent: it didn't stop anything.
pub fn forget_asked(machine: &str, unit: &str) {
    ASKED_STOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&(machine.to_string(), unit.to_string()));
}

/// A report shows the unit running after the answer, or from the time asked
/// on: forget the ask.
fn clear_if_running_since(machine: &str, row: &Row) {
    let mut asked = ASKED_STOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = (machine.to_string(), row.name.clone());
    if row.active == "active"
        && asked
            .get(&key)
            .is_some_and(|asked| asked.answered || row.since >= asked.at)
    {
        asked.remove(&key);
    }
}

fn asked_stop(machine: &str, unit: &str) -> bool {
    ASKED_STOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(&(machine.to_string(), unit.to_string()))
}

/// What is wrong with a unit, if anything. `before` is its state in the
/// report before; `already` whether an alert for it is kept now;
/// `asked_stop` whether Bottleship stopped it on purpose.
///
/// - `failed` always is.
/// - Stopped (`inactive`) is only when it was running a report ago (it
///   stopped by itself) or an alert is already kept for it (it stays
///   flagged until it runs again, so it doesn't clear after five minutes
///   and read as fixed). A stop from Bottleship, a unit that never ran
///   since Ghostship began to report, and a name systemd doesn't have
///   (`not-found`, `masked`) are not.
pub fn unit_found(
    before: Option<&Row>,
    now: &Row,
    already: bool,
    asked_stop: bool,
) -> Option<Found> {
    if now.load == "not-found" || now.load == "masked" {
        return None;
    }
    let (detail, level) = match now.active.as_str() {
        "failed" => (words::unit_failed(&now.name), Level::Warning),
        "inactive" if !asked_stop => {
            let ran = before.is_some_and(|b| {
                matches!(b.active.as_str(), "active" | "activating" | "reloading")
            });
            if !(ran || already) {
                return None;
            }
            (words::unit_stopped(&now.name), Level::Warning)
        }
        _ => return None,
    };
    Some(Found {
        subject: now.name.clone(),
        level,
        detail,
    })
}

/// Stores a report for the machine whose key this connection proved, only
/// while it allows `units`, and raises or clears alerts. False if the machine
/// no longer exists with the key.
pub fn record(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    units: &[Unit],
    now: i64,
) -> rusqlite::Result<bool> {
    let allowed: Option<String> = db
        .query_row(
            "SELECT allowed FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| row.get(0),
        )
        .optional()?;
    let Some(allowed) = allowed else {
        return Ok(false);
    };
    if !allowed.split(',').any(|word| word == "units") {
        return super::seen(db, machine, key, now);
    }
    let transaction = db.unchecked_transaction()?;
    let before: HashMap<String, Row> = list(&transaction, machine)?
        .into_iter()
        .map(|row| (row.name.clone(), row))
        .collect();
    let kept = cleaned(units);
    transaction.execute("DELETE FROM machine_units WHERE machine_id = ?1", [machine])?;
    for row in &kept {
        transaction.execute(
            "INSERT INTO machine_units (machine_id, name, description, load, active, sub, since, seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            (
                machine,
                &row.name,
                &row.description,
                &row.load,
                &row.active,
                &row.sub,
                row.since,
                now,
            ),
        )?;
        clear_if_running_since(machine, row);
    }
    let already = conditions::levels(&transaction, machine, Kind::Unit)?;
    let found: Vec<Found> = kept
        .iter()
        .filter_map(|row| {
            unit_found(
                before.get(&row.name),
                row,
                already.contains_key(&row.name),
                asked_stop(machine, &row.name),
            )
        })
        .collect();
    let covered: Vec<String> = kept.iter().map(|row| row.name.clone()).collect();
    let name = super::machine_name(&transaction, machine)?;
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Unit,
        &found,
        Some(&covered),
        now,
    )?;
    transaction.commit()?;
    super::seen(db, machine, key, now)
}
