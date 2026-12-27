//! Update reports from each machine's Ghostship (containers C2, spec 4.1):
//! the newest one kept per machine, one row per container, replaced whole.
//! Podman's own check failing as a whole is kept in memory only (lost on a
//! restart until the next report).

use std::collections::HashMap;
use std::sync::Mutex;

use ghostship_proto::updates::{Change, UpdateReport, UpdateSource, UpdateState};
use rusqlite::Connection;

use super::words;

/// The longest text kept in a column (the table's own limits).
const MAX_CONTAINER: usize = 128;
const MAX_IMAGE: usize = 300;
const MAX_WHY_NOT: usize = 300;
const MAX_ERROR: usize = 300;
const MAX_LABEL: usize = ghostship_proto::updates::MAX_LABEL;
const MAX_PROJECT: usize = ghostship_proto::updates::MAX_PROJECT;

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
    /// What the images say about themselves.
    pub change: Change,
}

fn cut(text: &str, most: usize) -> String {
    words::redact(text).chars().take(most).collect()
}

/// What an image says about itself, checked again on arrival: no control
/// characters, a build day written as one, a project page only over https.
fn checked_change(change: Option<&Change>) -> Change {
    let Some(change) = change else {
        return Change::default();
    };
    let words = |text: &Option<String>, most: usize| {
        text.as_deref()
            .map(|text| {
                cut(text, most)
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect::<String>()
            })
            .filter(|text| !text.trim().is_empty())
    };
    Change {
        have: words(&change.have, MAX_LABEL),
        will: words(&change.will, MAX_LABEL),
        built: change
            .built
            .clone()
            .filter(|day| day.len() == 10 && day.bytes().all(|b| b.is_ascii_digit() || b == b'-')),
        project: change.project.clone().filter(|address| {
            address.starts_with("https://")
                && address.chars().count() <= MAX_PROJECT
                && address.chars().all(|c| c.is_ascii_graphic())
                // Browsers read a backslash as "/", so it ends the host there.
                && !address.contains('\\')
                // "github.com@elsewhere" reads as one host and goes to another.
                && !address["https://".len()..]
                    .split(['/', '?', '#'])
                    .next()
                    .unwrap_or_default()
                    .contains('@')
        }),
    }
}

/// The most of a newer image's digest that is kept.
const MAX_DIGEST: usize = 80;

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
    let named = |state: UpdateState| -> Vec<String> {
        report
            .items
            .iter()
            .take(ghostship_proto::updates::MAX_ITEMS)
            .filter(|item| item.state == state)
            .map(|item| cut(&item.container, MAX_CONTAINER))
            .filter(|name| !name.is_empty())
            .collect()
    };
    let unknown = named(UpdateState::Unknown);
    let newer: Vec<super::told::Newer> = named(UpdateState::Newer)
        .into_iter()
        .map(|name| {
            let version = report
                .items
                .iter()
                .find(|item| cut(&item.container, MAX_CONTAINER) == name)
                .and_then(|item| item.version.clone())
                .filter(|version| {
                    !version.is_empty() && version.bytes().all(|b| b.is_ascii_alphanumeric())
                });
            (name, version)
        })
        .collect();
    let transaction = db.unchecked_transaction()?;
    transaction.execute(
        "DELETE FROM container_updates WHERE machine_id = ?1",
        [machine],
    )?;
    {
        let mut insert = transaction.prepare(
            "INSERT OR REPLACE INTO container_updates
             (machine_id, container, image, state, source, can_update, why_not, quadlet, volumes, checked_at,
              version_here, version_new, built, project, digest)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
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
            let change = checked_change(item.change.as_ref());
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
                change.have,
                change.will,
                change.built,
                change.project,
                item.version
                    .as_deref()
                    .filter(|version| version.bytes().all(|b| b.is_ascii_alphanumeric()))
                    .map(|version| cut(version, MAX_DIGEST)),
            ])?;
        }
    }
    // An empty report is what comes when the containers couldn't be listed.
    if !report.items.is_empty() {
        super::told::tell_app_updates(&transaction, machine, &newer, &unknown, now)?;
    }
    transaction.commit()
}

/// Why a container can't be updated from here, in the words its row shows;
/// None when nothing stands in the way.
pub fn held_reason(row: &UpdateRow) -> Option<String> {
    match row.state {
        UpdateState::Newer if !row.can_update => Some(
            row.why_not
                .clone()
                .unwrap_or_else(|| words::UPDATE_UNKNOWN.to_string()),
        ),
        UpdateState::Pinned => Some(words::UPDATE_PINNED.to_string()),
        UpdateState::Newer | UpdateState::Current | UpdateState::Unknown => None,
    }
}

/// The same for what would be updated now: a host that isn't connected can be
/// sent nothing. Not for the update window, which waits until the host is back.
pub fn held_now(row: &UpdateRow, connected: bool) -> Option<String> {
    held_reason(row).or_else(|| {
        (row.state == UpdateState::Newer && !connected).then(|| words::STATE_OFFLINE.to_string())
    })
}

/// Keeps what the update window is to leave alone: a newer image whose
/// update was put back, or went wrong, isn't tried again by itself. An update
/// that worked ends that. `remade`: the outcome is a Recreate's or an Edit's,
/// which says nothing about a newer image. `same_image`: it was made again on
/// the image it had.
pub fn note_outcome(
    db: &Connection,
    machine: &str,
    container: &str,
    outcome: ghostship_proto::UpdateOutcome,
    remade: bool,
    same_image: bool,
) -> rusqlite::Result<()> {
    use ghostship_proto::UpdateOutcome as Kind;
    match outcome {
        Kind::PutBack | Kind::Broken if !remade => db.execute(
            "INSERT OR REPLACE INTO update_held_back (machine_id, container, version)
             SELECT machine_id, container, digest FROM container_updates
             WHERE machine_id = ?1 AND container = ?2 AND digest <> ''",
            (machine, container),
        )?,
        Kind::Updated | Kind::UpToDate if !same_image => db.execute(
            "DELETE FROM update_held_back WHERE machine_id = ?1 AND container = ?2",
            (machine, container),
        )?,
        _ => 0,
    };
    Ok(())
}

/// A machine's containers whose newer image is the one that was put back.
pub fn held_back(db: &Connection, machine: &str) -> rusqlite::Result<Vec<String>> {
    db.prepare(
        "SELECT h.container FROM update_held_back h
         JOIN container_updates u USING (machine_id, container)
         WHERE h.machine_id = ?1 AND h.version = u.digest",
    )?
    .query_map([machine], |row| row.get(0))?
    .collect()
}

/// Every kept row with its machine's name, by machine then container.
pub fn all(db: &Connection) -> rusqlite::Result<Vec<UpdateRow>> {
    let mut statement = db.prepare(
        "SELECT u.machine_id, m.name, u.container, u.image, u.state, u.source, u.can_update,
                u.why_not, u.quadlet, u.volumes, u.checked_at,
                u.version_here, u.version_new, u.built, u.project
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
            change: Change {
                have: row.get(11)?,
                will: row.get(12)?,
                built: row.get(13)?,
                project: row.get(14)?,
            },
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
