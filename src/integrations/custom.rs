//! The "Make your own" integration (a custom API).
//!
//! An admin describes one app's answer on a form: where to ask, how to sign
//! in, and which values to show. This module writes that as an ordinary
//! integration file (docs/INTEGRATIONS.md) and reads it back through
//! [`super::read`], the review an uploaded plugin's file gets. Nothing here
//! can do more than such a file: it has no way to name a host, post, run
//! anything or set a header, and the address and key still come from an app
//! connection.

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

/// Most values one custom integration shows.
pub const MOST_VALUES: usize = 8;
/// Longest label, in characters.
const MOST_LABEL: usize = 40;
/// Longest name, in characters.
pub const MOST_NAME: usize = 60;
/// Longest path or value path, in characters.
const MOST_PATH: usize = 200;
/// Seconds between reads: never faster than the shortest any file may ask.
pub const LEAST_EVERY: u64 = 30;
pub const MOST_EVERY: u64 = 86_400;
/// Most custom integrations (each one is a file that is read on every look).
pub const MOST_CUSTOM: i64 = 30;

/// How the key is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    None,
    Bearer,
    Basic,
    Header,
    Query,
}

impl SignIn {
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Bearer => "bearer",
            Self::Basic => "basic",
            Self::Header => "header",
            Self::Query => "query",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "bearer" => Self::Bearer,
            "basic" => Self::Basic,
            "header" => Self::Header,
            "query" => Self::Query,
            _ => Self::None,
        }
    }

    /// Whether the form must also say the header's or parameter's name.
    pub fn needs_name(self) -> bool {
        matches!(self, Self::Header | Self::Query)
    }
}

/// How one value is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Text,
    /// A number with one decimal.
    Decimal,
    /// A whole number.
    Whole,
    /// A number with thousands commas.
    Thousands,
    /// Bytes as `1.2 GB`.
    Size,
    /// Seconds as `3 h 20 min`.
    Duration,
}

impl How {
    pub const ALL: [How; 6] = [
        How::Text,
        How::Decimal,
        How::Whole,
        How::Thousands,
        How::Size,
        How::Duration,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Decimal => "decimal",
            Self::Whole => "whole",
            Self::Thousands => "thousands",
            Self::Size => "size",
            Self::Duration => "duration",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|how| how.key() == key)
            .unwrap_or(Self::Text)
    }

    /// The template modifier that writes it.
    fn modifier(self) -> &'static str {
        match self {
            Self::Text => "string",
            Self::Decimal => "decimal",
            Self::Whole => "round",
            Self::Thousands => "grouped",
            Self::Size => "size",
            Self::Duration => "duration",
        }
    }
}

/// One value to show: a label, where it is in the answer, and how to write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value1 {
    pub label: String,
    pub path: String,
    pub how: How,
}

/// What the form says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    pub sign_in: SignIn,
    /// The header's or parameter's name, for those sign-ins.
    pub sign_in_name: String,
    /// The path asked, on the connection's address: `/api/stats`.
    pub path: String,
    /// Where a list is in the answer (`data.items`); empty: the answer is one
    /// thing and each value is a line of its own.
    pub rows: String,
    pub values: Vec<Value1>,
    /// Seconds between reads; None: every 30 seconds like any widget.
    pub every: Option<u64>,
}

/// Why the form was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Name,
    Path,
    Rows,
    SignInName,
    NoValues,
    TooManyValues,
    Label,
    ValuePath,
    Every,
    /// The finished file didn't pass the review.
    Review,
    TooMany,
}

fn letters_ok(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A path in the answer: `data.items.0.name`: words joined by dots.
pub fn answer_path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.chars().count() <= MOST_PATH
        && path
            .split('.')
            .all(|part| !part.is_empty() && letters_ok(part))
}

/// A path on the app: starts with `/`, plain characters only. Placeholders,
/// `..`, a second `/` at the start, a host, spaces and percent signs are out.
pub fn request_path_ok(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains("..")
        && path.chars().count() <= MOST_PATH
        && path.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '/' | '-' | '_' | '.' | '?' | '&' | '=' | ',' | ':' | '~')
        })
}

fn label_ok(label: &str) -> bool {
    let trimmed = label.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= MOST_LABEL
        && !trimmed
            .chars()
            .any(|c| c.is_control() || c == '{' || c == '}' || c == '|')
}

/// The key a name makes: `custom-` and up to 24 letters, digits and dashes.
pub fn key_for(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if slug.len() >= 24 {
            break;
        }
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    format!("custom-{}", if slug.is_empty() { "api" } else { slug })
}

/// Checks `spec` and writes its integration file.
pub fn build(spec: &Spec, key: &str) -> Result<Vec<u8>, Why> {
    let name = spec.name.trim();
    if name.is_empty() || name.chars().count() > MOST_NAME || name.chars().any(|c| c.is_control()) {
        return Err(Why::Name);
    }
    if !request_path_ok(&spec.path) {
        return Err(Why::Path);
    }
    if !spec.rows.is_empty() && !answer_path_ok(&spec.rows) {
        return Err(Why::Rows);
    }
    if spec.sign_in.needs_name()
        && (spec.sign_in_name.is_empty()
            // A parameter's name is at most 32 for the file review.
            || spec.sign_in_name.len() > if spec.sign_in == SignIn::Query { 32 } else { 40 }
            || !spec
                .sign_in_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    {
        return Err(Why::SignInName);
    }
    if spec.values.is_empty() {
        return Err(Why::NoValues);
    }
    if spec.values.len() > MOST_VALUES {
        return Err(Why::TooManyValues);
    }
    if let Some(every) = spec.every
        && !(LEAST_EVERY..=MOST_EVERY).contains(&every)
    {
        return Err(Why::Every);
    }
    let mut words = serde_json::Map::new();
    let mut names: Vec<String> = Vec::new();
    for (at, value) in spec.values.iter().enumerate() {
        if !label_ok(&value.label) {
            return Err(Why::Label);
        }
        if !answer_path_ok(&value.path) {
            return Err(Why::ValuePath);
        }
        let word = format!("v{at}");
        // In a list, the first value is the line and the rest its details,
        // so only the value is written; in a single answer each line says
        // what it is.
        let template = if spec.rows.is_empty() {
            format!(
                "{}: {{{}|{}}}",
                value.label.trim(),
                value.path,
                value.how.modifier()
            )
        } else if at == 0 {
            format!("{{{}|{}}}", value.path, value.how.modifier())
        } else {
            format!(
                "{}: {{{}|{}}}",
                value.label.trim(),
                value.path,
                value.how.modifier()
            )
        };
        words.insert(word.clone(), Value::String(template));
        names.push(word);
    }
    let lines: Vec<Value> = if spec.rows.is_empty() {
        names
            .iter()
            .enumerate()
            .map(|(at, word)| {
                // A one-row answer: the first value must be there, or the
                // widget says the answer isn't what was expected.
                let mut line = json!({"main": [word]});
                if at == 0 {
                    line["needed"] = json!(true);
                }
                line
            })
            .collect()
    } else {
        vec![json!({"main": [names[0]], "detail": &names[1..]})]
    };
    let sign_in = match spec.sign_in {
        SignIn::None => json!({"style": "none"}),
        SignIn::Bearer => json!({"style": "bearer"}),
        SignIn::Basic => json!({"style": "basic"}),
        SignIn::Header => json!({"style": "header", "name": spec.sign_in_name}),
        SignIn::Query => json!({"style": "query", "name": spec.sign_in_name}),
    };
    let mut read = json!({"path": spec.path, "lines": lines});
    if !spec.rows.is_empty() {
        read["rows"] = json!(spec.rows);
        read["limit"] = json!(8);
    }
    let mut file = json!({
        "format": 1,
        "key": key,
        "name": name,
        "version": "1.0.0",
        "needs_key": spec.sign_in != SignIn::None,
        "sign_in": sign_in,
        "reads": [read],
        "words": words,
        "actions": [],
    });
    if let Some(every) = spec.every {
        file["every"] = json!(every);
    }
    let boxes: &[&str] = match spec.sign_in {
        SignIn::None => &[],
        SignIn::Basic => &["User name", "Password"],
        SignIn::Bearer => &["Token"],
        _ => &["Key"],
    };
    file["ask"] = json!({ "boxes": boxes });
    let bytes = serde_json::to_vec(&file).map_err(|_| Why::Review)?;
    // The same review an uploaded file gets.
    super::read(&bytes).map_err(|_| Why::Review)?;
    Ok(bytes)
}

/// A custom integration kept: its key, name and file.
#[derive(Debug, Clone)]
pub struct Kept {
    pub key: String,
    pub name: String,
    pub data: Vec<u8>,
}

/// Every custom integration, by name.
pub fn all(db: &Connection) -> rusqlite::Result<Vec<Kept>> {
    db.prepare("SELECT key, name, data FROM custom_integrations ORDER BY lower(name), key")?
        .query_map([], |row| {
            Ok(Kept {
                key: row.get(0)?,
                name: row.get(1)?,
                data: row.get(2)?,
            })
        })?
        .collect()
}

/// Saves a new one from `spec`. A name that makes a key already used gets a
/// number after it. Returns its key.
pub fn add(db: &Connection, spec: &Spec, now: i64) -> rusqlite::Result<Result<String, Why>> {
    let count: i64 = db.query_row("SELECT COUNT(*) FROM custom_integrations", [], |r| r.get(0))?;
    if count >= MOST_CUSTOM {
        return Ok(Err(Why::TooMany));
    }
    let base = key_for(&spec.name);
    let mut key = base.clone();
    let mut number = 2;
    while db
        .query_row(
            "SELECT 1 FROM custom_integrations WHERE key = ?1",
            [&key],
            |_| Ok(()),
        )
        .optional()?
        .is_some()
        || super::BUILT_IN.iter().any(|(built, _)| *built == key)
        || plugin_has(db, &key)?
    {
        let tail = format!("-{number}");
        key = format!("{}{tail}", &base[..base.len().min(32 - tail.len())]);
        number += 1;
    }
    let data = match build(spec, &key) {
        Ok(data) => data,
        Err(why) => return Ok(Err(why)),
    };
    db.execute(
        "INSERT INTO custom_integrations (key, name, data, created_at) VALUES (?1, ?2, ?3, ?4)",
        (&key, spec.name.trim(), &data, now),
    )?;
    Ok(Ok(key))
}

/// Whether an installed plugin's integration file has this key (it would
/// replace the one made here, unseen).
fn plugin_has(db: &Connection, key: &str) -> rusqlite::Result<bool> {
    let files: Vec<Vec<u8>> = db
        .prepare("SELECT data FROM plugin_files WHERE kind = 'integration'")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(files
        .iter()
        .any(|data| super::read_any(data).is_ok_and(|found| found.key == key)))
}

/// Takes one away, unless a connection still uses it. Returns whether it went.
pub fn remove(db: &Connection, key: &str) -> rusqlite::Result<bool> {
    let used: i64 = db.query_row(
        "SELECT COUNT(*) FROM app_connections WHERE kind = ?1",
        [key],
        |r| r.get(0),
    )?;
    if used > 0 {
        return Ok(false);
    }
    Ok(db.execute("DELETE FROM custom_integrations WHERE key = ?1", [key])? > 0)
}

#[cfg(test)]
mod tests;
