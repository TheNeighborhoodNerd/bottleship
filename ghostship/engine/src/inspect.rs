//! A container's details for its own page (C1 task 2, spec 3.2), with
//! secrets hidden before anything leaves the machine. Portainer shows every
//! value in plain text; ours sends names, and values only when the rules in
//! `ghostship_proto::inspect` say they are safe.
use bollard::Docker;
use bollard::models::{ContainerInspectResponse, HostConfig};
use ghostship_proto::inspect::{
    ContainerDetails, DetailMount, DetailNetwork, EnvVar, HIDDEN, Health, MAX_ENV, MAX_VALUE,
    PortLine, fit, hide_args, hide_value, shown_in_full, words_shown_whole,
};
use ghostship_proto::inventory::{ContainerNetwork, Mount};

use crate::containers::{Target, is_protected};
use crate::edit_rules::{ImageSets, unseen};

/// The allow word for this page.
pub const WORD: &str = "inspect";

pub(crate) fn label_lists(target: &Target, label: &str, word: &str) -> bool {
    target.labels.get(label).is_some_and(|words| {
        words
            .split(',')
            .any(|listed| listed.trim().eq_ignore_ascii_case(word))
    })
}

/// Why `target`'s details can't be read, or `None` when they can. A
/// protected container's details are read, but its environment and labels
/// are withheld (see [`details_from`]).
pub fn inspect_refusal(target: &Target, allowed: &[String]) -> Option<String> {
    if !allowed.iter().any(|word| word == WORD) {
        return Some(format!("this machine doesn't allow \"{WORD}\""));
    }
    if label_lists(target, "ghostship.deny", WORD) {
        return Some(format!(
            "{}'s label ghostship.deny refuses \"{WORD}\"",
            target.name
        ));
    }
    None
}

fn short(id: &str) -> String {
    id.trim_start_matches("sha256:").chars().take(12).collect()
}

fn text(value: Option<&String>) -> String {
    value.cloned().unwrap_or_default()
}

/// Adds, with 0 for the number, each exposed port that `lines` doesn't
/// publish.
fn unnumbered(
    found: &ContainerInspectResponse,
    all_exposed: bool,
    mut lines: Vec<PortLine>,
) -> Vec<PortLine> {
    if !all_exposed {
        return lines;
    }
    let exposed = found
        .config
        .as_ref()
        .and_then(|config| config.exposed_ports.as_ref());
    for key in exposed.into_iter().flatten() {
        let (port, protocol) = key.split_once('/').unwrap_or((key.as_str(), "tcp"));
        let container_port = port.parse().unwrap_or(0);
        let same =
            |line: &PortLine| line.container_port == container_port && line.protocol == protocol;
        if lines
            .iter()
            .any(|line| same(line) && line.host_port.is_some())
        {
            continue;
        }
        lines.retain(|line| !same(line));
        lines.push(PortLine {
            container_port,
            protocol: protocol.to_owned(),
            host_ip: String::new(),
            host_port: Some(0),
        });
    }
    lines
}

fn ports(found: &ContainerInspectResponse) -> Vec<PortLine> {
    let live = found
        .network_settings
        .as_ref()
        .and_then(|n| n.ports.as_ref());
    let bound = live.is_some_and(|map| map.values().flatten().any(|list| !list.is_empty()));
    // A stopped container lists none: what it is set to publish counts then,
    // or an Edit would leave its ports out.
    // On the machine's own network nothing is published, whatever the
    // settings say: the engine ignores them there.
    let own_network = found
        .host_config
        .as_ref()
        .and_then(|host| host.network_mode.as_deref())
        == Some("host");
    let set = found
        .host_config
        .as_ref()
        .and_then(|host| host.port_bindings.as_ref())
        .filter(|map| !bound && !own_network && !map.is_empty());
    let from_settings = set.is_some();
    // Set to publish every exposed port, and stopped: none is listed with a
    // number.
    let all_exposed = !bound
        && !own_network
        && found
            .host_config
            .as_ref()
            .is_some_and(|host| host.publish_all_ports == Some(true));
    let Some(map) = set.or(live) else {
        return unnumbered(found, all_exposed, Vec::new());
    };
    let mut lines: Vec<PortLine> = map
        .iter()
        .flat_map(|(key, bindings)| {
            let (port, protocol) = key.split_once('/').unwrap_or((key.as_str(), "tcp"));
            let container_port = port.parse().unwrap_or(0);
            let unpublished = PortLine {
                container_port,
                protocol: protocol.to_owned(),
                host_ip: String::new(),
                host_port: None,
            };
            match bindings.as_deref() {
                // Set to be published, with no number at all.
                Some([]) if from_settings => vec![PortLine {
                    host_port: Some(0),
                    ..unpublished
                }],
                None | Some([]) => vec![unpublished],
                Some(bindings) => bindings
                    .iter()
                    .map(|binding| PortLine {
                        host_ip: text(binding.host_ip.as_ref()),
                        // 0: published, without a fixed number or as a
                        // range.
                        host_port: binding
                            .host_port
                            .as_ref()
                            .and_then(|p| p.parse().ok())
                            .or(from_settings.then_some(0)),
                        ..unpublished.clone()
                    })
                    .collect(),
            }
        })
        .collect();
    lines = unnumbered(found, all_exposed, lines);
    lines.sort_by(|a, b| {
        (a.container_port, &a.protocol, &a.host_ip).cmp(&(
            b.container_port,
            &b.protocol,
            &b.host_ip,
        ))
    });
    lines
}

fn mounts(found: &ContainerInspectResponse) -> Vec<DetailMount> {
    found
        .mounts
        .iter()
        .flatten()
        .map(|mount| {
            let kind = mount
                .typ
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            let source = mount
                .name
                .clone()
                .filter(|name| !name.is_empty())
                .or_else(|| mount.source.clone());
            let source = source.unwrap_or_default();
            let target = text(mount.destination.as_ref());
            let socket = [&source, &target]
                .iter()
                .any(|path| path.ends_with(".sock"));
            DetailMount {
                mount: Mount {
                    kind,
                    source,
                    target,
                    read_only: mount.rw == Some(false),
                    socket,
                },
                mode: text(mount.mode.as_ref()),
            }
        })
        .collect()
}

fn networks(found: &ContainerInspectResponse) -> Vec<DetailNetwork> {
    let mut list: Vec<DetailNetwork> = found
        .network_settings
        .as_ref()
        .and_then(|n| n.networks.as_ref())
        .into_iter()
        .flatten()
        .map(|(name, endpoint)| DetailNetwork {
            network: ContainerNetwork {
                name: name.clone(),
                ipv4: endpoint.ip_address.clone().filter(|ip| !ip.is_empty()),
                ipv6: endpoint
                    .global_ipv6_address
                    .clone()
                    .filter(|ip| !ip.is_empty()),
            },
            aliases: endpoint.aliases.clone().unwrap_or_default(),
        })
        .collect();
    list.sort_by(|a, b| a.network.name.cmp(&b.network.name));
    list
}

fn limits(host: Option<&HostConfig>) -> (u64, u64, Option<i64>) {
    let positive = |value: Option<i64>| value.and_then(|v| u64::try_from(v).ok()).unwrap_or(0);
    (
        positive(host.and_then(|h| h.memory)),
        positive(host.and_then(|h| h.nano_cpus)),
        host.and_then(|h| h.pids_limit).filter(|limit| *limit > 0),
    )
}

/// Whether [`details_from`] hides this value of `target`'s, so the form never
/// had it to send back.
pub fn value_hidden(target: &Target, own_id: &str, name: &str, value: &str) -> bool {
    let withheld = is_protected(target, own_id) && !label_lists(target, "ghostship.allow", WORD);
    let named = target
        .labels
        .get("ghostship.hide-env")
        .is_some_and(|names| {
            names
                .split(',')
                .any(|hidden| hidden.trim().eq_ignore_ascii_case(name))
        });
    withheld || named || hide_value(name, value).is_none()
}

/// Whether some of the value goes unseen: hidden altogether, in part (a
/// password inside an address) or cut short.
pub fn value_unseen(target: &Target, own_id: &str, name: &str, value: &str) -> bool {
    value_hidden(target, own_id, name, value) || !shown_in_full(name, value)
}

/// The details of `found` (the engine's inspect answer for `target`), with
/// values hidden by rule, the `ghostship.hide-env` names hidden too, and a
/// protected container's environment and labels withheld unless it has
/// `ghostship.allow=inspect`. `repo_digests` are the image's own.
pub fn details_from(
    found: &ContainerInspectResponse,
    target: &Target,
    own_id: &str,
    repo_digests: &[String],
    quadlet_unit: Option<String>,
) -> ContainerDetails {
    let config = found.config.as_ref();
    let host = found.host_config.as_ref();
    let state = found.state.as_ref();
    let withheld = is_protected(target, own_id) && !label_lists(target, "ghostship.allow", WORD);
    let hide_more: Vec<String> = target
        .labels
        .get("ghostship.hide-env")
        .map(|names| {
            names
                .split(',')
                .map(|name| name.trim().to_ascii_uppercase())
                .collect()
        })
        .unwrap_or_default();
    let mut hidden = 0u32;
    let mut shown = |name: &str, value: &str| {
        let value = if hide_more.contains(&name.to_ascii_uppercase()) {
            None
        } else {
            hide_value(name, value)
        };
        hidden += u32::from(value.is_none());
        value
    };
    let env = if withheld {
        Vec::new()
    } else {
        config
            .and_then(|c| c.env.as_ref())
            .into_iter()
            .flatten()
            .map(|line| {
                let (name, value) = line.split_once('=').unwrap_or((line.as_str(), ""));
                EnvVar {
                    name: name.to_owned(),
                    value: shown(name, value),
                }
            })
            .collect()
    };
    let labels = if withheld {
        Vec::new()
    } else {
        let mut sorted: Vec<(&String, &String)> = config
            .and_then(|c| c.labels.as_ref())
            .into_iter()
            .flatten()
            .collect();
        sorted.sort();
        sorted
            .into_iter()
            .map(|(name, value)| (name.clone(), shown(name, value)))
            .collect()
    };
    let health = state.and_then(|s| s.health.as_ref()).map(|health| Health {
        status: health
            .status
            .map(|status| status.to_string())
            .unwrap_or_default(),
        failing_streak: health
            .failing_streak
            .and_then(|streak| u32::try_from(streak).ok())
            .unwrap_or(0),
        last_output: health
            .log
            .as_ref()
            .and_then(|log| log.last())
            .and_then(|check| check.output.as_deref())
            // Hidden by the rules first, on the whole output, then cut: a
            // cut could split a secret into a part the rules no longer see.
            .map(|output| hide_value("", output.trim()).unwrap_or_else(|| HIDDEN.to_owned()))
            .map(|output| output.chars().take(MAX_VALUE).collect::<String>()),
    });
    let (memory_limit, nano_cpus, pids_limit) = limits(host);
    // Said here, from the values themselves: what a form may not send back.
    let mut not_whole = Vec::new();
    if !withheld {
        for line in config.and_then(|c| c.env.as_ref()).into_iter().flatten() {
            let (name, value) = line.split_once('=').unwrap_or((line.as_str(), ""));
            if value_unseen(target, own_id, name, value) || value.contains(['\n', '\r']) {
                not_whole.push(format!("env:{name}"));
            }
        }
        for (name, value) in config.and_then(|c| c.labels.as_ref()).into_iter().flatten() {
            if value_unseen(target, own_id, name, value) || value.contains(['\n', '\r']) {
                not_whole.push(format!("label:{name}"));
            }
        }
    }
    for (field, words) in [
        ("command", config.and_then(|c| c.cmd.as_deref())),
        ("entrypoint", config.and_then(|c| c.entrypoint.as_deref())),
    ] {
        if words.is_some_and(|words| !words_shown_whole(words)) {
            not_whole.push(field.to_string());
        }
    }
    not_whole.sort();
    let mut details = ContainerDetails {
        name: target.name.clone(),
        id: short(found.id.as_deref().unwrap_or(&target.id)),
        image: text(config.and_then(|c| c.image.as_ref())),
        image_id: short(found.image.as_deref().unwrap_or_default()),
        image_digest: repo_digests
            .iter()
            .find_map(|digest| digest.split_once('@').map(|(_, sha)| sha.to_owned())),
        created: found
            .created
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        started_at: state
            .and_then(|s| s.started_at.clone())
            .filter(|at| !at.starts_with("0001")),
        state: state
            .and_then(|s| s.status)
            .map(|status| status.to_string())
            .unwrap_or_default(),
        exit_code: state.and_then(|s| s.exit_code).unwrap_or(0),
        restart_policy: host
            .and_then(|h| h.restart_policy.as_ref())
            .and_then(|p| p.name)
            .map(|name| name.to_string())
            .unwrap_or_default(),
        restart_count: found
            .restart_count
            .and_then(|count| u32::try_from(count).ok())
            .unwrap_or(0),
        health,
        command: hide_args(config.and_then(|c| c.cmd.as_deref()).unwrap_or_default()),
        entrypoint: hide_args(
            config
                .and_then(|c| c.entrypoint.as_deref())
                .unwrap_or_default(),
        ),
        working_dir: text(config.and_then(|c| c.working_dir.as_ref())),
        user: text(config.and_then(|c| c.user.as_ref())),
        network_mode: text(host.and_then(|h| h.network_mode.as_ref())),
        pod: None,
        privileged: host.and_then(|h| h.privileged).unwrap_or(false),
        cap_add: host.and_then(|h| h.cap_add.clone()).unwrap_or_default(),
        read_only_root: host.and_then(|h| h.readonly_rootfs).unwrap_or(false),
        memory_limit,
        nano_cpus,
        pids_limit,
        env,
        ports: ports(found),
        mounts: mounts(found),
        networks: networks(found),
        labels,
        quadlet_unit,
        auto_update: target.labels.get("io.containers.autoupdate").cloned(),
        hidden,
        cut: false,
        not_whole,
        retype: Vec::new(),
    };
    fit(&mut details);
    details
}

/// What an Edit would keep unseen of `found`, as [`ContainerDetails::retype`]
/// says it.
fn retype(
    found: &ContainerInspectResponse,
    image: &ImageSets,
    target: &Target,
    own_id: &str,
) -> Vec<String> {
    let hidden = |name: &str, value: &str| value_unseen(target, own_id, name, value);
    let kept = unseen(
        found,
        found,
        image,
        &hidden,
        &|_, _, _| false,
        (false, false),
    );
    kept.variables
        .iter()
        .take(MAX_ENV)
        .map(|name| format!("env:{name}"))
        .chain(kept.places.iter().map(ToString::to_string))
        .collect()
}

/// Reads `target`'s details from the engine (with its image's digests) and
/// hides them. The caller has checked [`inspect_refusal`].
pub async fn inspect(
    docker: &Docker,
    target: &Target,
    own_id: &str,
    quadlet_unit: Option<String>,
    console: bool,
) -> Result<ContainerDetails, String> {
    let found = docker
        .inspect_container(
            &target.id,
            None::<bollard::query_parameters::InspectContainerOptions>,
        )
        .await
        .map_err(|error| format!("can't read {}'s details: {error}", target.name))?;
    let image = found.image.clone().unwrap_or_default();
    let (digests, sets) = match docker.inspect_image(&image).await {
        Ok(image) => (
            image.repo_digests.unwrap_or_default(),
            image.config.map(ImageSets::of),
        ),
        Err(_) => (Vec::new(), None),
    };
    let mut details = details_from(&found, target, own_id, &digests, quadlet_unit);
    let withheld = is_protected(target, own_id) && !label_lists(target, "ghostship.allow", WORD);
    // Where hidden values may be read anyway, nothing has to be typed again.
    if !console && !withheld {
        details.retype = retype(&found, &sets.unwrap_or_default(), target, own_id);
    }
    Ok(details)
}

#[cfg(test)]
#[path = "inspect_tests.rs"]
mod tests;
