//! Update reports from each machine's Ghostship (containers C2, spec 4.1):
//! the newest one kept per machine, one row per container, replaced whole.
//! Podman's own check failing as a whole is kept in memory only (lost on a
//! restart until the next report).

use std::collections::HashMap;
use std::sync::Mutex;

use ghostship_proto::updates::{UpdateReport, UpdateSource, UpdateState};
use rusqlite::Connection;

use super::words;

/// The longest text kept in a column (the table's own limits).
const MAX_CONTAINER: usize = 128;
const MAX_IMAGE: usize = 300;
const MAX_WHY_NOT: usize = 300;
const MAX_ERROR: usize = 300;

/// One kept row, with its machine's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRow {
    pub machine_id: String,
    pub machine_name: String,
    pub container: String,
    pub image: String,
    pub state: UpdateState,
    pub source: UpdateSource,
    pub can_update: bool,
    pub why_not: Option<String>,
    pub quadlet: bool,
    pub volumes: Vec<String>,
    pub checked_at: i64,
}

fn cut(text: &str, most: usize) -> String {
    words::redact(text).chars().take(most).collect()
}

pub fn state_word(state: UpdateState) -> &'static str {
    match state {
        UpdateState::Newer => "newer",
        UpdateState::Current => "current",
        UpdateState::Unknown => "unknown",
        UpdateState::Pinned => "pinned",
    }
}

fn state_from(word: &str) -> UpdateState {
    match word {
        "newer" => UpdateState::Newer,
        "current" => UpdateState::Current,
        "pinned" => UpdateState::Pinned,
        _ => UpdateState::Unknown,
    }
}

static PODMAN_ERRORS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Podman's own check failed on this machine, in its words.
pub fn podman_error(machine: &str) -> Option<String> {
    PODMAN_ERRORS.lock().ok()?.as_ref()?.get(machine).cloned()
}

fn keep_podman_error(machine: &str, error: Option<&str>) {
    let Ok(mut errors) = PODMAN_ERRORS.lock() else {
        return;
    };
    let errors = errors.get_or_insert_with(HashMap::new);
    match error {
        Some(words) => {
            errors.insert(machine.to_string(), cut(words, MAX_ERROR));
        }
        None => {
            errors.remove(machine);
        }
    }
}

/// Replaces the machine's rows with the report, in one transaction. Every
/// text is cut to the table's limits again and cleaned; the time is never
/// later than now.
pub fn store(
    db: &Connection,
    machine: &str,
    report: &UpdateReport,
    now: i64,
) -> rusqlite::Result<()> {
    keep_podman_error(machine, report.podman_error.as_deref());
    let checked_at = report.checked_at.clamp(0, now);
    let transaction = db.unchecked_transaction()?;
    transaction.execute(
        "DELETE FROM container_updates WHERE machine_id = ?1",
        [machine],
    )?;
    {
        let mut insert = transaction.prepare(
            "INSERT OR REPLACE INTO container_updates
             (machine_id, container, image, state, source, can_update, why_not, quadlet, volumes, checked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for item in report
            .items
            .iter()
            .take(ghostship_proto::updates::MAX_ITEMS)
        {
            let container = cut(&item.container, MAX_CONTAINER);
            if container.is_empty() {
                continue;
            }
            let volumes: Vec<String> = item
                .volumes
                .iter()
                .take(ghostship_proto::updates::MAX_VOLUMES)
                .map(|volume| cut(volume, ghostship_proto::updates::MAX_VOLUME_NAME))
                .collect();
            let volumes = serde_json::to_string(&volumes).unwrap_or_else(|_| "[]".to_string());
            let source = match item.source {
                UpdateSource::Registry => "registry",
                UpdateSource::Podman => "podman",
            };
            insert.execute(rusqlite::params![
                machine,
                container,
                cut(&item.image, MAX_IMAGE),
                state_word(item.state),
                source,
                item.can_update,
                item.why_not.as_deref().map(|why| cut(why, MAX_WHY_NOT)),
                item.quadlet,
                if volumes.len() <= 1000 {
                    volumes
                } else {
                    "[]".to_string()
                },
                checked_at,
            ])?;
        }
    }
    transaction.commit()
}

/// Every kept row with its machine's name, by machine then container.
pub fn all(db: &Connection) -> rusqlite::Result<Vec<UpdateRow>> {
    let mut statement = db.prepare(
        "SELECT u.machine_id, m.name, u.container, u.image, u.state, u.source, u.can_update,
                u.why_not, u.quadlet, u.volumes, u.checked_at
         FROM container_updates u JOIN machines m ON m.id = u.machine_id
         ORDER BY m.name, u.container",
    )?;
    let rows = statement.query_map([], |row| {
        let volumes: String = row.get(9)?;
        let source: String = row.get(5)?;
        Ok(UpdateRow {
            machine_id: row.get(0)?,
            machine_name: row.get(1)?,
            container: row.get(2)?,
            image: row.get(3)?,
            state: state_from(&row.get::<_, String>(4)?),
            source: if source == "podman" {
                UpdateSource::Podman
            } else {
                UpdateSource::Registry
            },
            can_update: row.get(6)?,
            why_not: row.get(7)?,
            quadlet: row.get(8)?,
            volumes: serde_json::from_str(&volumes).unwrap_or_default(),
            checked_at: row.get(10)?,
        })
    })?;
    rows.collect()
}

/// When each machine was last checked (its newest row).
pub fn checked_at(rows: &[UpdateRow]) -> HashMap<String, i64> {
    let mut at = HashMap::new();
    for row in rows {
        let newest = at.entry(row.machine_id.clone()).or_insert(row.checked_at);
        *newest = (*newest).max(row.checked_at);
    }
    at
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
