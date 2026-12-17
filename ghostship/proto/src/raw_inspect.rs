//! The engine's own inspect answer for a container (C5 Task 5), as a tree
//! of JSON with the same idea of a secret as the details (C1) applied to
//! every string at every depth, not only the environment. Ghostship hides
//! before sending; Bottleship hides again on arrival.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::inspect::{HIDDEN, hide_log_line, secret_name, without_url_password};

pub const FEATURE_RAW_INSPECT: &str = "raw_inspect";
/// The most bytes of JSON sent, well inside one message once escaped.
pub const RAW_BUDGET: usize = 40 * 1024;
/// A string longer than this is cut when the whole is over budget.
pub const RAW_STRING: usize = 200;
/// An array longer than this is cut when the whole is still over budget.
pub const RAW_ITEMS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawInspectRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
}

/// Hides secrets in `value`, found under `key` (the nearest object key,
/// "" at the top). `hide_more`: names (upper case) a container's
/// `ghostship.hide-env` label hides too. Returns how many were hidden.
pub fn hide_tree(value: &mut Value, key: &str, hide_more: &[String]) -> u32 {
    match value {
        Value::Object(map) => map
            .iter_mut()
            .map(|(name, inner)| hide_tree(inner, name, hide_more))
            .sum(),
        Value::Array(items) => items
            .iter_mut()
            .map(|inner| hide_tree(inner, key, hide_more))
            .sum(),
        Value::String(text) => {
            let shown = hide_string(key, text, hide_more);
            let hidden = u32::from(shown != *text);
            *text = shown;
            hidden
        }
        Value::Number(_) | Value::Bool(_)
            if secret_name(key) || hide_more.contains(&key.to_ascii_uppercase()) =>
        {
            *value = Value::String(HIDDEN.to_owned());
            1
        }
        _ => 0,
    }
}

fn hide_string(key: &str, text: &str, hide_more: &[String]) -> String {
    let named_file = key.to_ascii_uppercase().ends_with("_FILE") && text.starts_with('/');
    if hide_more.contains(&key.to_ascii_uppercase()) || (secret_name(key) && !named_file) {
        return HIDDEN.to_owned();
    }
    // `NAME=value` (an environment line) under a name the label hides.
    if let Some((name, _)) = text.split_once('=')
        && hide_more.contains(&name.to_ascii_uppercase())
    {
        return format!("{name}={HIDDEN}");
    }
    let shown = hide_log_line(text);
    without_url_password(&shown).unwrap_or(shown)
}

/// The tree as JSON text of at most [`RAW_BUDGET`] bytes, and whether
/// anything was cut to get there: long strings first, then long arrays.
/// `None` when even that is too big.
pub fn fit(mut value: Value) -> Option<(String, bool)> {
    let text = serde_json::to_string(&value).ok()?;
    if text.len() <= RAW_BUDGET {
        return Some((text, false));
    }
    shorten_strings(&mut value);
    let text = serde_json::to_string(&value).ok()?;
    if text.len() <= RAW_BUDGET {
        return Some((text, true));
    }
    shorten_arrays(&mut value);
    let text = serde_json::to_string(&value).ok()?;
    (text.len() <= RAW_BUDGET).then_some((text, true))
}

fn shorten_strings(value: &mut Value) {
    match value {
        Value::Object(map) => map.values_mut().for_each(shorten_strings),
        Value::Array(items) => items.iter_mut().for_each(shorten_strings),
        Value::String(text) if text.chars().count() > RAW_STRING => {
            *text = text.chars().take(RAW_STRING).chain(['…']).collect();
        }
        _ => {}
    }
}

fn shorten_arrays(value: &mut Value) {
    match value {
        Value::Object(map) => map.values_mut().for_each(shorten_arrays),
        Value::Array(items) => {
            items.truncate(RAW_ITEMS);
            items.iter_mut().for_each(shorten_arrays);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "raw_inspect_tests.rs"]
mod tests;
