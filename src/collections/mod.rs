//! Collections (roadmap step 27b, f94): small tables of named fields that an
//! admin, or an editor the admin chooses, fills in, and that show on pages
//! (as a plugin's block), on hosted websites (placeholders) and at a public
//! JSON address.
//!
//! - A collection is made from a **shape** a plugin brings (the Goals
//!   plugin's `goal`: name, goal, raised, note, and a progress bar), or
//!   plain, with fields the owner adds.
//! - Every value is checked against its field's kind on every write
//!   ([`check_value`]): money as whole cents, never floats; links only of
//!   the kinds page text allows.
//! - Who may see it is the usual rule ([`crate::access::may_see`]); who may
//!   change its rows is a second rule of the same kind. Only admins change
//!   its settings and fields.
//! - Each row keeps its last [`KEEP_VERSIONS`] versions, for "Put this
//!   version back".

pub mod csv;
pub mod embed;
pub mod notices;
pub mod ready;
pub mod shape;
pub mod view;
pub mod views;

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value};

use crate::access::{Access, Viewer, may_see};
use crate::auth::{AccountId, AdminSession, AuthError, Event, GroupId};
use crate::db::Db;

pub use shape::{Block, Shape, ShapeRefused};

pub const MAX_COLLECTIONS: usize = 50;
pub const MAX_FIELDS: usize = 20;
pub const MAX_ROWS: usize = 1_000;
pub const MAX_TEXT_CHARS: usize = 500;
/// Longest long text.
pub const MAX_LONG_TEXT_CHARS: usize = 5_000;
/// Most choices on a choice field, and the longest of them.
pub const MAX_OPTIONS: usize = 30;
pub const MAX_OPTION_CHARS: usize = 60;
pub const MAX_NAME_CHARS: usize = 60;
pub const MAX_LABEL_CHARS: usize = 40;
pub const MAX_SLUG_CHARS: usize = 60;
pub const MAX_KEY_CHARS: usize = 32;
pub const MAX_CURRENCY_CHARS: usize = 4;
/// The most money a value may hold, in cents (a hundred billion).
pub const MAX_CENTS: i64 = 10_000_000_000_000;
/// Versions kept for each row.
pub const KEEP_VERSIONS: usize = 20;

/// What a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Money,
    Date,
    Link,
    YesNo,
    /// One of a list the admin wrote (up to 30).
    Choice,
    /// Text of up to 5,000 letters.
    LongText,
}

impl FieldKind {
    pub const ALL: [Self; 8] = [
        Self::Text,
        Self::Number,
        Self::Money,
        Self::Date,
        Self::Link,
        Self::YesNo,
        Self::Choice,
        Self::LongText,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Money => "money",
            Self::Date => "date",
            Self::Link => "link",
            Self::YesNo => "yes_no",
            Self::Choice => "choice",
            Self::LongText => "long_text",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// Money and numbers can be added up and drawn as a bar.
    pub fn is_amount(self) -> bool {
        matches!(self, Self::Money | Self::Number)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    /// The choices of a [`FieldKind::Choice`]; empty for the other kinds.
    pub options: Vec<String>,
    /// An empty new value is refused.
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CollectionId(i64);

impl CollectionId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }
    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RowId(i64);

impl RowId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }
    pub fn get(self) -> i64 {
        self.0
    }
}

/// A collection's settings and fields (not its rows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: CollectionId,
    pub slug: String,
    pub name: String,
    /// The plugin and shape it was made from (`None`: plain).
    pub shape: Option<(String, String)>,
    pub currency: String,
    pub access: Access,
    /// Who besides admins may change its rows. [`Access::Admins`]: nobody
    /// else. Never [`Access::Everyone`].
    pub editors: Access,
    pub version: i64,
    /// When it was made: with the id and version, the JSON address's cache
    /// tag (an id can be used again after a delete).
    pub made_at: i64,
    pub fields: Vec<Field>,
}

impl Collection {
    pub fn visible_to(&self, viewer: &Viewer) -> bool {
        may_see(&self.access.visibility(), viewer)
    }

    /// May this person change its rows? Admins always may; signed-out
    /// visitors never may, whatever the rule says.
    pub fn editable_by(&self, viewer: &Viewer) -> bool {
        match viewer {
            Viewer::Admin => true,
            Viewer::Anonymous => false,
            // Changing rows means seeing them: an editor must be allowed to
            // see the collection too (2026-11-17 review).
            Viewer::Member { .. } => {
                !matches!(self.editors, Access::Admins | Access::Everyone)
                    && may_see(&self.editors.visibility(), viewer)
                    && self.visible_to(viewer)
            }
        }
    }

    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.key == key)
    }
}

/// One row: its values by field key (missing or `null` means empty).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: RowId,
    pub values: Map<String, Value>,
    pub changed_at: i64,
    /// Who changed it last, if their account still exists.
    pub changed_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowVersion {
    pub id: i64,
    pub values: Map<String, Value>,
    pub changed_at: i64,
    pub changed_by: Option<String>,
}

/// A collection's settings, as an admin sets them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub name: String,
    pub currency: String,
    pub access: Access,
    pub editors: Access,
}

/// Why a typed value was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueRefused {
    TextTooLong,
    NotANumber,
    NotMoney,
    NotADate,
    NotALink,
    /// Not one of the field's choices.
    NotAChoice,
    /// The field must be filled in.
    Required,
}

/// Why a change was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionRefused {
    NameMissing,
    NameTooLong,
    SlugTaken,
    TooManyCollections,
    CurrencyBad,
    LabelMissing,
    LabelTooLong,
    /// A field with this key (made from the label) is already there.
    FieldTaken,
    TooManyFields,
    /// The collection's block needs this field.
    FieldNeeded,
    /// The choices: 2 to 30, each 1 to 60 letters, none twice.
    OptionsBad,
    TooManyRows,
    /// A value, by its field's key.
    Value(String, ValueRefused),
    /// Editors can never be "everyone".
    EditorsTooWide,
}

/// The choices as stored: one to a line.
fn split_options(stored: &str) -> Vec<String> {
    stored
        .lines()
        .map(str::to_string)
        .filter(|line| !line.is_empty())
        .collect()
}

/// The choices as typed (one to a line): trimmed, without blank lines.
/// `None` unless there are 2 to 30, each 1 to 60 plain letters, none twice
/// (ignoring case).
pub fn parse_options(typed: &str) -> Option<Vec<String>> {
    let mut found: Vec<String> = Vec::new();
    for line in typed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.chars().count() > MAX_OPTION_CHARS
            || line.chars().any(|c| c.is_control() || is_hidden_mark(c))
            || found
                .iter()
                .any(|known| known.to_lowercase() == line.to_lowercase())
        {
            return None;
        }
        found.push(line.to_string());
    }
    (2..=MAX_OPTIONS).contains(&found.len()).then_some(found)
}

/// [`check_value`] for a field of a table: a choice must be one of its
/// choices (or what the row already had, so removing a choice never breaks
/// the rows that use it), and a required field can't be left empty.
pub fn check_field(field: &Field, typed: &str, kept: Option<&str>) -> Result<Value, ValueRefused> {
    let value = check_value(field.kind, typed)?;
    if value.is_null() {
        return if field.required && field.kind != FieldKind::YesNo {
            Err(ValueRefused::Required)
        } else {
            Ok(value)
        };
    }
    if field.kind == FieldKind::Choice {
        let chosen = value.as_str().unwrap_or_default();
        if !field.options.iter().any(|option| option == chosen) && kept != Some(chosen) {
            return Err(ValueRefused::NotAChoice);
        }
    }
    Ok(value)
}

/// Checks what someone typed for a field and gives the value to store.
/// Empty means no value (`null`).
pub fn check_value(kind: FieldKind, typed: &str) -> Result<Value, ValueRefused> {
    let trimmed = typed.trim();
    if trimmed.is_empty() {
        return Ok(Value::Null);
    }
    match kind {
        FieldKind::Text | FieldKind::LongText | FieldKind::Choice => {
            // Line breaks are kept; other invisible characters are not.
            let text: String = typed
                .trim()
                .replace("\r\n", "\n")
                .chars()
                .filter(|c| *c == '\n' || !(c.is_control() || is_hidden_mark(*c)))
                .collect();
            let most = if kind == FieldKind::LongText {
                MAX_LONG_TEXT_CHARS
            } else {
                MAX_TEXT_CHARS
            };
            if text.chars().count() > most {
                return Err(ValueRefused::TextTooLong);
            }
            Ok(Value::String(text))
        }
        FieldKind::Number => {
            let (sign, digits) = match trimmed.strip_prefix('-') {
                Some(rest) => ("-", rest),
                None => ("", trimmed),
            };
            let digits = thousands_removed(digits).ok_or(ValueRefused::NotANumber)?;
            parse_hundredths(&digits).ok_or(ValueRefused::NotANumber)?;
            Ok(Value::String(format!("{sign}{digits}")))
        }
        FieldKind::Money => {
            // A currency sign in front is fine; a minus sign is not.
            if trimmed.contains('-') {
                return Err(ValueRefused::NotMoney);
            }
            // Up to 4 characters of currency sign in front, no letters.
            let number = trimmed.trim_start_matches(|c: char| !c.is_ascii_digit() && c != '.');
            let sign = trimmed.get(..trimmed.len() - number.len()).unwrap_or("");
            if sign.chars().count() > MAX_CURRENCY_CHARS || sign.chars().any(char::is_alphanumeric)
            {
                return Err(ValueRefused::NotMoney);
            }
            let digits = thousands_removed(number).ok_or(ValueRefused::NotMoney)?;
            let cents = parse_hundredths(&digits).ok_or(ValueRefused::NotMoney)?;
            Ok(Value::from(cents))
        }
        FieldKind::Date => {
            // A day (`2026-11-17`), or a day and a time (`2026-11-17 18:30`).
            // Both sort by their letters, so a day with no time comes first.
            let (day, time) = match trimmed.split_once(' ') {
                Some((day, time)) => (day, Some(time)),
                None => (trimmed, None),
            };
            let ok = day.len() == 10
                && day.parse::<jiff::civil::Date>().is_ok()
                && day.as_bytes().get(4) == Some(&b'-')
                && time.is_none_or(|time| {
                    time.len() == 5
                        && time.parse::<jiff::civil::Time>().is_ok()
                        && time.as_bytes().get(2) == Some(&b':')
                });
            if ok {
                Ok(Value::String(trimmed.to_string()))
            } else {
                Err(ValueRefused::NotADate)
            }
        }
        FieldKind::Link => {
            if trimmed.len() <= 2_000 && crate::content::body::safe_link(trimmed) {
                Ok(Value::String(trimmed.to_string()))
            } else {
                Err(ValueRefused::NotALink)
            }
        }
        FieldKind::YesNo => Ok(Value::Bool(matches!(trimmed, "1" | "yes" | "on" | "true"))),
    }
}

/// `1,234.5` without its commas; `None` if a comma isn't between groups of
/// three digits.
fn thousands_removed(text: &str) -> Option<String> {
    let whole = text.split('.').next().unwrap_or("");
    if whole.contains(',') {
        let groups: Vec<&str> = whole.split(',').collect();
        let ok = groups.first().is_some_and(|g| (1..=3).contains(&g.len()))
            && groups.iter().skip(1).all(|g| g.len() == 3);
        if !ok || text.split('.').skip(1).any(|part| part.contains(',')) {
            return None;
        }
    }
    Some(text.replace(',', ""))
}

/// Invisible marks that change how text reads (direction overrides,
/// zero-width characters), never kept in text.
fn is_hidden_mark(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// `12`, `12.5`, `12.50` as hundredths (1200, 1250, 1250). No sign, no
/// exponent, at most two decimals, at most [`MAX_CENTS`].
fn parse_hundredths(text: &str) -> Option<i64> {
    let (whole, part) = match text.split_once('.') {
        Some((whole, part)) => (whole, part),
        None => (text, ""),
    };
    if whole.is_empty() && part.is_empty() {
        return None;
    }
    if !whole.bytes().all(|b| b.is_ascii_digit())
        || !part.bytes().all(|b| b.is_ascii_digit())
        || part.len() > 2
        || whole.len() > 12
    {
        return None;
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let part: i64 = match part.len() {
        0 => 0,
        1 => part.parse::<i64>().ok()? * 10,
        _ => part.parse().ok()?,
    };
    let cents = whole.checked_mul(100)?.checked_add(part)?;
    (cents <= MAX_CENTS).then_some(cents)
}

/// An amount (money in cents, or a number) as hundredths, for adding up and
/// for bars. `None` for an empty or unreadable value.
pub fn hundredths(kind: FieldKind, value: &Value) -> Option<i64> {
    match (kind, value) {
        (FieldKind::Money, Value::Number(number)) => number.as_i64(),
        (FieldKind::Number, Value::String(text)) => match text.strip_prefix('-') {
            Some(rest) => parse_hundredths(rest).map(|n| -n),
            None => parse_hundredths(text),
        },
        _ => None,
    }
}

/// A stored value as it would be typed (money `120.50`, yes `1`), to be
/// checked again.
pub fn value_text(kind: FieldKind, value: &Value) -> String {
    match (kind, value) {
        (FieldKind::Money, Value::Number(number)) => number
            .as_i64()
            .map(|cents| format!("{}.{:02}", cents / 100, cents % 100))
            .unwrap_or_default(),
        (_, Value::Bool(true)) => "1".to_string(),
        (_, Value::String(text)) => text.clone(),
        (_, Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// Hundredths as money: `$1,234.50`.
pub fn money_words(currency: &str, cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.unsigned_abs();
    format!(
        "{sign}{currency}{}.{:02}",
        thousands(cents / 100),
        cents % 100
    )
}

fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A value as plain words (never markup: the caller escapes it). Yes/no is
/// left to the caller, which knows the language.
pub fn value_words(kind: FieldKind, value: &Value, currency: &str) -> String {
    match (kind, value) {
        (_, Value::Null) => String::new(),
        (FieldKind::Money, Value::Number(number)) => number
            .as_i64()
            .map(|cents| money_words(currency, cents))
            .unwrap_or_default(),
        (_, Value::String(text)) => text.clone(),
        (_, Value::Bool(true)) => "✓".to_string(),
        (_, Value::Bool(false)) => String::new(),
        _ => String::new(),
    }
}

/// A key made from a label: `Raised so far` → `raised-so-far`.
pub fn key_from(label: &str) -> String {
    let mut key = String::new();
    for c in label.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            key.push(c);
        } else if !key.ends_with('-') && !key.is_empty() {
            key.push('-');
        }
    }
    key.trim_end_matches('-')
        .chars()
        .take(MAX_KEY_CHARS)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

// ----- the store ------------------------------------------------------------------

/// The collections, kept in Bottleship's database.
#[derive(Clone)]
pub struct Collections {
    db: Db,
}

/// Who is changing rows: an admin, or an editor (checked by the caller with
/// [`Collection::editable_by`]).
#[derive(Debug, Clone, Copy)]
pub struct Changer {
    pub account: AccountId,
    pub from: IpAddr,
    /// A program's token acting for the admin who made it (step 35): its
    /// name goes in the activity log.
    pub via: Option<&'static str>,
}

fn read_fields(db: &Connection, id: i64) -> rusqlite::Result<Vec<Field>> {
    db.prepare(
        "SELECT key, label, kind, options, required FROM collection_fields
         WHERE collection_id = ?1 ORDER BY position, key",
    )?
    .query_map([id], |row| {
        let kind: String = row.get(2)?;
        Ok(Field {
            key: row.get(0)?,
            label: row.get(1)?,
            kind: FieldKind::from_key(&kind).unwrap_or(FieldKind::Text),
            options: split_options(&row.get::<_, String>(3)?),
            required: row.get::<_, bool>(4)?,
        })
    })?
    .collect()
}

fn read_groups(db: &Connection, table: &str, id: i64) -> rusqlite::Result<Vec<GroupId>> {
    db.prepare(&format!(
        "SELECT group_id FROM {table} WHERE collection_id = ?1 ORDER BY group_id"
    ))?
    .query_map([id], |row| row.get(0).map(GroupId::new))?
    .collect()
}

fn write_groups(db: &Connection, table: &str, id: i64, access: &Access) -> rusqlite::Result<()> {
    db.execute(
        &format!("DELETE FROM {table} WHERE collection_id = ?1"),
        [id],
    )?;
    if let Access::Groups(groups) = access {
        let mut add = db.prepare(&format!(
            "INSERT OR IGNORE INTO {table} (collection_id, group_id)
             SELECT ?1, id FROM groups WHERE id = ?2"
        ))?;
        for group in groups {
            add.execute((id, group.get()))?;
        }
    }
    Ok(())
}

const SELECT_COLLECTION: &str = "SELECT id, slug, name, plugin, shape, currency, visibility,
     min_rank, editors, editors_min_rank, version, made_at FROM collections";

fn read_collection(db: &Connection, row: &rusqlite::Row<'_>) -> rusqlite::Result<Collection> {
    let id: i64 = row.get(0)?;
    let plugin: Option<String> = row.get(3)?;
    let shape: Option<String> = row.get(4)?;
    let visibility: String = row.get(6)?;
    let min_rank: String = row.get(7)?;
    let editors: String = row.get(8)?;
    let editors_min_rank: String = row.get(9)?;
    let editors = match Access::from_words(
        &editors,
        &editors_min_rank,
        read_groups(db, "collection_edit_groups", id)?,
    ) {
        Access::Everyone => Access::Admins,
        other => other,
    };
    Ok(Collection {
        id: CollectionId(id),
        slug: row.get(1)?,
        name: row.get(2)?,
        shape: plugin.zip(shape),
        currency: row.get(5)?,
        access: Access::from_words(
            &visibility,
            &min_rank,
            read_groups(db, "collection_view_groups", id)?,
        ),
        editors,
        version: row.get(10)?,
        made_at: row.get(11)?,
        fields: read_fields(db, id)?,
    })
}

fn find(
    db: &Connection,
    filter: &str,
    value: &dyn rusqlite::ToSql,
) -> rusqlite::Result<Option<Collection>> {
    let mut statement = db.prepare(&format!("{SELECT_COLLECTION} WHERE {filter} = ?1"))?;
    let mut rows = statement.query([value])?;
    match rows.next()? {
        Some(row) => read_collection(db, row).map(Some),
        None => Ok(None),
    }
}

fn values_of(text: &str) -> Map<String, Value> {
    serde_json::from_str(text).unwrap_or_default()
}

fn bump(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE collections SET version = version + 1 WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

fn keep_version(
    db: &Connection,
    row: i64,
    fields: &str,
    now: i64,
    by: Option<i64>,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO collection_row_versions (row_id, fields, changed_at, changed_by)
         VALUES (?1, ?2, ?3, ?4)",
        (row, fields, now, by),
    )?;
    db.execute(
        "DELETE FROM collection_row_versions WHERE row_id = ?1 AND id NOT IN
             (SELECT id FROM collection_row_versions WHERE row_id = ?1
              ORDER BY id DESC LIMIT ?2)",
        (row, KEEP_VERSIONS as i64),
    )?;
    Ok(())
}

fn log(
    db: &Connection,
    now: i64,
    event: Event,
    who: &Changer,
    subject: &str,
) -> rusqlite::Result<()> {
    match who.via {
        None => crate::auth::record_change(db, now, event, who.account, who.from, subject),
        Some(via) => crate::auth::record_change(
            db,
            now,
            event,
            who.account,
            who.from,
            &[subject, " (", via, ")"].concat(),
        ),
    }
}

impl Collections {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction)?;
                transaction.commit()?;
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)
    }

    async fn read<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db.read(work).await.map_err(AuthError::Db)
    }

    /// Whether there is any collection at all: when there is none, hosted
    /// pages are never read for placeholders.
    pub async fn any(&self) -> Result<bool, AuthError> {
        self.read(|db| {
            db.query_row("SELECT EXISTS (SELECT 1 FROM collections)", [], |row| {
                row.get(0)
            })
        })
        .await
    }

    /// Every collection, by name.
    pub async fn list(&self) -> Result<Vec<Collection>, AuthError> {
        self.read(|db| {
            let mut statement = db.prepare(&format!(
                "{SELECT_COLLECTION} ORDER BY name COLLATE NOCASE, id"
            ))?;
            let mut rows = statement.query([])?;
            let mut found = Vec::new();
            while let Some(row) = rows.next()? {
                found.push(read_collection(db, row)?);
            }
            Ok(found)
        })
        .await
    }

    pub async fn get(&self, id: CollectionId) -> Result<Option<Collection>, AuthError> {
        self.read(move |db| find(db, "id", &id.0)).await
    }

    pub async fn by_slug(&self, slug: &str) -> Result<Option<Collection>, AuthError> {
        let slug = slug.to_string();
        self.read(move |db| find(db, "slug", &slug)).await
    }

    /// A collection and its rows, in order.
    pub async fn with_rows(&self, slug: &str) -> Result<Option<(Collection, Vec<Row>)>, AuthError> {
        let slug = slug.to_string();
        self.read(move |db| {
            let Some(collection) = find(db, "slug", &slug)? else {
                return Ok(None);
            };
            let rows = read_rows(db, collection.id.0)?;
            Ok(Some((collection, rows)))
        })
        .await
    }

    pub async fn rows(&self, id: CollectionId) -> Result<Vec<Row>, AuthError> {
        self.read(move |db| read_rows(db, id.0)).await
    }

    /// Makes a collection, admins only and nobody else seeing it, from a
    /// shape (its fields come with it) or plain (no fields yet).
    pub async fn create(
        &self,
        who: &AdminSession,
        name: &str,
        shape: Option<(String, String, Shape)>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<CollectionId, CollectionRefused>, AuthError> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Ok(Err(CollectionRefused::NameMissing));
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Ok(Err(CollectionRefused::NameTooLong));
        }
        let base = crate::content::slugify(&name)
            .chars()
            .take(MAX_SLUG_CHARS - 4)
            .collect::<String>();
        // "own" means "a plugin's own collections" in grants, so it is never
        // a collection's address (step 36 review, S2).
        let base = if base.is_empty() {
            "collection".to_string()
        } else if base == crate::capabilities::OWN {
            "own-collection".to_string()
        } else {
            base
        };
        let who = who.clone();
        self.run(move |db| {
            let count: i64 =
                db.query_row("SELECT COUNT(*) FROM collections", [], |row| row.get(0))?;
            if count as usize >= MAX_COLLECTIONS {
                return Ok(Err(CollectionRefused::TooManyCollections));
            }
            let mut slug = base.clone();
            for attempt in 2..=99 {
                let taken: bool = db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM collections WHERE slug = ?1)",
                    [&slug],
                    |row| row.get(0),
                )?;
                if !taken {
                    break;
                }
                slug = format!("{base}-{attempt}");
            }
            let (plugin, shape_key, fields) = match &shape {
                Some((plugin, key, shape)) => (
                    Some(plugin.clone()),
                    Some(key.clone()),
                    shape.fields.clone(),
                ),
                None => (None, None, Vec::new()),
            };
            let made = db.execute(
                "INSERT INTO collections (slug, name, plugin, shape, made_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                (&slug, &name, &plugin, &shape_key, now),
            );
            if let Err(rusqlite::Error::SqliteFailure(error, _)) = &made
                && error.code == rusqlite::ErrorCode::ConstraintViolation
            {
                return Ok(Err(CollectionRefused::SlugTaken));
            }
            made?;
            let id = db.last_insert_rowid();
            for (position, field) in fields.iter().enumerate() {
                db.execute(
                    "INSERT INTO collection_fields (collection_id, key, label, kind, position)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    (
                        id,
                        &field.key,
                        &field.label,
                        field.kind.key(),
                        position as i64,
                    ),
                )?;
            }
            crate::auth::record_admin_change(
                db,
                now,
                &who,
                Event::CollectionAdded,
                &name,
                None,
                from,
            )?;
            Ok(Ok(CollectionId(id)))
        })
        .await
    }

    /// Makes a ready-made table (#523 task 7): a plain table with its fields,
    /// open to admins only. Making one twice gives two names.
    pub async fn make_ready(
        &self,
        who: &AdminSession,
        ready: ready::Ready,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<CollectionId, CollectionRefused>, AuthError> {
        let taken: Vec<String> = self.list().await?.into_iter().map(|c| c.name).collect();
        let name = ready::free_name(ready, &taken);
        let id = match self.create(who, &name, None, from, now).await? {
            Ok(id) => id,
            Err(refused) => return Ok(Err(refused)),
        };
        for (label, kind, options) in ready.fields() {
            if let Err(refused) = self
                .add_field_full(who, id, label, *kind, options, false, from, now)
                .await?
            {
                return Ok(Err(refused));
            }
        }
        Ok(Ok(id))
    }

    /// Changes a collection's name, currency sign and who may see and edit
    /// it ([`Settings`]). False if it's gone.
    pub async fn update_settings(
        &self,
        who: &AdminSession,
        id: CollectionId,
        settings: Settings,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<bool, CollectionRefused>, AuthError> {
        let Settings {
            name,
            currency,
            access,
            editors,
        } = settings;
        let name = name.trim().to_string();
        let currency = currency.trim().to_string();
        if name.is_empty() {
            return Ok(Err(CollectionRefused::NameMissing));
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Ok(Err(CollectionRefused::NameTooLong));
        }
        if currency.is_empty()
            || currency.chars().count() > MAX_CURRENCY_CHARS
            || currency
                .chars()
                .any(|c| c.is_control() || c.is_ascii_digit())
        {
            return Ok(Err(CollectionRefused::CurrencyBad));
        }
        if editors == Access::Everyone {
            return Ok(Err(CollectionRefused::EditorsTooWide));
        }
        let who = who.clone();
        let done = self
            .run(move |db| {
                let changed = db.execute(
                "UPDATE collections SET name = ?2, currency = ?3, visibility = ?4, min_rank = ?5,
                     editors = ?6, editors_min_rank = ?7, version = version + 1
                 WHERE id = ?1",
                (
                    id.0,
                    &name,
                    &currency,
                    access.word(),
                    access.min_rank_word(),
                    editors.word(),
                    editors.min_rank_word(),
                ),
            )?;
                if changed == 0 {
                    return Ok(Ok(false));
                }
                write_groups(db, "collection_view_groups", id.0, &access)?;
                write_groups(db, "collection_edit_groups", id.0, &editors)?;
                crate::auth::record_admin_change(
                    db,
                    now,
                    &who,
                    Event::CollectionChanged,
                    &name,
                    None,
                    from,
                )?;
                Ok(Ok(true))
            })
            .await;
        // Who may see it may have changed: plugins' blocks are drawn again.
        if matches!(done, Ok(Ok(true))) {
            crate::codeplugins::forget_drawn(self.db.data_dir());
        }
        done
    }

    /// Adds a field at the end. Its key is made from the label.
    pub async fn add_field(
        &self,
        who: &AdminSession,
        id: CollectionId,
        label: &str,
        kind: FieldKind,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<bool, CollectionRefused>, AuthError> {
        self.add_field_full(who, id, label, kind, "", false, from, now)
            .await
    }

    /// [`Self::add_field`] with the choices (typed, one to a line) of a
    /// choice field, and whether the field must be filled in.
    #[allow(clippy::too_many_arguments)]
    pub async fn add_field_full(
        &self,
        who: &AdminSession,
        id: CollectionId,
        label: &str,
        kind: FieldKind,
        options: &str,
        required: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<bool, CollectionRefused>, AuthError> {
        let options = if kind == FieldKind::Choice {
            match parse_options(options) {
                Some(found) => found.join("\n"),
                None => return Ok(Err(CollectionRefused::OptionsBad)),
            }
        } else {
            String::new()
        };
        let label = label.trim().to_string();
        if label.is_empty() || key_from(&label).is_empty() {
            return Ok(Err(CollectionRefused::LabelMissing));
        }
        if label.chars().count() > MAX_LABEL_CHARS || label.chars().any(char::is_control) {
            return Ok(Err(CollectionRefused::LabelTooLong));
        }
        let key = key_from(&label);
        // `percent` means the progress bar's percent in placeholders.
        if key == "percent" {
            return Ok(Err(CollectionRefused::FieldTaken));
        }
        let who = who.clone();
        self.run(move |db| {
            let Some(collection) = find(db, "id", &id.0)? else {
                return Ok(Ok(false));
            };
            if collection.fields.len() >= MAX_FIELDS {
                return Ok(Err(CollectionRefused::TooManyFields));
            }
            if collection.field(&key).is_some() {
                return Ok(Err(CollectionRefused::FieldTaken));
            }
            db.execute(
                "INSERT INTO collection_fields (collection_id, key, label, kind, position, options, required)
                 VALUES (?1, ?2, ?3, ?4,
                     (SELECT COALESCE(MAX(position), -1) + 1 FROM collection_fields
                      WHERE collection_id = ?1), ?5, ?6)",
                (id.0, &key, &label, kind.key(), &options, required),
            )?;
            bump(db, id.0)?;
            crate::auth::record_admin_change(
                db,
                now,
                &who,
                Event::CollectionChanged,
                &collection.name,
                Some(("", &label)),
                from,
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// Removes a field and its values from every row (versions keep them).
    /// `needed` are the fields the collection's block draws, which can't go.
    pub async fn remove_field(
        &self,
        who: &AdminSession,
        id: CollectionId,
        key: &str,
        needed: Vec<String>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<bool, CollectionRefused>, AuthError> {
        if needed.iter().any(|field| field == key) {
            return Ok(Err(CollectionRefused::FieldNeeded));
        }
        let key = key.to_string();
        let who = who.clone();
        self.run(move |db| {
            let Some(collection) = find(db, "id", &id.0)? else {
                return Ok(Ok(false));
            };
            let Some(field) = collection.field(&key).cloned() else {
                return Ok(Ok(false));
            };
            db.execute(
                "DELETE FROM collection_fields WHERE collection_id = ?1 AND key = ?2",
                (id.0, &key),
            )?;
            for row in read_rows(db, id.0)? {
                let mut values = row.values;
                if values.remove(&key).is_some() {
                    db.execute(
                        "UPDATE collection_rows SET fields = ?2 WHERE id = ?1",
                        (row.id.0, Value::Object(values).to_string()),
                    )?;
                }
            }
            bump(db, id.0)?;
            crate::auth::record_admin_change(
                db,
                now,
                &who,
                Event::CollectionChanged,
                &collection.name,
                Some((&field.label, "")),
                from,
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// Deletes a collection and its rows. False if it's gone.
    pub async fn delete(
        &self,
        who: &AdminSession,
        id: CollectionId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let who = who.clone();
        self.run(move |db| {
            let name: Option<String> = db
                .query_row(
                    "SELECT name FROM collections WHERE id = ?1",
                    [id.0],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(name) = name else {
                return Ok(false);
            };
            db.execute("DELETE FROM collections WHERE id = ?1", [id.0])?;
            crate::auth::record_admin_change(
                db,
                now,
                &who,
                Event::CollectionDeleted,
                &name,
                None,
                from,
            )?;
            Ok(true)
        })
        .await
        .inspect(|deleted| {
            if *deleted {
                crate::codeplugins::forget_drawn(self.db.data_dir());
            }
        })
    }

    /// Checks typed values (field key to text) against the fields.
    fn checked(
        collection: &Collection,
        typed: &[(String, String)],
        old: Option<&Map<String, Value>>,
    ) -> Result<Map<String, Value>, CollectionRefused> {
        let mut values = Map::new();
        for field in &collection.fields {
            let text = typed
                .iter()
                .find(|(key, _)| *key == field.key)
                .map(|(_, text)| text.as_str())
                .unwrap_or("");
            let kept = old
                .and_then(|old| old.get(&field.key))
                .and_then(Value::as_str);
            let value = check_field(field, text, kept)
                .map_err(|refused| CollectionRefused::Value(field.key.clone(), refused))?;
            if !value.is_null() {
                values.insert(field.key.clone(), value);
            }
        }
        Ok(values)
    }

    /// Adds a row at the end (or at the top, with `first`).
    pub async fn add_row(
        &self,
        who: Changer,
        collection: &Collection,
        typed: Vec<(String, String)>,
        first: bool,
        now: i64,
    ) -> Result<Result<RowId, CollectionRefused>, AuthError> {
        let values = match Self::checked(collection, &typed, None) {
            Ok(values) => values,
            Err(refused) => return Ok(Err(refused)),
        };
        let id = collection.id.0;
        let name = collection.name.clone();
        self.run(move |db| {
            let count: i64 = db.query_row(
                "SELECT COUNT(*) FROM collection_rows WHERE collection_id = ?1",
                [id],
                |row| row.get(0),
            )?;
            if count as usize >= MAX_ROWS {
                return Ok(Err(CollectionRefused::TooManyRows));
            }
            let position: i64 = db.query_row(
                if first {
                    "SELECT COALESCE(MIN(position), 1) - 1 FROM collection_rows WHERE collection_id = ?1"
                } else {
                    "SELECT COALESCE(MAX(position), -1) + 1 FROM collection_rows WHERE collection_id = ?1"
                },
                [id],
                |row| row.get(0),
            )?;
            let fields = Value::Object(values).to_string();
            db.execute(
                "INSERT INTO collection_rows (collection_id, position, fields, changed_at, changed_by)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                (id, position, &fields, now, who.account.get()),
            )?;
            let row = db.last_insert_rowid();
            keep_version(db, row, &fields, now, Some(who.account.get()))?;
            bump(db, id)?;
            log(db, now, Event::CollectionRowChanged, &who, &name)?;
            Ok(Ok(RowId(row)))
        })
        .await
    }

    /// Adds many rows at the end, from a spreadsheet: all of them or none. Each
    /// is checked like a typed row; the first one refused is reported by its
    /// line in the file. Ok(Err(None)): there is no room for them all.
    pub async fn import_rows(
        &self,
        who: Changer,
        collection: &Collection,
        typed: Vec<Vec<(String, String)>>,
        now: i64,
    ) -> Result<Result<usize, Option<csv::RowRefused>>, AuthError> {
        let mut checked = Vec::with_capacity(typed.len());
        for (index, line) in typed.iter().enumerate() {
            match Self::checked(collection, line, None) {
                Ok(values) => checked.push(values),
                Err(CollectionRefused::Value(key, refused)) => {
                    let label = collection
                        .field(&key)
                        .map(|field| field.label.clone())
                        .unwrap_or(key);
                    return Ok(Err(Some(csv::RowRefused {
                        line: index + 2,
                        label,
                        refused,
                    })));
                }
                Err(_) => return Ok(Err(None)),
            }
        }
        let id = collection.id.0;
        let name = collection.name.clone();
        self.run(move |db| {
            let count: i64 = db.query_row(
                "SELECT COUNT(*) FROM collection_rows WHERE collection_id = ?1",
                [id],
                |row| row.get(0),
            )?;
            if count as usize + checked.len() > MAX_ROWS {
                return Ok(Err(None));
            }
            let position: i64 = db.query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM collection_rows WHERE collection_id = ?1",
                [id],
                |row| row.get(0),
            )?;
            let added = checked.len();
            for (position, values) in (position..).zip(checked) {
                let fields = Value::Object(values).to_string();
                db.execute(
                    "INSERT INTO collection_rows (collection_id, position, fields, changed_at, changed_by)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    (id, position, &fields, now, who.account.get()),
                )?;
                let row = db.last_insert_rowid();
                keep_version(db, row, &fields, now, Some(who.account.get()))?;
            }
            bump(db, id)?;
            log(db, now, Event::CollectionRowChanged, &who, &name)?;
            Ok(Ok(added))
        })
        .await
    }

    /// Changes a row's values. False if the row isn't in this collection.
    pub async fn update_row(
        &self,
        who: Changer,
        collection: &Collection,
        row: RowId,
        typed: Vec<(String, String)>,
        now: i64,
    ) -> Result<Result<bool, CollectionRefused>, AuthError> {
        let id = collection.id.0;
        let name = collection.name.clone();
        let collection = collection.clone();
        self.run(move |db| {
            // A choice the row already has stays allowed, even if it was
            // taken off the list since.
            let before: Option<String> = db
                .query_row(
                    "SELECT fields FROM collection_rows WHERE id = ?1 AND collection_id = ?2",
                    (row.0, id),
                    |row| row.get(0),
                )
                .optional()?;
            let old: Option<Map<String, Value>> = before
                .and_then(|json| serde_json::from_str::<Value>(&json).ok())
                .and_then(|value| value.as_object().cloned());
            let values = match Self::checked(&collection, &typed, old.as_ref()) {
                Ok(values) => values,
                Err(refused) => return Ok(Err(refused)),
            };
            let fields = Value::Object(values).to_string();
            let changed = db.execute(
                "UPDATE collection_rows SET fields = ?3, changed_at = ?4, changed_by = ?5
                 WHERE id = ?1 AND collection_id = ?2",
                (row.0, id, &fields, now, who.account.get()),
            )?;
            if changed == 0 {
                return Ok(Ok(false));
            }
            keep_version(db, row.0, &fields, now, Some(who.account.get()))?;
            bump(db, id)?;
            log(db, now, Event::CollectionRowChanged, &who, &name)?;
            Ok(Ok(true))
        })
        .await
    }

    /// Deletes a row. False if it isn't in this collection.
    pub async fn delete_row(
        &self,
        who: Changer,
        collection: &Collection,
        row: RowId,
        now: i64,
    ) -> Result<bool, AuthError> {
        let id = collection.id.0;
        let name = collection.name.clone();
        self.run(move |db| {
            let gone = db.execute(
                "DELETE FROM collection_rows WHERE id = ?1 AND collection_id = ?2",
                (row.0, id),
            )?;
            if gone == 0 {
                return Ok(false);
            }
            bump(db, id)?;
            log(db, now, Event::CollectionRowChanged, &who, &name)?;
            Ok(true)
        })
        .await
    }

    /// Moves a row one place up or down.
    pub async fn move_row(
        &self,
        who: Changer,
        collection: &Collection,
        row: RowId,
        up: bool,
        now: i64,
    ) -> Result<bool, AuthError> {
        let id = collection.id.0;
        let name = collection.name.clone();
        self.run(move |db| {
            let rows = read_rows(db, id)?;
            let Some(at) = rows.iter().position(|found| found.id == row) else {
                return Ok(false);
            };
            let other = if up { at.checked_sub(1) } else { Some(at + 1) };
            let Some(other) = other.and_then(|other| rows.get(other)) else {
                return Ok(false);
            };
            // Renumber all, then swap: positions may have gaps or repeats.
            for (position, found) in rows.iter().enumerate() {
                db.execute(
                    "UPDATE collection_rows SET position = ?2 WHERE id = ?1",
                    (found.id.0, position as i64),
                )?;
            }
            let (a, b) = (at as i64, if up { at as i64 - 1 } else { at as i64 + 1 });
            db.execute(
                "UPDATE collection_rows SET position = ?2 WHERE id = ?1",
                (row.0, b),
            )?;
            db.execute(
                "UPDATE collection_rows SET position = ?2 WHERE id = ?1",
                (other.id.0, a),
            )?;
            bump(db, id)?;
            log(db, now, Event::CollectionRowChanged, &who, &name)?;
            Ok(true)
        })
        .await
    }

    /// A row's saved versions, newest first.
    pub async fn versions(
        &self,
        collection: &Collection,
        row: RowId,
    ) -> Result<Option<Vec<RowVersion>>, AuthError> {
        let id = collection.id.0;
        self.read(move |db| {
            let here: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM collection_rows WHERE id = ?1 AND collection_id = ?2)",
                (row.0, id),
                |found| found.get(0),
            )?;
            if !here {
                return Ok(None);
            }
            let versions = db
                .prepare(
                    "SELECT v.id, v.fields, v.changed_at, a.username
                     FROM collection_row_versions v LEFT JOIN accounts a ON a.id = v.changed_by
                     WHERE v.row_id = ?1 ORDER BY v.id DESC",
                )?
                .query_map([row.0], |found| {
                    let fields: String = found.get(1)?;
                    Ok(RowVersion {
                        id: found.get(0)?,
                        values: values_of(&fields),
                        changed_at: found.get(2)?,
                        changed_by: found.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Some(versions))
        })
        .await
    }

    /// Puts an old version back (as a new version). Values for fields that
    /// were removed since are dropped. False if it isn't this row's.
    pub async fn restore(
        &self,
        who: Changer,
        collection: &Collection,
        row: RowId,
        version: i64,
        now: i64,
    ) -> Result<bool, AuthError> {
        let id = collection.id.0;
        let name = collection.name.clone();
        let fields: Vec<Field> = collection.fields.clone();
        self.run(move |db| {
            let old: Option<String> = db
                .query_row(
                    "SELECT v.fields FROM collection_row_versions v
                     JOIN collection_rows r ON r.id = v.row_id
                     WHERE v.id = ?1 AND v.row_id = ?2 AND r.collection_id = ?3",
                    (version, row.0, id),
                    |found| found.get(0),
                )
                .optional()?;
            let Some(old) = old else {
                return Ok(false);
            };
            // Each old value is checked again against its field as it is
            // now (2026-11-17 review): a field removed and added back as
            // another kind must not bring back a value it would refuse.
            let old = values_of(&old);
            let mut values = Map::new();
            for field in &fields {
                let Some(value) = old.get(&field.key) else {
                    continue;
                };
                if let Ok(checked) =
                    check_field(field, &value_text(field.kind, value), value.as_str())
                    && !checked.is_null()
                {
                    values.insert(field.key.clone(), checked);
                }
            }
            let fields = Value::Object(values).to_string();
            db.execute(
                "UPDATE collection_rows SET fields = ?2, changed_at = ?3, changed_by = ?4
                 WHERE id = ?1",
                (row.0, &fields, now, who.account.get()),
            )?;
            keep_version(db, row.0, &fields, now, Some(who.account.get()))?;
            bump(db, id)?;
            log(db, now, Event::CollectionRowChanged, &who, &name)?;
            Ok(true)
        })
        .await
    }

    /// The collections this signed-in person may edit but isn't an admin
    /// of, for their account page.
    pub async fn editable_by(&self, viewer: &Viewer) -> Result<Vec<Collection>, AuthError> {
        Ok(self
            .list()
            .await?
            .into_iter()
            .filter(|collection| !matches!(viewer, Viewer::Admin) && collection.editable_by(viewer))
            .collect())
    }
}

/// The names of collections made from a plugin's kinds of collection (by
/// its key), for the install page (step 36 review, S3).
/// Empty when there are none.
pub fn made_by_plugin(db: &Connection, plugin: &str) -> rusqlite::Result<String> {
    let names: Vec<String> = db
        .prepare("SELECT name FROM collections WHERE plugin = ?1 ORDER BY name")?
        .query_map([plugin], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(names.join(", "))
}

fn read_rows(db: &Connection, id: i64) -> rusqlite::Result<Vec<Row>> {
    db.prepare(
        "SELECT r.id, r.fields, r.changed_at, a.username
         FROM collection_rows r LEFT JOIN accounts a ON a.id = r.changed_by
         WHERE r.collection_id = ?1 ORDER BY r.position, r.id",
    )?
    .query_map([id], |row| {
        let fields: String = row.get(1)?;
        Ok(Row {
            id: RowId(row.get(0)?),
            values: values_of(&fields),
            changed_at: row.get(2)?,
            changed_by: row.get(3)?,
        })
    })?
    .collect()
}

// ----- the three ways out ----------------------------------------------------------

/// The first row's value of a field, as words.
fn first_value(collection: &Collection, rows: &[Row], key: &str) -> String {
    let Some(field) = collection.field(key) else {
        return String::new();
    };
    let words = rows
        .first()
        .and_then(|row| row.values.get(key))
        .map(|value| value_words(field.kind, value, &collection.currency))
        .unwrap_or_default();
    // A second guard: a link that page text couldn't hold is never filled in.
    if field.kind == FieldKind::Link && !crate::content::body::safe_link(&words) {
        return String::new();
    }
    words
}

/// What a hosted-website placeholder (`{{bs:<slug>.<what>}}`, given here
/// as `<what>`) stands for: `<field>` (the first row's), `<field>.total`
/// (an amount added up over all rows) or `percent` (the first row's value
/// over its maximum, for a collection whose block is a progress bar).
/// Plain words; the caller escapes them.
pub fn placeholder_words(
    collection: &Collection,
    rows: &[Row],
    what: &str,
    block: Option<&Block>,
) -> String {
    if what == "percent" {
        if let Some(Block::Progress(progress)) = block {
            return rows
                .first()
                .and_then(|row| progress.percent(collection, row))
                .map(|percent| percent.to_string())
                .unwrap_or_default();
        }
        return String::new();
    }
    if let Some(key) = what.strip_suffix(".total") {
        let Some(field) = collection.field(key).filter(|field| field.kind.is_amount()) else {
            return String::new();
        };
        let total = rows
            .iter()
            .filter_map(|row| row.values.get(key))
            .filter_map(|value| hundredths(field.kind, value))
            .fold(0i64, i64::saturating_add);
        return match field.kind {
            FieldKind::Money => money_words(&collection.currency, total),
            _ => number_words(total),
        };
    }
    first_value(collection, rows, what)
}

/// Hundredths as a plain number: `12`, `12.5`.
fn number_words(hundredths: i64) -> String {
    let sign = if hundredths < 0 { "-" } else { "" };
    let n = hundredths.unsigned_abs();
    match n % 100 {
        0 => format!("{sign}{}", n / 100),
        part if part % 10 == 0 => format!("{sign}{}.{}", n / 100, part / 10),
        part => format!("{sign}{}.{part:02}", n / 100),
    }
}

/// HTML-escapes text for a placeholder (in page text or a quoted attribute).
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            // So a value can't end a script's string early.
            '\\' => out.push_str("&#92;"),
            _ => out.push(c),
        }
    }
    out
}

/// A collection as a visitor may see it: its rows, and its block (`None`
/// when its plugin is off).
pub type Shown = (Collection, Vec<Row>, Option<Block>);

/// The slugs a hosted page's placeholders name, so the caller can load them.
pub fn placeholder_slugs(html: &str) -> Vec<String> {
    let mut slugs = Vec::new();
    for piece in html.split("{{bs:").skip(1) {
        if let Some(inside) = piece.split_once("}}").map(|(inside, _)| inside.trim())
            && let Some((slug, _)) = inside.split_once('.')
            && !slugs.iter().any(|known| known == slug)
            && slugs.len() < 20
        {
            slugs.push(slug.to_string());
        }
    }
    slugs
}

/// The most rows a list or cards view draws on a page (a table may
/// hold more, up to [`MAX_ROWS`]; a page of them would be megabytes).
pub const MOST_ROWS_DRAWN: usize = 300;

/// The rows a view draws: at most [`MOST_ROWS_DRAWN`] of them, the first ones.
pub fn most_rows(rows: &[Row]) -> &[Row] {
    rows.get(..MOST_ROWS_DRAWN).unwrap_or(rows)
}

/// The most placeholders filled in one page.
pub const MAX_PLACEHOLDERS: usize = 1_000;
/// Placeholders after the filled page reaches this size stay empty.
pub const MAX_FILLED_BYTES: usize = 4 * 1024 * 1024;

/// Fills `{{bs:<slug>.<what>}}` in a hosted page. `lookup` gives a
/// collection the visitor may see (with its rows and block); anything else,
/// or anything unknown, becomes empty, so a private collection reveals
/// nothing. Every value is escaped.
pub fn fill_placeholders<'a>(html: &str, lookup: &dyn Fn(&str) -> Option<&'a Shown>) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut filled = 0usize;
    while let Some(start) = rest.find("{{bs:") {
        out.push_str(rest.get(..start).unwrap_or(""));
        let after = rest.get(start + 5..).unwrap_or("");
        let Some(end) = after.find("}}") else {
            out.push_str(rest.get(start..).unwrap_or(""));
            return out;
        };
        let inside = after.get(..end).unwrap_or("").trim();
        filled += 1;
        // Bounded (2026-11-17 review): a page can't be made to grow without
        // end by repeating placeholders; past the limits they are empty.
        let within = filled <= MAX_PLACEHOLDERS && out.len() <= MAX_FILLED_BYTES;
        let words = match inside.split_once('.') {
            Some((slug, what))
                if within
                    && !slug.is_empty()
                    && inside.len() <= 100
                    && !inside.contains(['{', '<']) =>
            {
                lookup(slug)
                    .map(|(collection, rows, block)| {
                        placeholder_words(collection, rows, what, block.as_ref())
                    })
                    .unwrap_or_default()
            }
            _ => String::new(),
        };
        out.push_str(&escape(&words));
        rest = after.get(end + 2..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// A public collection as JSON for `/data/<slug>.json`: money as a decimal
/// string, so scripts get no rounding errors.
pub fn json(collection: &Collection, rows: &[Row]) -> Value {
    let fields: Vec<Value> = collection
        .fields
        .iter()
        .map(|field| {
            serde_json::json!({"key": field.key, "label": field.label, "kind": field.kind.key()})
        })
        .collect();
    let rows: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut out = Map::new();
            for field in &collection.fields {
                let value = row.values.get(&field.key).cloned().unwrap_or(Value::Null);
                let value = match (field.kind, &value) {
                    (FieldKind::Money, Value::Number(number)) => number
                        .as_i64()
                        .map(|cents| {
                            let sign = if cents < 0 { "-" } else { "" };
                            let cents = cents.unsigned_abs();
                            Value::String(format!("{sign}{}.{:02}", cents / 100, cents % 100))
                        })
                        .unwrap_or(Value::Null),
                    _ => value,
                };
                out.insert(field.key.clone(), value);
            }
            Value::Object(out)
        })
        .collect();
    serde_json::json!({
        "name": collection.name,
        "currency": collection.currency,
        "fields": fields,
        "rows": rows,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    #[test]
    fn values_are_checked_by_kind() {
        assert_eq!(check_value(FieldKind::Money, "12.5"), Ok(Value::from(1250)));
        assert_eq!(
            check_value(FieldKind::Money, "$1,234.56"),
            Ok(Value::from(123_456))
        );
        for bad in ["12.345", "-3", "1e9", "ten", "1.2.3"] {
            assert_eq!(
                check_value(FieldKind::Money, bad),
                Err(ValueRefused::NotMoney),
                "{bad}"
            );
        }
        assert_eq!(
            check_value(FieldKind::Number, "-3.5"),
            Ok(Value::from("-3.5"))
        );
        assert_eq!(
            check_value(FieldKind::Number, "1e9"),
            Err(ValueRefused::NotANumber)
        );
        assert_eq!(
            check_value(FieldKind::Date, "2026-11-17"),
            Ok(Value::from("2026-11-17"))
        );
        assert_eq!(
            check_value(FieldKind::Date, "2026-11-17 18:30"),
            Ok(Value::String("2026-11-17 18:30".to_string()))
        );
        assert_eq!(
            check_value(FieldKind::Date, "2026-11-17 25:00"),
            Err(ValueRefused::NotADate)
        );
        assert_eq!(
            check_value(FieldKind::Date, "2026-11-17 6pm"),
            Err(ValueRefused::NotADate)
        );
        assert_eq!(
            check_value(FieldKind::Date, "2026-02-30"),
            Err(ValueRefused::NotADate)
        );
        assert_eq!(
            check_value(FieldKind::Link, "javascript:alert(1)"),
            Err(ValueRefused::NotALink)
        );
        assert_eq!(
            check_value(FieldKind::Link, "https://example.com/"),
            Ok(Value::from("https://example.com/"))
        );
        assert_eq!(check_value(FieldKind::Text, "  "), Ok(Value::Null));
        assert_eq!(
            check_value(FieldKind::Text, &"x".repeat(501)),
            Err(ValueRefused::TextTooLong)
        );
        assert_eq!(check_value(FieldKind::YesNo, "1"), Ok(Value::Bool(true)));
        // 2026-11-17 review: junk before money, stray commas, hidden marks.
        assert_eq!(
            check_value(FieldKind::Money, "x12"),
            Err(ValueRefused::NotMoney)
        );
        assert_eq!(
            check_value(FieldKind::Money, "US$12"),
            Err(ValueRefused::NotMoney)
        );
        assert_eq!(
            check_value(FieldKind::Money, "€1,200"),
            Ok(Value::from(120_000))
        );
        assert_eq!(
            check_value(FieldKind::Number, "1,2,3"),
            Err(ValueRefused::NotANumber)
        );
        assert_eq!(
            check_value(FieldKind::Number, "1,234.5"),
            Ok(Value::from("1234.5"))
        );
        assert_eq!(
            check_value(FieldKind::Text, "a\u{202E}b\u{200B}c"),
            Ok(Value::from("abc"))
        );
    }

    #[test]
    fn money_and_keys_read_well() {
        assert_eq!(money_words("$", 123_456), "$1,234.56");
        assert_eq!(money_words("€", 5), "€0.05");
        assert_eq!(key_from("Raised so far!"), "raised-so-far");
        assert_eq!(key_from("  Ünïcode  "), "n-code");
        assert_eq!(number_words(1250), "12.5");
        assert_eq!(number_words(1200), "12");
    }

    fn sample() -> (Collection, Vec<Row>) {
        let collection = Collection {
            id: CollectionId(1),
            slug: "donations".into(),
            name: "Donations".into(),
            shape: None,
            currency: "$".into(),
            access: Access::Everyone,
            editors: Access::Admins,
            version: 1,
            made_at: 0,
            fields: vec![
                Field {
                    key: "name".into(),
                    label: "Name".into(),
                    kind: FieldKind::Text,
                    options: Vec::new(),
                    required: false,
                },
                Field {
                    key: "raised".into(),
                    label: "Raised".into(),
                    kind: FieldKind::Money,
                    options: Vec::new(),
                    required: false,
                },
                Field {
                    key: "goal".into(),
                    label: "Goal".into(),
                    kind: FieldKind::Money,
                    options: Vec::new(),
                    required: false,
                },
            ],
        };
        let row = |name: &str, raised: i64| Row {
            id: RowId(1),
            values: serde_json::json!({"name": name, "raised": raised, "goal": 30_000})
                .as_object()
                .cloned()
                .unwrap(),
            changed_at: 0,
            changed_by: None,
        };
        (
            collection,
            vec![row("<b>May</b>", 12_000), row("April", 5_000)],
        )
    }

    #[test]
    fn placeholders_are_filled_escaped_and_empty_when_unknown() {
        let (collection, rows) = sample();
        let block = Block::Progress(shape::Progress {
            value: "raised".into(),
            max: "goal".into(),
            title: Some("name".into()),
            note: None,
            rows: shape::Rows::All,
        });
        let shown = (collection.clone(), rows.clone(), Some(block.clone()));
        let lookup = |slug: &str| (slug == "donations").then_some(&shown);
        let html = "<p>{{bs:donations.raised}} of {{bs:donations.goal}} ({{bs:donations.percent}}%), \
                    total {{bs:donations.raised.total}}. {{bs:donations.name}} \
                    [{{bs:secret.raised}}] [{{bs:donations.nope}}] {{ vue }} {{bs:x}}</p>";
        assert_eq!(
            fill_placeholders(html, &lookup),
            "<p>$120.00 of $300.00 (40%), total $170.00. &lt;b&gt;May&lt;/b&gt; [] [] {{ vue }} </p>"
        );
        // A goal of nothing doesn't divide by zero.
        let mut empty = rows.clone();
        empty[0].values.insert("goal".into(), Value::from(0));
        assert_eq!(
            placeholder_words(&collection, &empty, "percent", Some(&block)),
            ""
        );
        assert_eq!(placeholder_slugs(html), ["donations", "secret"]);
        // A backslash can't end a script's string early; repeats are bounded.
        let mut slashed = rows.clone();
        slashed[0].values.insert("name".into(), Value::from("\\"));
        let shown = (collection.clone(), slashed.clone(), None);
        let lookup = |slug: &str| (slug == "donations").then_some(&shown);
        assert_eq!(fill_placeholders("{{bs:donations.name}}", &lookup), "&#92;");
        let many = "{{bs:donations.raised}}".repeat(MAX_PLACEHOLDERS + 5);
        assert_eq!(
            fill_placeholders(&many, &lookup).matches("$120.00").count(),
            MAX_PLACEHOLDERS
        );
    }

    #[test]
    fn a_view_draws_at_most_its_first_rows() {
        let (_, sample_rows) = sample();
        let rows: Vec<Row> = (0..MOST_ROWS_DRAWN + 50)
            .map(|_| sample_rows[0].clone())
            .collect();
        assert_eq!(most_rows(&rows).len(), MOST_ROWS_DRAWN);
        assert_eq!(most_rows(&rows[..5]).len(), 5);
        assert_eq!(most_rows(&[]).len(), 0);
    }

    #[test]
    fn json_gives_money_as_decimal_text() {
        let (collection, rows) = sample();
        let value = json(&collection, &rows);
        assert_eq!(value["rows"][0]["raised"], "120.00");
        assert_eq!(value["rows"][1]["name"], "April");
        assert_eq!(value["fields"][1]["kind"], "money");
    }

    fn field(kind: FieldKind, options: &[&str], required: bool) -> Field {
        Field {
            key: "k".into(),
            label: "K".into(),
            kind,
            options: options.iter().map(|o| (*o).to_string()).collect(),
            required,
        }
    }

    #[test]
    fn choices_are_two_to_thirty_short_plain_and_different() {
        assert_eq!(
            parse_options(" Morning \n\nEvening\r\n"),
            Some(vec!["Morning".to_string(), "Evening".to_string()])
        );
        assert_eq!(parse_options("only one"), None);
        assert_eq!(parse_options("a\nA"), None, "the same ignoring case");
        assert_eq!(parse_options(&format!("a\n{}", "x".repeat(61))), None);
        assert_eq!(parse_options("a\nb\u{202E}"), None);
        let many: Vec<String> = (0..=MAX_OPTIONS).map(|n| format!("c{n}")).collect();
        assert_eq!(parse_options(&many.join("\n")), None);
        assert_eq!(
            parse_options(&many[..MAX_OPTIONS].join("\n")).map(|o| o.len()),
            Some(MAX_OPTIONS)
        );
    }

    #[test]
    fn a_choice_must_be_one_of_the_choices_unless_the_row_already_had_it() {
        let shift = field(FieldKind::Choice, &["Morning", "Evening"], false);
        assert_eq!(
            check_field(&shift, "Morning", None),
            Ok(Value::String("Morning".into()))
        );
        assert_eq!(
            check_field(&shift, "Night", None),
            Err(ValueRefused::NotAChoice)
        );
        assert_eq!(
            check_field(&shift, "morning", None),
            Err(ValueRefused::NotAChoice)
        );
        // Taken off the list since: the row that has it keeps it.
        assert_eq!(
            check_field(&shift, "Night", Some("Night")),
            Ok(Value::String("Night".into()))
        );
        assert_eq!(
            check_field(&shift, "Other", Some("Night")),
            Err(ValueRefused::NotAChoice)
        );
        assert_eq!(check_field(&shift, "  ", None), Ok(Value::Null));
    }

    #[test]
    fn a_required_field_refuses_nothing_but_yes_no_may_stay_off() {
        for kind in [
            FieldKind::Text,
            FieldKind::Number,
            FieldKind::Date,
            FieldKind::LongText,
        ] {
            assert_eq!(
                check_field(&field(kind, &[], true), " ", None),
                Err(ValueRefused::Required),
                "{kind:?}"
            );
            assert_eq!(
                check_field(&field(kind, &[], false), " ", None),
                Ok(Value::Null)
            );
        }
        assert_eq!(
            check_field(&field(FieldKind::YesNo, &[], true), "", None),
            Ok(Value::Null)
        );
    }

    #[test]
    fn long_text_keeps_its_line_breaks_and_has_a_bigger_limit() {
        let long = field(FieldKind::LongText, &[], false);
        assert_eq!(
            check_field(&long, "a\r\nb", None),
            Ok(Value::String("a\nb".into()))
        );
        assert!(check_field(&long, &"x".repeat(MAX_LONG_TEXT_CHARS), None).is_ok());
        assert_eq!(
            check_field(&long, &"x".repeat(MAX_LONG_TEXT_CHARS + 1), None),
            Err(ValueRefused::TextTooLong)
        );
        // The short kind still stops at 500.
        assert_eq!(
            check_value(FieldKind::Text, &"x".repeat(501)),
            Err(ValueRefused::TextTooLong)
        );
    }
}
