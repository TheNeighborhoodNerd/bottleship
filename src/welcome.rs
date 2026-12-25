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
    /// Before joining (on the join page) or after (the member's guide).
    pub phase: Phase,
    /// The Next button waits until the step's own button was used.
    pub must_click: bool,
    /// The set of steps this belongs to; `None` is every invite's.
    pub set_id: Option<i64>,
}

/// When a step is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    Before,
    #[default]
    After,
}

impl Phase {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "before" => Some(Self::Before),
            "after" | "" => Some(Self::After),
            _ => None,
        }
    }
}

/// What a step has besides its words: when it shows, whether Next waits,
/// which set it is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Extras {
    pub phase: Phase,
    pub must_click: bool,
    pub set_id: Option<i64>,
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
    /// The set it was for doesn't exist.
    Set,
    /// A set's name is empty, too long or already taken.
    SetName,
    /// A set that still has steps can't be deleted.
    SetInUse,
    /// A steps file that can't be read, or holds something not allowed.
    File,
}

impl Problem {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Body => "body",
            Self::Button => "button",
            Self::TooMany => "too_many",
            Self::App => "app",
            Self::Set => "set",
            Self::SetName => "set_name",
            Self::SetInUse => "set_in_use",
            Self::File => "file",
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

const COLUMNS: &str =
    "id, position, title, body, button_label, button_url, connection_id, phase, must_click, set_id";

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
        phase: Phase::from_word(&row.get::<_, String>(7)?).unwrap_or_default(),
        must_click: row.get::<_, i64>(8)? == 1,
        set_id: row.get(9)?,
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

/// The steps one member sees after joining: those for everyone, and those of
/// the apps their invite gave them (`invite_apps` of the invite in their
/// `invite_uses` row), limited to the set their invite chose (steps with no
/// set are in every set), in order. A member who joined without an invite
/// sees only the steps for everyone that are in no set.
pub fn for_member(db: &Connection, account_id: i64) -> rusqlite::Result<Vec<Step>> {
    db.prepare(&format!(
        "SELECT {COLUMNS} FROM welcome_steps
          WHERE phase = 'after'
            AND (connection_id IS NULL
                 OR connection_id IN (SELECT invite_apps.connection_id
                                        FROM invite_uses
                                        JOIN invite_apps ON invite_apps.invite_id = invite_uses.invite_id
                                       WHERE invite_uses.account_id = ?1))
            AND (set_id IS NULL
                 OR set_id = (SELECT invites.set_id FROM invite_uses
                                JOIN invites ON invites.id = invite_uses.invite_id
                               WHERE invite_uses.account_id = ?1 LIMIT 1))
          ORDER BY position"
    ))?
    .query_map([account_id], step_of)?
    .collect()
}

/// The steps shown on the join page, before the name and password, for one
/// invite: for everyone and for the apps it makes accounts in, within its
/// set, in order.
pub fn before_for_invite(db: &Connection, invite: i64) -> rusqlite::Result<Vec<Step>> {
    db.prepare(&format!(
        "SELECT {COLUMNS} FROM welcome_steps
          WHERE phase = 'before'
            AND (connection_id IS NULL
                 OR connection_id IN (SELECT connection_id FROM invite_apps WHERE invite_id = ?1))
            AND (set_id IS NULL
                 OR set_id = (SELECT set_id FROM invites WHERE id = ?1))
          ORDER BY position"
    ))?
    .query_map([invite], step_of)?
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

/// A named set of steps that an invite can use (Wizarr's bundle).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinSet {
    pub id: i64,
    pub name: String,
    /// How many steps are in it.
    pub steps: i64,
    /// How many waiting or ended invites chose it.
    pub invites: i64,
}

pub const MAX_SET_NAME: usize = 40;
pub const MAX_SETS: i64 = 20;

/// Every set, by name.
pub fn sets(db: &Connection) -> rusqlite::Result<Vec<JoinSet>> {
    db.prepare(
        "SELECT s.id, s.name,
                (SELECT COUNT(*) FROM welcome_steps w WHERE w.set_id = s.id),
                (SELECT COUNT(*) FROM invites i WHERE i.set_id = s.id)
           FROM join_sets s ORDER BY s.name",
    )?
    .query_map([], |row| {
        Ok(JoinSet {
            id: row.get(0)?,
            name: row.get(1)?,
            steps: row.get(2)?,
            invites: row.get(3)?,
        })
    })?
    .collect()
}

/// (invite, set name) for every invite that chose a set, to show in the list.
pub fn set_names_by_invite(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(
        "SELECT i.id, s.name FROM invites i JOIN join_sets s ON s.id = i.set_id ORDER BY i.id",
    )?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

fn clean_set_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty()
        && name.chars().count() <= MAX_SET_NAME
        && !name.chars().any(char::is_control))
    .then_some(name)
}

/// Makes a set. `Problem::SetName` for an empty, long or taken name, and
/// `Problem::TooMany` past [`MAX_SETS`].
pub fn add_set(db: &Connection, name: &str) -> rusqlite::Result<Result<i64, Problem>> {
    let Some(name) = clean_set_name(name) else {
        return Ok(Err(Problem::SetName));
    };
    let count: i64 = db.query_row("SELECT COUNT(*) FROM join_sets", [], |row| row.get(0))?;
    if count >= MAX_SETS {
        return Ok(Err(Problem::TooMany));
    }
    // The name is unique ignoring case: a second one is a mistake, not a rename.
    let added = db.execute("INSERT OR IGNORE INTO join_sets (name) VALUES (?1)", [name])?;
    Ok(if added == 1 {
        Ok(db.last_insert_rowid())
    } else {
        Err(Problem::SetName)
    })
}

/// Renames a set. `Ok(false)`: there is no such set.
pub fn rename_set(db: &Connection, id: i64, name: &str) -> rusqlite::Result<Result<bool, Problem>> {
    let Some(name) = clean_set_name(name) else {
        return Ok(Err(Problem::SetName));
    };
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM join_sets WHERE name = ?1 AND id != ?2)",
        (name, id),
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Problem::SetName));
    }
    Ok(Ok(db.execute(
        "UPDATE join_sets SET name = ?2 WHERE id = ?1",
        (id, name),
    )? == 1))
}

/// Takes a set away. A set that still has steps is kept (`Problem::SetInUse`):
/// its steps would otherwise go with it. Invites that chose it fall back to
/// the standard steps. `Ok(false)`: there is no such set.
pub fn remove_set(db: &Connection, id: i64) -> rusqlite::Result<Result<bool, Problem>> {
    let steps: i64 = db.query_row(
        "SELECT COUNT(*) FROM welcome_steps WHERE set_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    if steps > 0 {
        return Ok(Err(Problem::SetInUse));
    }
    Ok(Ok(db
        .execute("DELETE FROM join_sets WHERE id = ?1", [id])?
        == 1))
}

/// The set an invite uses, or none (the standard steps). A set that is not
/// there is ignored.
pub fn set_invite_set(db: &Connection, invite: i64, set_id: Option<i64>) -> rusqlite::Result<()> {
    if !set_exists(db, set_id)? {
        return Ok(());
    }
    db.execute(
        "UPDATE invites SET set_id = ?2 WHERE id = ?1",
        (invite, set_id),
    )?;
    Ok(())
}

/// A set a step may be in: it must exist (or there is none).
fn set_exists(db: &Connection, set_id: Option<i64>) -> rusqlite::Result<bool> {
    match set_id {
        None => Ok(true),
        Some(id) => db.query_row(
            "SELECT EXISTS (SELECT 1 FROM join_sets WHERE id = ?1)",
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

/// The apps people can ask for things in (the request app), as (id, name).
pub fn request_apps(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare("SELECT id, name FROM app_connections WHERE kind = 'seerr' ORDER BY name")?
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
    add_with(
        db,
        title,
        body,
        label,
        url,
        connection_id,
        Extras::default(),
    )
}

/// [`add`], with when it shows, whether Next waits and its set.
pub fn add_with(
    db: &Connection,
    title: &str,
    body: &str,
    label: &str,
    url: &str,
    connection_id: Option<i64>,
    extras: Extras,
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
    if !set_exists(db, extras.set_id)? {
        return Ok(Err(Problem::Set));
    }
    db.execute(
        "INSERT INTO welcome_steps
            (position, title, body, button_label, button_url, connection_id, phase, must_click, set_id)
         VALUES ((SELECT COALESCE(MAX(position), 0) + 1 FROM welcome_steps),
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            title,
            body,
            label,
            url,
            connection_id,
            extras.phase.word(),
            i64::from(extras.must_click),
            extras.set_id,
        ),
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
    // Without extras the step keeps the ones it has.
    let kept: Option<Extras> = db
        .query_row(
            "SELECT phase, must_click, set_id FROM welcome_steps WHERE id = ?1",
            [id],
            |row| {
                Ok(Extras {
                    phase: Phase::from_word(&row.get::<_, String>(0)?).unwrap_or_default(),
                    must_click: row.get::<_, i64>(1)? == 1,
                    set_id: row.get(2)?,
                })
            },
        )
        .optional()?;
    change_with(
        db,
        id,
        title,
        body,
        label,
        url,
        connection_id,
        kept.unwrap_or_default(),
    )
}

/// [`change`], with when it shows, whether Next waits and its set.
#[allow(clippy::too_many_arguments)]
pub fn change_with(
    db: &Connection,
    id: i64,
    title: &str,
    body: &str,
    label: &str,
    url: &str,
    connection_id: Option<i64>,
    extras: Extras,
) -> rusqlite::Result<Result<bool, Problem>> {
    let (title, body, button) = match check(title, body, label, url) {
        Ok(checked) => checked,
        Err(problem) => return Ok(Err(problem)),
    };
    if !app_exists(db, connection_id)? {
        return Ok(Err(Problem::App));
    }
    let (label, url) = button.unzip();
    if !set_exists(db, extras.set_id)? {
        return Ok(Err(Problem::Set));
    }
    let changed = db.execute(
        "UPDATE welcome_steps SET title = ?2, body = ?3, button_label = ?4, button_url = ?5,
                connection_id = ?6, phase = ?7, must_click = ?8, set_id = ?9
          WHERE id = ?1",
        (
            id,
            title,
            body,
            label,
            url,
            connection_id,
            extras.phase.word(),
            i64::from(extras.must_click),
            extras.set_id,
        ),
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

// ----- words that fill themselves in (Invites, Join pages) --------------------

/// How the steps file is sent (kept here: screens hold no typed words).
pub const EXPORT_CONTENT_TYPE: &str = "application/json; charset=utf-8";
pub const EXPORT_DISPOSITION: &str = "attachment; filename=\"join-steps.json\"";

/// The words a step's title and text can use; each is replaced when a person
/// reads the step.
pub const WORDS: [&str; 4] = ["{site name}", "{username}", "{app name}", "{app address}"];

/// What the words stand for while one person reads one step. A word with
/// nothing to stand for becomes a plain phrase, so no braces are ever left in
/// what a person reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct Words<'a> {
    pub site_name: &'a str,
    /// `None` before the person has an account.
    pub username: Option<&'a str>,
    /// The app a step is for (its name and the address people open it at).
    pub app: Option<(&'a str, &'a str)>,
}

/// `text` with each of [`WORDS`] replaced. Anything else in braces is left as
/// typed.
pub fn fill_in(text: &str, words: &Words<'_>) -> String {
    let (app_name, app_address) =
        words
            .app
            .map_or(("the app", "the app's address"), |(name, address)| {
                (
                    name,
                    if address.is_empty() {
                        "the app's address"
                    } else {
                        address
                    },
                )
            });
    text.replace("{site name}", words.site_name)
        .replace("{username}", words.username.unwrap_or("your username"))
        .replace("{app name}", app_name)
        .replace("{app address}", app_address)
}

/// The name of an app connection and the address people open it at (the
/// gate's hostname, else the address people use), for the words above.
pub fn app_words(db: &Connection, connection: i64) -> rusqlite::Result<Option<(String, String)>> {
    Ok(app_names(db)?
        .into_iter()
        .find(|(id, _, _)| *id == connection)
        .map(|(_, name, address)| (name, address)))
}

/// Every app connection as (id, name, the address people open it at).
pub fn app_names(db: &Connection) -> rusqlite::Result<Vec<(i64, String, String)>> {
    db.prepare(
        "SELECT c.id, c.name, COALESCE(a.address, c.public_address, '')
           FROM app_connections c LEFT JOIN apps a ON a.id = c.app_id",
    )?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
    .collect()
}

/// `steps` with the words in their titles and texts filled in for the person
/// reading them (`username` is `None` before they have an account).
pub fn fill_steps(
    db: &Connection,
    steps: Vec<Step>,
    site_name: &str,
    username: Option<&str>,
) -> rusqlite::Result<Vec<Step>> {
    let apps = app_names(db)?;
    Ok(steps
        .into_iter()
        .map(|mut step| {
            let app = step.connection_id.and_then(|id| {
                apps.iter()
                    .find(|(app, _, _)| *app == id)
                    .map(|(_, name, address)| (name.as_str(), address.as_str()))
            });
            let words = Words {
                site_name,
                username,
                app,
            };
            step.title = fill_in(&step.title, &words);
            step.body = fill_in(&step.body, &words);
            step
        })
        .collect())
}

// ----- a file of steps: download and load (Invites, Join pages) ---------------

#[derive(serde::Serialize, serde::Deserialize)]
struct FileStep {
    phase: String,
    title: String,
    body: String,
    #[serde(default)]
    button_label: String,
    #[serde(default)]
    button_url: String,
    #[serde(default)]
    must_click: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct FileSet {
    /// `None`: the steps read by every invite (Standard).
    name: Option<String>,
    steps: Vec<FileStep>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct File {
    format: String,
    version: u32,
    sets: Vec<FileSet>,
}

const FILE_FORMAT: &str = "bottleship-join-steps";

/// Every set and step as the text of a steps file. It holds only the words,
/// the buttons, which part and which set: not which app a step is for, not
/// the invites, nothing about the people.
pub fn export(db: &Connection) -> rusqlite::Result<String> {
    let steps = list(db)?;
    let mut sets_out = Vec::new();
    let mut groups: Vec<(Option<i64>, Option<String>)> = vec![(None, None)];
    for set in sets(db)? {
        groups.push((Some(set.id), Some(set.name)));
    }
    for (id, name) in groups {
        let steps: Vec<FileStep> = steps
            .iter()
            .filter(|step| step.set_id == id)
            .map(|step| {
                let (label, url) = step.button.clone().unwrap_or_default();
                FileStep {
                    phase: step.phase.word().to_string(),
                    title: step.title.clone(),
                    body: step.body.clone(),
                    button_label: label,
                    button_url: url,
                    must_click: step.must_click,
                }
            })
            .collect();
        if id.is_none() || !steps.is_empty() {
            sets_out.push(FileSet { name, steps });
        }
    }
    let file = File {
        format: FILE_FORMAT.to_string(),
        version: 1,
        sets: sets_out,
    };
    Ok(serde_json::to_string_pretty(&file).unwrap_or_default())
}

/// Adds the steps of a steps file after the ones there, and the sets it names
/// that are not there yet. Nothing is added unless every step is allowed (the
/// caller runs this in a transaction and keeps it only on `Ok`). Gives how
/// many steps were added.
pub fn import(db: &Connection, text: &str) -> rusqlite::Result<Result<usize, Problem>> {
    if text.len() > 400_000 {
        return Ok(Err(Problem::File));
    }
    let Ok(file) = serde_json::from_str::<File>(text) else {
        return Ok(Err(Problem::File));
    };
    if file.format != FILE_FORMAT || file.version != 1 {
        return Ok(Err(Problem::File));
    }
    let mut added = 0;
    for set in file.sets {
        let set_id = match set.name.as_deref().map(str::trim) {
            None => None,
            Some(name) => {
                let found: Option<i64> = db
                    .query_row("SELECT id FROM join_sets WHERE name = ?1", [name], |row| {
                        row.get(0)
                    })
                    .optional()?;
                match found {
                    Some(id) => Some(id),
                    None => match add_set(db, name)? {
                        Ok(id) => Some(id),
                        Err(_) => return Ok(Err(Problem::File)),
                    },
                }
            }
        };
        for step in set.steps {
            let Some(phase) = Phase::from_word(&step.phase) else {
                return Ok(Err(Problem::File));
            };
            let extras = Extras {
                phase,
                must_click: step.must_click,
                set_id,
            };
            match add_with(
                db,
                &step.title,
                &step.body,
                &step.button_label,
                &step.button_url,
                None,
                extras,
            )? {
                Ok(_) => added += 1,
                // Too many steps keeps its own words; any other fault is the
                // file's.
                Err(Problem::TooMany) => return Ok(Err(Problem::TooMany)),
                Err(_) => return Ok(Err(Problem::File)),
            }
        }
    }
    Ok(Ok(added))
}
