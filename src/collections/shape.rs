//! A collection **shape**, as a plugin brings it in `collections/<key>.json`:
//! the fields a new collection starts with, and the **block** that shows it
//! on a page. Blocks are Bottleship's own building blocks with the plugin's
//! settings, never the plugin's HTML (plan decision 2):
//!
//! - `progress`: a bar per row (or the first row only), value over maximum;
//! - `list`: chosen fields as a list or a table;
//! - `value`: one field of the first row;
//! - `cards`: a title, a text and a link per row.
//!
//! ```json
//! {
//!   "name": "Goal",
//!   "description": "A progress bar for donations or any other goal.",
//!   "fields": [
//!     {"key": "name", "label": "Name", "kind": "text"},
//!     {"key": "goal", "label": "Goal", "kind": "money"},
//!     {"key": "raised", "label": "Raised", "kind": "money"}
//!   ],
//!   "block": {"progress": {"value": "raised", "max": "goal", "title": "name"}}
//! }
//! ```

use serde::Deserialize;

use super::{
    Collection, Field, FieldKind, MAX_FIELDS, MAX_KEY_CHARS, MAX_LABEL_CHARS, Row, hundredths,
};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldFile {
    key: String,
    label: String,
    kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShapeFile {
    name: String,
    #[serde(default)]
    description: String,
    fields: Vec<FieldFile>,
    block: Block,
}

/// Which rows a progress block draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rows {
    #[default]
    All,
    /// The first row only (put the newest first).
    First,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    /// An amount field: how far.
    pub value: String,
    /// An amount field: the goal.
    pub max: String,
    /// A field shown above each bar.
    #[serde(default)]
    pub title: Option<String>,
    /// A field shown under each bar.
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub rows: Rows,
}

impl Progress {
    /// The row's value over its maximum, as a whole percent from 0 to 100.
    /// `None` when either is missing or the maximum isn't above zero.
    pub fn percent(&self, collection: &Collection, row: &Row) -> Option<i64> {
        let (value, max) = self.amounts(collection, row)?;
        if max <= 0 {
            return None;
        }
        let percent = (i128::from(value.max(0)) * 100 / i128::from(max)).min(100);
        i64::try_from(percent).ok()
    }

    /// The row's value and maximum, in hundredths.
    pub fn amounts(&self, collection: &Collection, row: &Row) -> Option<(i64, i64)> {
        let amount = |key: &str| {
            let field = collection.field(key)?;
            hundredths(field.kind, row.values.get(key)?)
        };
        Some((amount(&self.value).unwrap_or(0), amount(&self.max)?))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListStyle {
    #[default]
    List,
    Table,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListBlock {
    /// The fields to show, in this order (empty: all of them).
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub style: ListStyle,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueBlock {
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cards {
    pub title: String,
    #[serde(default)]
    pub text: Option<String>,
    /// A link field: the card's title becomes a link.
    #[serde(default)]
    pub link: Option<String>,
}

/// How a collection is drawn on a page.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Block {
    Progress(Progress),
    List(ListBlock),
    Value(ValueBlock),
    Cards(Cards),
}

impl Block {
    /// The fields this block draws, which a collection made from it may not
    /// lose.
    pub fn needed_fields(&self) -> Vec<String> {
        let mut needed = Vec::new();
        match self {
            Self::Progress(progress) => {
                needed.push(progress.value.clone());
                needed.push(progress.max.clone());
                needed.extend(progress.title.clone());
                needed.extend(progress.note.clone());
            }
            Self::List(list) => needed.extend(list.fields.iter().cloned()),
            Self::Value(value) => needed.push(value.field.clone()),
            Self::Cards(cards) => {
                needed.push(cards.title.clone());
                needed.extend(cards.text.clone());
                needed.extend(cards.link.clone());
            }
        }
        needed
    }

    /// The block for a plain collection (no plugin): a list of every field.
    pub fn plain() -> Self {
        Self::List(ListBlock {
            fields: Vec::new(),
            style: ListStyle::List,
        })
    }
}

/// A checked shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub name: String,
    pub description: String,
    pub fields: Vec<Field>,
    pub block: Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeRefused {
    NotUnderstood,
    BadName,
    BadField,
    TooManyFields,
    SameFieldTwice,
    /// The block names a field the shape doesn't have, or one of the wrong
    /// kind (a bar needs amounts, a card's link a link).
    BlockFieldWrong,
}

fn plain_text(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

impl Shape {
    pub fn parse(json: &[u8]) -> Result<Self, ShapeRefused> {
        let file: ShapeFile =
            serde_json::from_slice(json).map_err(|_| ShapeRefused::NotUnderstood)?;
        if !plain_text(&file.name, MAX_LABEL_CHARS)
            || (!file.description.is_empty() && !plain_text(&file.description, 200))
        {
            return Err(ShapeRefused::BadName);
        }
        if file.fields.len() > MAX_FIELDS {
            return Err(ShapeRefused::TooManyFields);
        }
        let mut fields: Vec<Field> = Vec::with_capacity(file.fields.len());
        for field in file.fields {
            let key_ok = crate::theme::manifest::is_key(&field.key)
                && field.key.len() <= MAX_KEY_CHARS
                && field.key != "percent";
            let kind = FieldKind::from_key(&field.kind);
            // A program's table can't carry the choices of a choice field yet.
            let (Some(kind), true, true) = (
                kind.filter(|kind| *kind != FieldKind::Choice),
                key_ok,
                plain_text(&field.label, MAX_LABEL_CHARS),
            ) else {
                return Err(ShapeRefused::BadField);
            };
            if fields.iter().any(|known| known.key == field.key) {
                return Err(ShapeRefused::SameFieldTwice);
            }
            fields.push(Field {
                key: field.key,
                label: field.label,
                kind,
                options: Vec::new(),
                required: false,
            });
        }
        let kind_of = |key: &str| fields.iter().find(|field| field.key == key).map(|f| f.kind);
        let ok = match &file.block {
            Block::Progress(progress) => {
                kind_of(&progress.value).is_some_and(FieldKind::is_amount)
                    && kind_of(&progress.max).is_some_and(FieldKind::is_amount)
                    && progress
                        .title
                        .as_deref()
                        .is_none_or(|key| kind_of(key).is_some())
                    && progress
                        .note
                        .as_deref()
                        .is_none_or(|key| kind_of(key).is_some())
            }
            Block::List(list) => list.fields.iter().all(|key| kind_of(key).is_some()),
            Block::Value(value) => kind_of(&value.field).is_some(),
            Block::Cards(cards) => {
                kind_of(&cards.title).is_some()
                    && cards
                        .text
                        .as_deref()
                        .is_none_or(|key| kind_of(key).is_some())
                    && cards
                        .link
                        .as_deref()
                        .is_none_or(|key| kind_of(key) == Some(FieldKind::Link))
            }
        };
        if !ok {
            return Err(ShapeRefused::BlockFieldWrong);
        }
        Ok(Self {
            name: file.name,
            description: file.description,
            fields,
            block: file.block,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const GOAL: &str = r#"{
        "name": "Goal", "description": "A bar.",
        "fields": [
            {"key": "name", "label": "Name", "kind": "text"},
            {"key": "goal", "label": "Goal", "kind": "money"},
            {"key": "raised", "label": "Raised", "kind": "money"}
        ],
        "block": {"progress": {"value": "raised", "max": "goal", "title": "name"}}
    }"#;

    #[test]
    fn a_shape_is_read_and_its_block_checked() {
        let shape = Shape::parse(GOAL.as_bytes()).unwrap();
        assert_eq!(shape.fields.len(), 3);
        assert_eq!(shape.block.needed_fields(), ["raised", "goal", "name"]);
        for (change, refused) in [
            (
                GOAL.replace("\"raised\", \"max\"", "\"name\", \"max\""),
                ShapeRefused::BlockFieldWrong,
            ),
            (
                GOAL.replace("\"kind\": \"text\"", "\"kind\": \"html\""),
                ShapeRefused::BadField,
            ),
            (
                GOAL.replace("\"progress\"", "\"script\""),
                ShapeRefused::NotUnderstood,
            ),
            (
                GOAL.replace(
                    "\"title\": \"name\"",
                    "\"title\": \"name\", \"html\": \"<b>\"",
                ),
                ShapeRefused::NotUnderstood,
            ),
            (
                GOAL.replace("\"key\": \"goal\"", "\"key\": \"name\""),
                ShapeRefused::SameFieldTwice,
            ),
        ] {
            assert_eq!(Shape::parse(change.as_bytes()), Err(refused), "{change}");
        }
    }
}
