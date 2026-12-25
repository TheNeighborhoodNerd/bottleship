//! Incoming notices for a table (job 7, part B), so a donation site can tell
//! Bottleship about a gift without anyone typing it. Decided by Claude,
//! 2026-12-11: one general feature, because a data-only plugin can't run code.
//!
//! - The table has its own **secret address** (`/notice/<64 letters>`), kept
//!   only as a fingerprint, and the site's **verification token**, also only a
//!   fingerprint. A notice without that token is refused.
//! - A **field list** says which parts of the notice to keep. Everything not
//!   on the list is dropped before anything is written; the raw notice is
//!   never stored or logged, and a donor's name, e-mail or message is only
//!   kept if the admin lists it.
//! - A limit of 30 notices a minute for each table.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// What the activity log says made the row.
pub const LOG_LABEL: &str = "an incoming notice";
pub const MAX_MAPPING: usize = 1000;
pub const MAX_BODY: usize = 16 * 1024;
pub const PER_MINUTE: u32 = 30;
/// The longest value kept from a notice.
const MAX_VALUE: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub collection_id: i64,
    pub mapping: Vec<(String, String)>,
    pub made_by: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A line that isn't `field=name`, a field the table doesn't have, or
    /// nothing at all.
    MappingBad,
    TokenMissing,
    NoSuchTable,
    NoRandom,
}

fn fingerprint(text: &str) -> Vec<u8> {
    Sha256::digest(text.as_bytes()).to_vec()
}

/// `field=name` on each line: which table field takes which part of the
/// notice. A field only once. `fields` are the table's field keys.
pub fn parse_mapping(text: &str, fields: &[&str]) -> Result<Vec<(String, String)>, Refused> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (field, name) = line.split_once('=').ok_or(Refused::MappingBad)?;
        let (field, name) = (field.trim(), name.trim());
        let name_ok = !name.is_empty()
            && name.len() <= 60
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !fields.contains(&field) || !name_ok || out.iter().any(|(seen, _)| seen == field) {
            return Err(Refused::MappingBad);
        }
        out.push((field.to_string(), name.to_string()));
    }
    if out.is_empty() {
        Err(Refused::MappingBad)
    } else {
        Ok(out)
    }
}

fn mapping_text(mapping: &[(String, String)]) -> String {
    mapping
        .iter()
        .map(|(field, name)| format!("{field}={name}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// How the activity log says whether a table takes incoming notices.
pub const LOG_ON: &str = "incoming notices on";
pub const LOG_OFF: &str = "incoming notices off";
/// Before a new link was made, and after.
pub const LOG_BEFORE_NEW: &str = "incoming notices off, or an older link";
pub const LOG_NEW: &str = "incoming notices on, new link";

/// The name of the table with this number, for the activity log.
pub fn table_name(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT name FROM collections WHERE id = ?1",
        [id],
        |row| row.get(0),
    ))
}

/// Turns the notice on (or replaces it) for a table. Gives the secret
/// address's last part, shown once.
pub fn make(
    db: &Connection,
    collection_id: i64,
    mapping: &str,
    token: &str,
    made_by: i64,
    at: i64,
) -> rusqlite::Result<Result<String, Refused>> {
    let keys: Vec<String> = db
        .prepare("SELECT key FROM collection_fields WHERE collection_id = ?1")?
        .query_map([collection_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mapping = match parse_mapping(mapping, &keys) {
        Ok(mapping) => mapping,
        Err(refused) => return Ok(Err(refused)),
    };
    let token = token.trim();
    if token.is_empty() || token.len() > 200 || token.chars().any(char::is_control) {
        return Ok(Err(Refused::TokenMissing));
    }
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM collections WHERE id = ?1)",
        [collection_id],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(Err(Refused::NoSuchTable));
    }
    let Ok(secret) = crate::auth::new_token() else {
        return Ok(Err(Refused::NoRandom));
    };
    db.execute(
        "INSERT INTO collection_notices (collection_id, secret_hash, token_hash, mapping, made_by, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (collection_id) DO UPDATE SET
             secret_hash = excluded.secret_hash, token_hash = excluded.token_hash,
             mapping = excluded.mapping, made_by = excluded.made_by, made_at = excluded.made_at",
        params![collection_id, fingerprint(&secret), fingerprint(token), mapping_text(&mapping), made_by, at],
    )?;
    Ok(Ok(secret))
}

pub fn remove(db: &Connection, collection_id: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM collection_notices WHERE collection_id = ?1",
        [collection_id],
    )?;
    Ok(())
}

/// What is on for a table, for its settings page: the field list.
pub fn mapping_of(db: &Connection, collection_id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT mapping FROM collection_notices WHERE collection_id = ?1",
        [collection_id],
        |row| row.get(0),
    )
    .optional()
}

/// The notice behind a secret address, and whether `presented` is the
/// site's verification token. `None` when no table has that address.
pub fn find(
    db: &Connection,
    secret: &str,
    presented: &str,
) -> rusqlite::Result<Option<(Notice, bool)>> {
    let row: Option<(i64, Vec<u8>, String, Option<i64>)> = db
        .query_row(
            "SELECT collection_id, token_hash, mapping, made_by FROM collection_notices WHERE secret_hash = ?1",
            [fingerprint(secret)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    Ok(row.map(|(collection_id, token_hash, mapping, made_by)| {
        let same: bool =
            subtle::ConstantTimeEq::ct_eq(token_hash.as_slice(), fingerprint(presented).as_slice())
                .into();
        let mapping = mapping
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(field, name)| (field.to_string(), name.to_string()))
            .collect();
        (
            Notice {
                collection_id,
                mapping,
                made_by,
            },
            same,
        )
    }))
}

/// The notice's JSON, from a body: JSON itself, or a form with the JSON in
/// a `data` part (as Ko-fi sends it).
pub fn read_body(body: &[u8]) -> Option<Value> {
    if body.len() > MAX_BODY {
        return None;
    }
    let first = body.iter().find(|byte| !byte.is_ascii_whitespace())?;
    if *first == b'{' {
        return serde_json::from_slice(body).ok();
    }
    let data = form_urlencoded::parse(body)
        .find(|(name, _)| name == "data")?
        .1;
    serde_json::from_str(&data).ok()
}

/// The verification token a notice carries: its `verification_token` or
/// `token` part.
pub fn token_in(json: &Value) -> Option<&str> {
    ["verification_token", "token"]
        .iter()
        .find_map(|name| json.get(*name)?.as_str())
}

/// The values to write: only the listed parts, as text, cut to a sane
/// length. A part that is missing is left empty (the table's own rules then
/// decide if that is allowed).
pub fn values(notice: &Notice, json: &Value) -> Vec<(String, String)> {
    notice
        .mapping
        .iter()
        .filter_map(|(field, name)| {
            let text = match json.get(name)? {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => return None,
            };
            Some((field.clone(), text.chars().take(MAX_VALUE).collect()))
        })
        .collect()
}

static RECENT: Mutex<Option<HashMap<i64, (i64, u32)>>> = Mutex::new(None);

/// Whether this table may take another notice now (30 in a minute).
pub fn allow(collection_id: i64, now: i64) -> bool {
    let mut guard = RECENT.lock().unwrap_or_else(PoisonError::into_inner);
    let map = guard.get_or_insert_with(HashMap::new);
    let minute = now / 60;
    let entry = map.entry(collection_id).or_insert((minute, 0));
    if entry.0 != minute {
        *entry = (minute, 0);
    }
    entry.1 += 1;
    entry.1 <= PER_MINUTE
}

#[cfg(test)]
#[path = "notices_tests.rs"]
mod tests;
