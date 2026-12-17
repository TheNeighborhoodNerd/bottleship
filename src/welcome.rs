//! The welcome guide: pages a new member sees, one at a time, after joining
//! with an invite (Wizarr's wizard, the part that matters: what to do next).
//! Written by an admin, the same for everyone, shown with the safe Markdown
//! subset of [`crate::whats_new::render`].

use rusqlite::{Connection, OptionalExtension};

pub const MAX_STEPS: usize = 20;
pub const MAX_TITLE: usize = 80;
pub const MAX_BODY: usize = 4000;
pub const MAX_LABEL: usize = 40;
pub const MAX_URL: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: i64,
    pub position: i64,
    pub title: String,
    pub body: String,
    pub button: Option<(String, String)>,
    /// The app connection this step is for; `None` is everyone.
    pub connection_id: Option<i64>,
}

/// Why a step wasn't saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Title,
    Body,
    Button,
    TooMany,
    /// The app it was for isn't a connection.
    App,
}

impl Problem {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Body => "body",
            Self::Button => "button",
            Self::TooMany => "too_many",
            Self::App => "app",
        }
    }
}

/// An address a button may go to: the web, or a page of this site. Never
/// `javascript:` or `data:`.
pub fn clean_url(url: &str) -> Option<String> {
    let url = url.trim();
    let ok = (url.starts_with("https://") || url.starts_with("http://") || url.starts_with('/'))
        && !url.starts_with("//")
        && url.chars().count() <= MAX_URL
        && !url
            .chars()
            .any(|letter| letter.is_control() || letter == ' ');
    ok.then(|| url.to_string())
}

/// A step as typed, checked. The button needs both its words and an address.
/// The title, the text and the button, as kept.
type Checked = (String, String, Option<(String, String)>);

/// `base?query`.
pub fn with_query(base: &str, query: &str) -> String {
    [base, "?", query].concat()
}

pub fn step_query(step: usize) -> String {
    format!("step={step}")
}

pub fn check(title: &str, body: &str, label: &str, url: &str) -> Result<Checked, Problem> {
    let title = title.trim();
    let body = body.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE || title.chars().any(char::is_control)
    {
        return Err(Problem::Title);
    }
    if body.is_empty() || body.chars().count() > MAX_BODY {
        return Err(Problem::Body);
    }
    let (label, url) = (label.trim(), url.trim());
    let button = match (label.is_empty(), url.is_empty()) {
        (true, true) => None,
        (false, false) => {
            if label.chars().count() > MAX_LABEL || label.chars().any(char::is_control) {
                return Err(Problem::Button);
            }
            Some((label.to_string(), clean_url(url).ok_or(Problem::Button)?))
        }
        _ => return Err(Problem::Button),
    };
    Ok((title.to_string(), body.to_string(), button))
}

const COLUMNS: &str = "id, position, title, body, button_label, button_url, connection_id";

fn step_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Step> {
    let label: Option<String> = row.get(4)?;
    let url: Option<String> = row.get(5)?;
    Ok(Step {
        id: row.get(0)?,
        position: row.get(1)?,
        title: row.get(2)?,
        body: row.get(3)?,
        button: label.zip(url),
        connection_id: row.get(6)?,
    })
}

/// Every step, for the admin's editor.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<Step>> {
    db.prepare(&format!(
        "SELECT {COLUMNS} FROM welcome_steps ORDER BY position"
    ))?
    .query_map([], step_of)?
    .collect()
}

/// The steps one member sees: those for everyone, and those of the apps their
/// invite gave them (`invite_apps` of the invite in their `invite_uses` row),
/// in order. A member who joined without an invite sees only the first kind.
pub fn for_member(db: &Connection, account_id: i64) -> rusqlite::Result<Vec<Step>> {
    db.prepare(&format!(
        "SELECT {COLUMNS} FROM welcome_steps
          WHERE connection_id IS NULL
             OR connection_id IN (SELECT invite_apps.connection_id
                                    FROM invite_uses
                                    JOIN invite_apps ON invite_apps.invite_id = invite_uses.invite_id
                                   WHERE invite_uses.account_id = ?1)
          ORDER BY position"
    ))?
    .query_map([account_id], step_of)?
    .collect()
}

/// Whether the member has any step to see.
pub fn any_for_member(db: &Connection, account_id: i64) -> rusqlite::Result<bool> {
    Ok(!for_member(db, account_id)?.is_empty())
}

/// An app a step may be for: it must be a connection that exists.
fn app_exists(db: &Connection, connection_id: Option<i64>) -> rusqlite::Result<bool> {
    match connection_id {
        None => Ok(true),
        Some(id) => db.query_row(
            "SELECT EXISTS (SELECT 1 FROM app_connections WHERE id = ?1)",
            [id],
            |row| row.get(0),
        ),
    }
}

/// The connections a step can be for: `(id, name)`, by name.
pub fn apps(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare("SELECT id, name FROM app_connections ORDER BY name")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

pub fn any(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM welcome_steps)", [], |row| {
        row.get(0)
    })
}

pub fn add(
    db: &Connection,
    title: &str,
    body: &str,
    label: &str,
    url: &str,
    connection_id: Option<i64>,
) -> rusqlite::Result<Result<i64, Problem>> {
    let (title, body, button) = match check(title, body, label, url) {
        Ok(checked) => checked,
        Err(problem) => return Ok(Err(problem)),
    };
    if !app_exists(db, connection_id)? {
        return Ok(Err(Problem::App));
    }
    let count: i64 = db.query_row("SELECT COUNT(*) FROM welcome_steps", [], |row| row.get(0))?;
    if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_STEPS {
        return Ok(Err(Problem::TooMany));
    }
    let (label, url) = button.unzip();
    db.execute(
        "INSERT INTO welcome_steps (position, title, body, button_label, button_url, connection_id)
         VALUES ((SELECT COALESCE(MAX(position), 0) + 1 FROM welcome_steps), ?1, ?2, ?3, ?4, ?5)",
        (title, body, label, url, connection_id),
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

/// Ok(false): there is no such step.
pub fn change(
    db: &Connection,
    id: i64,
    title: &str,
    body: &str,
    label: &str,
    url: &str,
    connection_id: Option<i64>,
) -> rusqlite::Result<Result<bool, Problem>> {
    let (title, body, button) = match check(title, body, label, url) {
        Ok(checked) => checked,
        Err(problem) => return Ok(Err(problem)),
    };
    if !app_exists(db, connection_id)? {
        return Ok(Err(Problem::App));
    }
    let (label, url) = button.unzip();
    let changed = db.execute(
        "UPDATE welcome_steps SET title = ?2, body = ?3, button_label = ?4, button_url = ?5,
                connection_id = ?6
          WHERE id = ?1",
        (id, title, body, label, url, connection_id),
    )?;
    Ok(Ok(changed == 1))
}

/// Takes a step away and closes the gap, so positions stay 1, 2, 3...
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    let gone = transaction.execute("DELETE FROM welcome_steps WHERE id = ?1", [id])? == 1;
    if gone {
        renumber(&transaction)?;
    }
    transaction.commit()?;
    Ok(gone)
}

fn renumber(db: &Connection) -> rusqlite::Result<()> {
    // Two passes: the position is unique, so no two steps may meet halfway.
    db.execute("UPDATE welcome_steps SET position = -position", [])?;
    let ids: Vec<i64> = db
        .prepare("SELECT id FROM welcome_steps ORDER BY -position")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for (index, id) in ids.into_iter().enumerate() {
        db.execute(
            "UPDATE welcome_steps SET position = ?2 WHERE id = ?1",
            (id, i64::try_from(index + 1).unwrap_or(i64::MAX)),
        )?;
    }
    Ok(())
}

/// Swaps a step with its neighbour. Ok(false): it is already at that end,
/// or isn't there.
pub fn shift(db: &Connection, id: i64, up: bool) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    let here: Option<i64> = transaction
        .query_row(
            "SELECT position FROM welcome_steps WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(here) = here else {
        return Ok(false);
    };
    // The neighbour by order, not by number: a removed app's steps leave
    // gaps in the numbers.
    let neighbour: Option<(i64, i64)> = transaction
        .query_row(
            if up {
                "SELECT id, position FROM welcome_steps WHERE position < ?1
                  ORDER BY position DESC LIMIT 1"
            } else {
                "SELECT id, position FROM welcome_steps WHERE position > ?1
                  ORDER BY position LIMIT 1"
            },
            [here],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((other, there)) = neighbour else {
        return Ok(false);
    };
    // Through 0 (never a real position) so the two never share a number.
    transaction.execute("UPDATE welcome_steps SET position = 0 WHERE id = ?1", [id])?;
    transaction.execute(
        "UPDATE welcome_steps SET position = ?2 WHERE id = ?1",
        (other, here),
    )?;
    transaction.execute(
        "UPDATE welcome_steps SET position = ?2 WHERE id = ?1",
        (id, there),
    )?;
    transaction.commit()?;
    Ok(true)
}

#[cfg(test)]
#[path = "welcome_tests.rs"]
mod tests;
