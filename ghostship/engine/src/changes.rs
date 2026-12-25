//! Renaming and removing one container (C5 Task 2). Checked here on the
//! machine, whatever Bottleship asked: the allow word, the protected set,
//! the `ghostship.deny` label, and quadlets (systemd runs them from a file:
//! change the file in Stacks instead).

use bollard::Docker;
use bollard::models::{
    ContainerUpdateBody, NetworkConnectRequest, NetworkDisconnectRequest, RestartPolicy,
    RestartPolicyNameEnum,
};
use bollard::query_parameters::{RemoveContainerOptionsBuilder, RenameContainerOptionsBuilder};
use ghostship_proto::{ContainerChange, RESTART_POLICIES, network_name_ok};

use crate::containers::{Target, is_protected, is_quadlet, name_ok};
use crate::update::OLD_SUFFIX;

/// Why `change` may not be made to `target`, or `None` if it may.
pub fn refusal(
    target: &Target,
    change: &ContainerChange,
    allowed: &[String],
    own_id: &str,
) -> Option<String> {
    let word = change.word();
    if !allowed.iter().any(|allowed| allowed == word) {
        return Some(format!("this machine doesn't allow \"{word}\""));
    }
    if is_protected(target, own_id) {
        return Some(format!(
            "{} is protected: Bottleship can't {word} it",
            target.name
        ));
    }
    let denied = target.labels.get("ghostship.deny").is_some_and(|words| {
        words
            .split(',')
            .any(|denied| denied.trim().eq_ignore_ascii_case(word))
    });
    if denied {
        return Some(format!(
            "{}'s label ghostship.deny refuses \"{word}\"",
            target.name
        ));
    }
    if is_quadlet(target) {
        return Some(format!(
            "{} is run by systemd from a quadlet file: change its file in Stacks",
            target.name
        ));
    }
    if let ContainerChange::Rename { to } = change {
        // An update's own names are left alone.
        if !name_ok(to) || to.ends_with(OLD_SUFFIX) {
            return Some("that isn't a name a container can have".to_string());
        }
        if *to == target.name {
            return Some(format!("{} has that name already", target.name));
        }
    }
    match change {
        ContainerChange::RestartPolicy { policy }
            if !RESTART_POLICIES.contains(&policy.as_str()) =>
        {
            return Some("that isn't a restart policy".to_string());
        }
        ContainerChange::JoinNetwork { network } | ContainerChange::LeaveNetwork { network }
            if !network_name_ok(network) =>
        {
            return Some("that isn't a network name".to_string());
        }
        // The engine's own modes, not networks one joins or leaves.
        ContainerChange::JoinNetwork { network } | ContainerChange::LeaveNetwork { network }
            if matches!(network.as_str(), "host" | "none") =>
        {
            return Some(format!("{network} can't be joined or left while it runs"));
        }
        _ => {}
    }
    None
}

/// The engine's name for a restart policy (checked by [`refusal`]).
fn policy_name(policy: &str) -> RestartPolicyNameEnum {
    match policy {
        "always" => RestartPolicyNameEnum::ALWAYS,
        "unless-stopped" => RestartPolicyNameEnum::UNLESS_STOPPED,
        "on-failure" => RestartPolicyNameEnum::ON_FAILURE,
        _ => RestartPolicyNameEnum::NO,
    }
}

/// Makes the change, by the container's id; what was done, in words.
/// Removing needs a stopped container (never forced).
pub async fn make(
    docker: &Docker,
    target: &Target,
    change: &ContainerChange,
) -> Result<String, String> {
    match change {
        ContainerChange::Rename { to } => {
            docker
                .rename_container(
                    &target.id,
                    RenameContainerOptionsBuilder::new().name(to).build(),
                )
                .await
                .map_err(said)?;
            Ok(format!("renamed {} to {to}", target.name))
        }
        ContainerChange::Remove { unnamed_volumes } => {
            let state = docker
                .inspect_container(&target.id, None)
                .await
                .map_err(said)?
                .state
                .unwrap_or_default();
            if state.running == Some(true) || state.paused == Some(true) {
                return Err(format!("{} is running: stop it first", target.name));
            }
            // `v` takes only the volumes with no name: the engine never
            // removes a named volume this way.
            let options = RemoveContainerOptionsBuilder::new()
                .v(*unnamed_volumes)
                .force(false)
                .build();
            docker
                .remove_container(&target.id, Some(options))
                .await
                .map_err(said)?;
            Ok(if *unnamed_volumes {
                format!("removed {} and its unnamed volumes", target.name)
            } else {
                format!("removed {}", target.name)
            })
        }
        ContainerChange::RestartPolicy { policy } => {
            let body = ContainerUpdateBody {
                restart_policy: Some(RestartPolicy {
                    name: Some(policy_name(policy)),
                    maximum_retry_count: None,
                }),
                ..Default::default()
            };
            docker
                .update_container(&target.id, body)
                .await
                .map_err(said)?;
            Ok(format!("{} now restarts: {policy}", target.name))
        }
        ContainerChange::JoinNetwork { network } => {
            let request = NetworkConnectRequest {
                container: target.id.clone(),
                endpoint_config: None,
            };
            docker
                .connect_network(network, request)
                .await
                .map_err(said)?;
            Ok(format!("{} joined {network}", target.name))
        }
        ContainerChange::LeaveNetwork { network } => {
            let request = NetworkDisconnectRequest {
                container: target.id.clone(),
                force: Some(false),
            };
            docker
                .disconnect_network(network, request)
                .await
                .map_err(said)?;
            Ok(format!("{} left {network}", target.name))
        }
    }
}

fn said(error: bollard::errors::Error) -> String {
    match error {
        bollard::errors::Error::RequestTimeoutError => {
            "the engine didn't finish in time: it may still be doing it".to_string()
        }
        other => format!(
            "the engine said: {}",
            other.to_string().chars().take(200).collect::<String>()
        ),
    }
}

#[cfg(test)]
#[path = "changes_tests.rs"]
mod tests;
