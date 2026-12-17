//! The engine's own inspect answer for one container (C5 Task 5): the
//! same rules as the details (C1), at every depth. A protected container's
//! environment and labels are withheld unless it has
//! `ghostship.allow=inspect`, as in the details.

use bollard::Docker;
use ghostship_proto::inspect::HIDDEN;
use ghostship_proto::raw_inspect::{fit, hide_tree};
use serde_json::Value;

use crate::containers::{Target, is_protected};
use crate::inspect::{WORD, label_lists};

/// The names a container's `ghostship.hide-env` label hides, upper case.
fn hide_more(target: &Target) -> Vec<String> {
    target
        .labels
        .get("ghostship.hide-env")
        .map(|names| {
            names
                .split(',')
                .map(|name| name.trim().to_ascii_uppercase())
                .filter(|name| !name.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// `found` (the engine's answer as JSON) hidden by rule and fitted to one
/// message: the JSON text and whether it was cut.
pub fn raw_from(mut found: Value, target: &Target, own_id: &str) -> Result<(String, bool), String> {
    let withheld = is_protected(target, own_id) && !label_lists(target, "ghostship.allow", WORD);
    if withheld && let Some(config) = found.get_mut("Config").and_then(Value::as_object_mut) {
        for part in ["Env", "Labels"] {
            if config.contains_key(part) {
                config.insert(part.to_owned(), Value::String(HIDDEN.to_owned()));
            }
        }
    }
    hide_tree(&mut found, "", &hide_more(target));
    fit(found).ok_or_else(|| format!("{}'s details are too big to send", target.name))
}

/// Reads the engine's inspect answer for `target` and hides it.
pub async fn raw(docker: &Docker, target: &Target, own_id: &str) -> Result<(String, bool), String> {
    let found = docker
        .inspect_container(
            &target.id,
            None::<bollard::query_parameters::InspectContainerOptions>,
        )
        .await
        .map_err(|error| format!("can't read {}'s details: {error}", target.name))?;
    let tree = serde_json::to_value(&found)
        .map_err(|error| format!("can't read {}'s details: {error}", target.name))?;
    raw_from(tree, target, own_id)
}

#[cfg(test)]
#[path = "raw_inspect_tests.rs"]
mod tests;
