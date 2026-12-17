//! An admin's own app templates (C5 Task 14), kept as files on a machine
//! (`<data>/templates/<key>.json`): Bottleship lists, reads, writes and
//! removes them there and never keeps their text. Using one goes through
//! the same fill-in form and stack review as a built-in template. Needs
//! `stack_write` (a template is only ever used to write a stack).

use serde::{Deserialize, Serialize};

pub const FEATURE_CUSTOM_TEMPLATES: &str = "custom_templates";
pub const WORD: &str = "stack_write";
/// The folder inside the data folder.
pub const FOLDER: &str = "templates";
pub const MAX_TEMPLATES: usize = 64;
/// One template's file (it travels in one message).
pub const MAX_TEMPLATE_BYTES: usize = 48 * 1024;
const MAX_KEY: usize = 40;
const MAX_NAME: usize = 100;
const MAX_TEXT: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateAct {
    List,
    Read { key: String },
    Write { key: String, text: String },
    Remove { key: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplatesRequest {
    pub id: u64,
    pub at: i64,
    pub act: TemplateAct,
}

/// What the list shows of one template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateSummary {
    pub key: String,
    pub name: String,
    pub description: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplatesDone {
    Listed(Vec<TemplateSummary>),
    Text(String),
}

/// A template's key, which is also its file's name: `my-app`.
pub fn key_ok(key: &str) -> bool {
    (1..=MAX_KEY).contains(&key.len())
        && key.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// What's wrong with the request, if anything (checked at both ends).
pub fn problem(act: &TemplateAct) -> Option<&'static str> {
    match act {
        TemplateAct::List => None,
        TemplateAct::Read { key } | TemplateAct::Remove { key } => {
            (!key_ok(key)).then_some("that isn't a template's name")
        }
        TemplateAct::Write { key, text } => {
            if !key_ok(key) {
                Some("that isn't a template's name")
            } else if text.len() > MAX_TEMPLATE_BYTES {
                Some("that template is too big (48 KiB at most)")
            } else if summary_from(key, text).is_none() {
                Some(
                    "that isn't a template (format 1, with its key, name, description and category)",
                )
            } else {
                None
            }
        }
    }
}

fn short(text: &str, most: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

/// The list's line for a template file, when it is one: format 1, the
/// same key as its file, a name.
pub fn summary_from(key: &str, text: &str) -> Option<TemplateSummary> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let word = |name: &str| value.get(name).and_then(serde_json::Value::as_str);
    if value.get("format").and_then(serde_json::Value::as_u64) != Some(1)
        || word("key") != Some(key)
    {
        return None;
    }
    let name = word("name").filter(|name| !name.trim().is_empty())?;
    Some(TemplateSummary {
        key: key.to_string(),
        name: short(name, MAX_NAME),
        description: short(word("description").unwrap_or(""), MAX_TEXT),
        category: short(word("category").unwrap_or(""), MAX_NAME),
    })
}

/// A list cut to size and cleaned, at both ends.
pub fn clean(listed: &[TemplateSummary]) -> Vec<TemplateSummary> {
    listed
        .iter()
        .filter(|summary| key_ok(&summary.key))
        .take(MAX_TEMPLATES)
        .map(|summary| TemplateSummary {
            key: summary.key.clone(),
            name: short(&summary.name, MAX_NAME),
            description: short(&summary.description, MAX_TEXT),
            category: short(&summary.category, MAX_NAME),
        })
        .collect()
}

#[cfg(test)]
#[path = "custom_templates_tests.rs"]
mod tests;
