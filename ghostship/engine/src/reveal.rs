//! Showing one hidden value (C5 Task 7). Checked again here: `inspect` and
//! the machine-only `console`, `ghostship.deny`, and a protected
//! container's values stay withheld unless its `ghostship.allow` lists
//! `console`, as for its console (whoever may open one can read them
//! anyway). The value is never logged.

use bollard::Docker;
use ghostship_proto::reveal::{MAX_REVEALED, RevealKind, WORD, env_value, name_ok};

use crate::containers::{Target, is_protected};
use crate::inspect::label_lists;

pub fn refusal(target: &Target, allowed: &[String], own_id: &str, name: &str) -> Option<String> {
    for word in [crate::inspect::WORD, WORD] {
        if !allowed.iter().any(|given| given == word) {
            return Some(format!("this machine doesn't allow \"{word}\""));
        }
        if label_lists(target, "ghostship.deny", word) {
            return Some(format!(
                "{}'s label ghostship.deny refuses \"{word}\"",
                target.name
            ));
        }
    }
    if is_protected(target, own_id) && !label_lists(target, "ghostship.allow", WORD) {
        return Some(format!("{} is protected", target.name));
    }
    if !name_ok(name) {
        return Some("that isn't a name".to_string());
    }
    None
}

/// How the failure of reading a container starts. What follows holds the
/// engine's own words, which can quote its answer, so no log prints it.
pub const UNREADABLE: &str = "can't read ";

/// The value, read now from the engine.
pub async fn reveal(
    docker: &Docker,
    target: &Target,
    kind: RevealKind,
    name: &str,
) -> Result<String, String> {
    let found = docker
        .inspect_container(
            &target.id,
            None::<bollard::query_parameters::InspectContainerOptions>,
        )
        .await
        .map_err(|error| format!("{UNREADABLE}{}'s details: {error}", target.name))?;
    let config = found.config.unwrap_or_default();
    let value = match kind {
        RevealKind::Env => env_value(&config.env.unwrap_or_default(), name).map(str::to_owned),
        RevealKind::Label => config.labels.unwrap_or_default().remove(name),
    };
    let value = value.ok_or_else(|| format!("{} has no {name}", target.name))?;
    Ok(value.chars().take(MAX_REVEALED).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(labels: &[(&str, &str)]) -> Target {
        Target {
            id: "0123456789abcdef".into(),
            name: "web".into(),
            images: vec!["example.com/web:1".into()],
            labels: labels
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| (*w).to_string()).collect()
    }

    #[test]
    fn show_value_needs_console_word() {
        let plain = target(&[]);
        assert!(refusal(&plain, &words(&["inspect"]), "", "API_TOKEN").is_some());
        assert!(refusal(&plain, &words(&["console"]), "", "API_TOKEN").is_some());
        assert!(refusal(&plain, &words(&["inspect", "console"]), "", "API_TOKEN").is_none());
        let denied = target(&[("ghostship.deny", "console")]);
        assert!(refusal(&denied, &words(&["inspect", "console"]), "", "API_TOKEN").is_some());
        let protected = target(&[("ghostship.protected", "true")]);
        assert!(refusal(&protected, &words(&["inspect", "console"]), "", "API_TOKEN").is_some());
        // A protected container opens for showing values as for its
        // console: `ghostship.allow=console`, not `inspect`.
        let inspect_only = target(&[
            ("ghostship.protected", "true"),
            ("ghostship.allow", "inspect"),
        ]);
        assert!(
            refusal(
                &inspect_only,
                &words(&["inspect", "console"]),
                "",
                "API_TOKEN"
            )
            .is_some()
        );
        let console_too = target(&[
            ("ghostship.protected", "true"),
            ("ghostship.allow", "inspect,console"),
        ]);
        assert!(
            refusal(
                &console_too,
                &words(&["inspect", "console"]),
                "",
                "API_TOKEN"
            )
            .is_none()
        );
        assert!(refusal(&plain, &words(&["inspect", "console"]), "", "A=B").is_some());
    }
}
