//! Search, sort and filter for a table's rows (#523 task 2). Pure: it
//! orders and narrows what is shown and never changes a row. A table keeps
//! its own order (and its Move buttons) until one of these is used.

use std::cmp::Ordering;

use serde_json::Value;

use super::{Collection, Field, FieldKind, Row, hundredths, value_words};

/// What the address asked for. Anything unknown means "everything".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowQuery {
    pub search: String,
    /// A field's key and whether it runs low to high.
    pub sort: Option<(String, bool)>,
    /// A choice or yes/no field's key and the value wanted (`yes` or `no`
    /// for a yes/no field).
    pub filter: Option<(String, String)>,
}

const SEARCH_LETTERS: usize = 60;

impl RowQuery {
    /// Reads the address; a key that isn't a field of this table, or a
    /// filter on a kind that can't be filtered, is dropped.
    pub fn parse(
        collection: &Collection,
        search: Option<&str>,
        sort: Option<&str>,
        dir: Option<&str>,
        only: Option<&str>,
    ) -> Self {
        // `only` is `field=value`, from one list on the page.
        let (filter, wanted) = only
            .and_then(|only| only.split_once('='))
            .map_or((None, None), |(key, wanted)| (Some(key), Some(wanted)));
        let search = search
            .unwrap_or_default()
            .trim()
            .chars()
            .filter(|letter| !letter.is_control())
            .take(SEARCH_LETTERS)
            .collect();
        let sort = sort
            .filter(|key| collection.field(key).is_some())
            .map(|key| (key.to_string(), dir != Some("down")));
        let filter = filter
            .and_then(|key| collection.field(key))
            .filter(|field| can_filter(field.kind))
            .zip(wanted.filter(|wanted| !wanted.is_empty()))
            .map(|(field, wanted)| (field.key.clone(), wanted.to_string()));
        Self {
            search,
            sort,
            filter,
        }
    }

    /// True when anything narrows or reorders the rows.
    pub fn is_active(&self) -> bool {
        !self.search.is_empty() || self.sort.is_some() || self.filter.is_some()
    }

    /// Where a click on a heading goes: up, then down, then back.
    pub fn next_sort(&self, key: &str) -> Option<(String, bool)> {
        match &self.sort {
            Some((now, true)) if now == key => Some((key.to_string(), false)),
            Some((now, false)) if now == key => None,
            _ => Some((key.to_string(), true)),
        }
    }

    /// The address of a view with these parts (the rest is kept).
    pub fn link(&self, base: &str, slug: &str, sort: Option<&(String, bool)>) -> String {
        let mut parts = vec![["c=", &encode(slug)].concat()];
        if !self.search.is_empty() {
            parts.push(["q=", &encode(&self.search)].concat());
        }
        if let Some((key, up)) = sort {
            parts.push(["sort=", &encode(key)].concat());
            parts.push(["dir=", if *up { "up" } else { "down" }].concat());
        }
        if let Some((key, wanted)) = &self.filter {
            parts.push(
                [
                    "only=",
                    &encode(&[key.as_str(), "=", wanted.as_str()].concat()),
                ]
                .concat(),
            );
        }
        [base, "?", &parts.join("&")].concat()
    }
}

/// Which kinds a filter box is offered for.
pub fn can_filter(kind: FieldKind) -> bool {
    matches!(kind, FieldKind::Choice | FieldKind::YesNo)
}

pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn words(collection: &Collection, field: &Field, row: &Row) -> String {
    row.values
        .get(&field.key)
        .map(|value| value_words(field.kind, value, &collection.currency))
        .unwrap_or_default()
}

fn wanted_by(field: &Field, row: &Row, wanted: &str) -> bool {
    match (field.kind, row.values.get(&field.key)) {
        (FieldKind::YesNo, value) => {
            let yes = matches!(value, Some(Value::Bool(true)));
            (wanted == "yes") == yes
        }
        (_, Some(Value::String(text))) => text == wanted,
        _ => false,
    }
}

/// Empty values come last, whichever way it runs.
fn order(field: &Field, a: &Row, b: &Row) -> Ordering {
    let (x, y) = (a.values.get(&field.key), b.values.get(&field.key));
    match (x, y) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => match field.kind {
            FieldKind::Number | FieldKind::Money => {
                hundredths(field.kind, x).cmp(&hundredths(field.kind, y))
            }
            FieldKind::YesNo => x.as_bool().cmp(&y.as_bool()),
            _ => x
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .cmp(&y.as_str().unwrap_or_default().to_lowercase()),
        },
    }
}

/// The rows to show: filtered, searched (every field, ignoring case) and
/// sorted. Rows with no value in the sorted field stay last both ways.
pub fn apply<'a>(collection: &Collection, rows: &'a [Row], query: &RowQuery) -> Vec<&'a Row> {
    let search = query.search.to_lowercase();
    let mut shown: Vec<&Row> = rows
        .iter()
        .filter(|row| {
            query.filter.as_ref().is_none_or(|(key, wanted)| {
                collection
                    .field(key)
                    .is_some_and(|field| wanted_by(field, row, wanted))
            })
        })
        .filter(|row| {
            search.is_empty()
                || collection.fields.iter().any(|field| {
                    words(collection, field, row)
                        .to_lowercase()
                        .contains(&search)
                })
        })
        .collect();
    if let Some((key, up)) = &query.sort
        && let Some(field) = collection.field(key)
    {
        shown.sort_by(|a, b| {
            let empty = |row: &Row| row.values.get(&field.key).is_none();
            match (empty(a), empty(b)) {
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                _ => {
                    let found = order(field, a, b);
                    if *up { found } else { found.reverse() }
                }
            }
        });
    }
    shown
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
