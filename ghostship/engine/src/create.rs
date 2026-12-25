//! Making a container from Bottleship's form (C5 Task 4): Add (a new
//! one), Duplicate (a new one from another's settings) and Edit (made again
//! in its place, put back if the new one fails). Checked again here: the
//! words, the spec, `stack_powers` for more power, the bind roots, and a
//! protected container is never edited nor its kept values copied.

use std::collections::HashMap;

use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, EndpointSettings, HostConfig, NetworkingConfig, PortBinding,
    RestartPolicy, RestartPolicyNameEnum,
};
use bollard::query_parameters::{CreateContainerOptionsBuilder, CreateImageOptionsBuilder};
use ghostship_proto::create::{ContainerSpec, CreateRequest, refusal};

use crate::containers::{Target, is_protected, is_quadlet};
use crate::update::Outcome;

fn policy(name: &str) -> Option<RestartPolicy> {
    let name = match name {
        "always" => RestartPolicyNameEnum::ALWAYS,
        "unless-stopped" => RestartPolicyNameEnum::UNLESS_STOPPED,
        "on-failure" => RestartPolicyNameEnum::ON_FAILURE,
        _ => return None,
    };
    Some(RestartPolicy {
        name: Some(name),
        maximum_retry_count: None,
    })
}

/// The engine's body for `spec`, with kept environment values from `kept`
/// (a kept name missing there is left out), and the networks joined after
/// it is made (the first is given at once).
pub fn body_for(
    spec: &ContainerSpec,
    kept: &HashMap<String, String>,
) -> (ContainerCreateBody, Vec<(String, EndpointSettings)>) {
    let env: Vec<String> = spec
        .env
        .iter()
        .filter_map(|setting| {
            let value = setting
                .value
                .clone()
                .or_else(|| kept.get(&setting.name).cloned())?;
            Some(format!("{}={value}", setting.name))
        })
        .collect();
    let mut exposed: Vec<String> = Vec::new();
    let mut bindings: HashMap<String, Option<Vec<PortBinding>>> = HashMap::new();
    for port in &spec.ports {
        let key = format!("{}/{}", port.container_port, port.protocol);
        if !exposed.contains(&key) {
            exposed.push(key.clone());
        }
        bindings
            .entry(key)
            .or_insert_with(|| Some(Vec::new()))
            .get_or_insert_with(Vec::new)
            .push(PortBinding {
                host_ip: None,
                host_port: Some(port.host_port.to_string()),
            });
    }
    let binds: Vec<String> = spec
        .binds
        .iter()
        .map(|bind| {
            let ro = if bind.read_only { ":ro" } else { "" };
            format!("{}:{}{ro}", bind.source, bind.target)
        })
        .collect();
    let mut networks = spec.networks.clone();
    let host_network = networks.iter().any(|network| network == "host");
    let first = if host_network {
        None
    } else {
        (!networks.is_empty()).then(|| networks.remove(0))
    };
    let host = HostConfig {
        binds: (!binds.is_empty()).then_some(binds),
        port_bindings: (!bindings.is_empty()).then_some(bindings),
        restart_policy: policy(&spec.restart_policy),
        memory: i64::try_from(spec.memory).ok().filter(|memory| *memory > 0),
        nano_cpus: i64::try_from(spec.nano_cpus).ok().filter(|cpus| *cpus > 0),
        privileged: spec.privileged.then_some(true),
        cap_add: (!spec.cap_add.is_empty()).then(|| spec.cap_add.clone()),
        devices: (!spec.devices.is_empty()).then(|| {
            spec.devices
                .iter()
                .map(|device| {
                    let mut parts = device.split(':');
                    let on_host = parts.next().unwrap_or_default().to_string();
                    let inside = parts.next().map_or_else(|| on_host.clone(), str::to_string);
                    bollard::models::DeviceMapping {
                        path_on_host: Some(on_host),
                        path_in_container: Some(inside),
                        cgroup_permissions: Some("rwm".to_string()),
                    }
                })
                .collect()
        }),
        network_mode: if host_network {
            Some("host".to_string())
        } else {
            first.clone()
        },
        ..HostConfig::default()
    };
    let body = ContainerCreateBody {
        image: Some(spec.image.clone()),
        cmd: (!spec.command.is_empty()).then(|| spec.command.clone()),
        entrypoint: (!spec.entrypoint.is_empty()).then(|| spec.entrypoint.clone()),
        env: (!env.is_empty()).then_some(env),
        labels: (!spec.labels.is_empty()).then(|| spec.labels.iter().cloned().collect()),
        hostname: (!spec.hostname.is_empty()).then(|| spec.hostname.clone()),
        exposed_ports: (!exposed.is_empty()).then_some(exposed),
        host_config: Some(host),
        networking_config: first.map(|network| NetworkingConfig {
            endpoints_config: Some(HashMap::from([(network, EndpointSettings::default())])),
        }),
        ..ContainerCreateBody::default()
    };
    let later = if host_network {
        Vec::new()
    } else {
        networks
            .into_iter()
            .map(|network| (network, EndpointSettings::default()))
            .collect()
    };
    (body, later)
}

/// The environment of `target` as name to value, for kept values; refused
/// for a protected container unless it has `ghostship.allow=inspect`.
async fn kept_values(
    docker: &Docker,
    target: &Target,
    own_id: &str,
) -> Result<HashMap<String, String>, String> {
    if is_protected(target, own_id)
        && !crate::inspect::label_lists(target, "ghostship.allow", crate::inspect::WORD)
    {
        return Err(format!(
            "{} is protected: its values aren't copied",
            target.name
        ));
    }
    let found = docker
        .inspect_container(
            &target.id,
            None::<bollard::query_parameters::InspectContainerOptions>,
        )
        .await
        .map_err(|error| format!("can't read {}'s settings: {error}", target.name))?;
    Ok(found
        .config
        .and_then(|config| config.env)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|line| {
            line.split_once('=')
                .map(|(name, value)| (name.to_string(), value.to_string()))
        })
        .collect())
}

pub async fn pull(
    docker: &Docker,
    image: &str,
    login: Option<&bollard::auth::DockerCredentials>,
) -> Result<(), String> {
    use futures_util::StreamExt;
    let slow = docker
        .clone()
        .with_timeout(std::time::Duration::from_secs(600));
    let mut pulling = slow.create_image(
        Some(CreateImageOptionsBuilder::new().from_image(image).build()),
        None,
        login.cloned(),
    );
    while let Some(step) = pulling.next().await {
        step.map_err(|error| format!("the image couldn't be downloaded ({error})"))?;
    }
    Ok(())
}

/// Does what `asked` says. `bind_roots`: the machine's
/// `GHOSTSHIP_STACK_BIND_ROOTS`. Edit answers the update's outcome words.
pub async fn create(
    docker: &Docker,
    asked: &CreateRequest,
    allowed: &[String],
    bind_roots: &[String],
    own_id: &str,
    data: &std::path::Path,
    login: Option<&bollard::auth::DockerCredentials>,
) -> Result<String, String> {
    let spec = &asked.spec;
    if let Some(why) = refusal(spec, allowed, bind_roots) {
        return Err(why);
    }
    if spec.pod.is_some() {
        return Err(
            "a container joins a pod through Stacks (a .container file with Pod=)".to_string(),
        );
    }
    let from = match &asked.from {
        Some(name) => Some(crate::containers::find(docker, name).await?),
        None => None,
    };
    let needs_kept = spec.env.iter().any(|setting| setting.value.is_none());
    let kept = match (&from, needs_kept) {
        (Some(from), true) => kept_values(docker, from, own_id).await?,
        (None, true) => return Err("a value to keep needs the container it came from".to_string()),
        (_, false) => HashMap::new(),
    };
    if spec.pull {
        pull(docker, &spec.image, login).await?;
    }
    let (body, later) = body_for(spec, &kept);
    if asked.replace {
        let Some(target) = from else {
            return Err("Edit needs the container it changes".to_string());
        };
        if is_protected(&target, own_id) {
            return Err(format!("{} is protected", target.name));
        }
        if is_quadlet(&target) {
            return Err(format!(
                "{} is run by systemd (a quadlet): change its file in Stacks",
                target.name
            ));
        }
        if target.name != spec.name {
            return Err("Edit keeps the name: rename it on its own".to_string());
        }
        return match crate::update::replace_with(docker, &target, body, later, data).await {
            Outcome::Updated | Outcome::UpToDate => {
                Ok(format!("made {} again with the new settings", spec.name))
            }
            Outcome::PutBack(why) => Err(format!(
                "the new settings failed ({why}); the old container is back"
            )),
            Outcome::NotUpdated(why) => Err(why),
            Outcome::Broken(why) => Err(why),
        };
    }
    let made = docker
        .create_container(
            Some(
                CreateContainerOptionsBuilder::new()
                    .name(&spec.name)
                    .build(),
            ),
            body,
        )
        .await
        .map_err(|error| format!("the container couldn't be made ({error})"))?;
    for (network, endpoint) in later {
        docker
            .connect_network(
                &network,
                bollard::models::NetworkConnectRequest {
                    container: made.id.clone(),
                    endpoint_config: Some(endpoint),
                },
            )
            .await
            .map_err(|error| {
                format!(
                    "made {}, but it couldn't join {network} ({error})",
                    spec.name
                )
            })?;
    }
    if asked.start {
        docker
            .start_container(
                &made.id,
                None::<bollard::query_parameters::StartContainerOptions>,
            )
            .await
            .map_err(|error| format!("made {}, but it didn't start ({error})", spec.name))?;
        return Ok(format!("made and started {}", spec.name));
    }
    Ok(format!("made {}", spec.name))
}

#[cfg(test)]
#[path = "create_tests.rs"]
mod tests;
