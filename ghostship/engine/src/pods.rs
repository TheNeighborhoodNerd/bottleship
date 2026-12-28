//! Pods as their own thing (C5 task 2b, from the Cockpit study): start,
//! stop, restart and remove a whole pod. A quadlet pod acts through systemd
//! only, and is never removed here (its `.pod` file is, through Stacks).
//! Removal is never forced: a running pod is stopped first.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

use bollard::Docker;
use ghostship_proto::podman::{MAX_POD_PORTS, Pod, PodAction, PodCreateRequest, pod_name_ok};
use serde_json::{Value, json};

use crate::libpod;

/// Where an action on a pod goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// systemd runs the pod: its unit, checked before use.
    Systemd(String),
    /// Podman's own API: the method and the path under it.
    Engine { remove: bool, path: String },
}

/// Why `action` may not be done to `pod`, or `None` if it may.
/// `protected_member`: a member that is protected (Ghostship, Bottleship,
/// Caddy, labelled ones), if any.
pub fn pod_refusal(
    pod: &Pod,
    action: PodAction,
    allowed: &[String],
    protected_member: Option<&str>,
) -> Option<String> {
    for word in ["pods", action.word()] {
        if !allowed.iter().any(|given| given == word) {
            return Some(format!("this machine doesn't allow \"{word}\""));
        }
    }
    if !crate::containers::name_ok(&pod.name) {
        return Some("that pod name isn't one Ghostship acts on".to_owned());
    }
    if let Some(member) = protected_member {
        return Some(format!("{} holds {member}, which is protected", pod.name));
    }
    if action == PodAction::Remove {
        if pod.unit.is_some() {
            return Some(format!(
                "{} is run by systemd (a quadlet): remove its .pod file instead",
                pod.name
            ));
        }
        if !pod.state.eq_ignore_ascii_case("exited") && !pod.state.eq_ignore_ascii_case("created") {
            return Some(format!("stop {} first", pod.name));
        }
    }
    None
}

/// Where `action` on `pod` goes (after [`pod_refusal`]).
pub fn route(pod: &Pod, action: PodAction) -> Route {
    if let Some(unit) = &pod.unit {
        return Route::Systemd(unit.clone());
    }
    let name = &pod.name;
    match action {
        PodAction::Start => Route::Engine {
            remove: false,
            path: format!("pods/{name}/start"),
        },
        PodAction::Stop => Route::Engine {
            remove: false,
            path: format!("pods/{name}/stop"),
        },
        PodAction::Restart => Route::Engine {
            remove: false,
            path: format!("pods/{name}/restart"),
        },
        PodAction::Remove => Route::Engine {
            remove: true,
            path: format!("pods/{name}"),
        },
    }
}

/// The containers that go with the pod when it is removed (the infra
/// container is not one people know about).
pub fn members_to_go(pod: &Pod) -> Vec<String> {
    pod.members
        .iter()
        .map(|member| member.name.clone())
        .collect()
}

/// The engine's pods, infra containers left out of their members.
pub async fn pods(socket: &Path) -> Result<Vec<Pod>, String> {
    Ok(pods_and_containers(socket).await?.0)
}

async fn pods_and_containers(
    socket: &Path,
) -> Result<(Vec<Pod>, Vec<ghostship_proto::podman::PodmanContainer>), String> {
    let containers =
        libpod::parse_containers(&libpod::get(socket, "containers/json?all=true").await?)?;
    let pods = libpod::parse_pods(&libpod::get(socket, "pods/json").await?, &containers)?;
    Ok((pods, containers))
}

/// How long the container list waits for Podman to say which pods there are:
/// it is read in the loop that answers Bottleship.
const NAMES_LIMIT: Duration = Duration::from_secs(3);
/// How long Podman is left alone after giving no answer in time.
const SILENT_FOR: Duration = Duration::from_secs(60);
/// For the log, once each time it starts and ends.
const TOO_SLOW: &str = "The container engine took more than 3 seconds to list its containers, so Bottleship may not show which pod they are in, or which are unhealthy. Ghostship asks again every minute.";
const IN_TIME_AGAIN: &str = "The container engine lists its containers in time again.";
/// More names than one list holds: those of containers long gone are dropped.
const MAX_NAMES: usize = 1000;

/// The infra containers there are, with their states, from the last answer.
/// Nobody made them and nothing is done to them by hand, so no list, count or
/// usage has them.
static INFRA: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// Whether this is a pod's infra container, as far as is known.
pub fn is_infra(name: &str) -> bool {
    INFRA
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .contains_key(name)
}

/// The known infra containers' states.
pub fn infra_states() -> Vec<String> {
    INFRA
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .cloned()
        .collect()
}

/// Which pod each container is in, for the container list. Kept between
/// rounds: when Podman gives no answer once, the list keeps its pods.
#[derive(Debug, Default)]
pub struct PodNames {
    /// Container name to pod name.
    pods: BTreeMap<String, String>,
    /// The infra containers' names: nobody made them, so they aren't listed.
    infra: BTreeSet<String>,
    /// What the health checks say, by container.
    health: BTreeMap<String, String>,
    /// The engine has no pods to ask for (Docker).
    none: bool,
    wait_until: Option<tokio::time::Instant>,
    /// The last time it was asked, the answer took too long.
    slow: bool,
}

impl PodNames {
    /// Notes whether the engine answered in time. What to log, when that
    /// changed: a slow one would otherwise fill the log.
    pub(crate) fn answered(&mut self, in_time: bool) -> Option<&'static str> {
        let was_slow = std::mem::replace(&mut self.slow, !in_time);
        match (was_slow, in_time) {
            (false, false) => Some(TOO_SLOW),
            (true, true) => Some(IN_TIME_AGAIN),
            _ => None,
        }
    }

    /// Asks the engine at `socket` which pods its containers are in. Docker
    /// says once that it has no such call, and isn't asked again.
    pub async fn refresh(&mut self, socket: &Path) {
        let now = tokio::time::Instant::now();
        if self.none || self.wait_until.is_some_and(|until| now < until) {
            return;
        }
        let asked = libpod::get_with_status(socket, "containers/json?all=true");
        let answer = tokio::time::timeout(NAMES_LIMIT, asked).await;
        // One that gave no answer at all (it is off) is neither.
        if !matches!(answer, Ok(Err(_)))
            && let Some(said) = self.answered(answer.is_ok())
        {
            eprintln!("{said}");
        }
        match answer {
            Ok(Ok((200, body))) => {
                if let Ok(found) = libpod::parse_containers(&body) {
                    self.learn(&found);
                    let infra = found.iter().filter(|container| container.is_infra);
                    *INFRA.write().unwrap_or_else(PoisonError::into_inner) = infra
                        .map(|container| (container.name.clone(), container.state.clone()))
                        .collect();
                }
                if let Ok(health) = libpod::parse_health(&body) {
                    self.health = health.into_iter().collect();
                }
            }
            Ok(Ok((400..=499, _))) => self.none = true,
            Ok(_) => {}
            Err(_) => self.wait_until = Some(now + SILENT_FOR),
        }
    }

    pub(crate) fn learn(&mut self, found: &[ghostship_proto::podman::PodmanContainer]) {
        if self.pods.len() > MAX_NAMES {
            self.pods.clear();
        }
        self.infra.clear();
        for container in found {
            if container.is_infra {
                self.infra.insert(container.name.clone());
            }
            // One not in the answer keeps its pod: a quadlet's container is
            // gone while its unit is stopped.
            match &container.pod {
                Some(pod) => {
                    self.pods.insert(container.name.clone(), pod.clone());
                }
                None => {
                    self.pods.remove(&container.name);
                }
            }
        }
    }

    /// The pod a container is (or was last) in.
    pub fn of(&self, container: &str) -> Option<&String> {
        self.pods.get(container)
    }

    /// Names each container's pod, and leaves the infra containers out. A
    /// running one gets its health too, where the list didn't say it.
    pub fn fill(&self, containers: &mut Vec<ghostship_proto::Container>) {
        containers.retain(|container| !self.infra.contains(&container.name));
        for container in containers {
            container.pod = self.of(&container.name).cloned();
            if container.health.is_none() && container.state == "running" {
                container.health = self.health.get(&container.name).cloned();
            }
        }
    }
}

/// Every container in the pod by name, the infra container too (it is
/// what holds the pod's network and ports).
fn everyone(pod: &Pod, containers: &[ghostship_proto::podman::PodmanContainer]) -> Vec<String> {
    let mut names: Vec<String> = pod
        .members
        .iter()
        .map(|member| member.name.clone())
        .collect();
    if let Some(infra) = &pod.infra_id {
        names.push(
            containers
                .iter()
                .find(|container| &container.id == infra)
                .map_or_else(|| infra.clone(), |container| container.name.clone()),
        );
    }
    names
}

/// Which member is protected, from each member's check: `Ok(true)`
/// protected, `Ok(false)` not, `Err` could not be checked. Fails closed: a
/// member that can't be checked refuses the whole action, since it might be
/// Ghostship, Bottleship or Caddy.
pub fn protected_member(
    pod: &str,
    checked: &[(String, Result<bool, String>)],
) -> Result<Option<String>, String> {
    for (member, verdict) in checked {
        match verdict {
            Err(_) => return Err(format!("can't check {member}, so {pod} is not acted on")),
            Ok(true) => return Ok(Some(member.clone())),
            Ok(false) => {}
        }
    }
    Ok(None)
}
/// Does `action` to the pod named `name`. `bus`: systemd's bus, needed for
/// a quadlet pod.
pub async fn act_on_pod(
    docker: &Docker,
    socket: &Path,
    bus: Option<&zbus::Connection>,
    name: &str,
    action: PodAction,
    allowed: &[String],
    own_id: &str,
) -> Result<(), String> {
    let (all, containers) = pods_and_containers(socket).await?;
    let pod = all
        .into_iter()
        .find(|pod| pod.name == name)
        .ok_or_else(|| format!("there is no pod {name}"))?;
    let mut checked = Vec::new();
    for member in everyone(&pod, &containers) {
        let verdict = crate::containers::find(docker, &member)
            .await
            .map(|target| crate::containers::is_protected(&target, own_id));
        checked.push((member, verdict));
    }
    let protected = protected_member(&pod.name, &checked)?;
    if let Some(refused) = pod_refusal(&pod, action, allowed, protected.as_deref()) {
        return Err(refused);
    }
    match route(&pod, action) {
        Route::Systemd(unit) => {
            let Some(bus) = bus else {
                return Err(format!(
                    "{name} is run by systemd (a quadlet): Ghostship needs GHOSTSHIP_SYSTEMD to reach systemd (see the guide)"
                ));
            };
            let unit = crate::systemd::pod_unit_for(bus, name, &unit).await?;
            let action = match action {
                PodAction::Start => ghostship_proto::ContainerAction::Start,
                PodAction::Stop => ghostship_proto::ContainerAction::Stop,
                PodAction::Restart => ghostship_proto::ContainerAction::Restart,
                // Refused by pod_refusal already; never a restart by mistake.
                PodAction::Remove => {
                    return Err(format!(
                        "{name} is run by systemd (a quadlet): remove its .pod file instead"
                    ));
                }
            };
            crate::systemd::act(bus, &unit, action)
                .await
                .map_err(|acted| acted.to_string())
        }
        Route::Engine { remove: true, path } => libpod::delete(socket, &path).await.map(drop),
        Route::Engine {
            remove: false,
            path,
        } => libpod::post(socket, &path).await.map(drop),
    }
}

/// Why a new pod isn't made, or `None` (C5 Task 2b): `pods` and `create`,
/// a good name, at most [`MAX_POD_PORTS`] ports of tcp or udp.
pub fn create_refusal(asked: &PodCreateRequest, allowed: &[String]) -> Option<String> {
    for word in ["pods", "create"] {
        if !allowed.iter().any(|given| given == word) {
            return Some(format!("this machine doesn't allow \"{word}\""));
        }
    }
    if !pod_name_ok(&asked.name) {
        return Some("that isn't a pod name".to_string());
    }
    if asked.ports.len() > MAX_POD_PORTS
        || asked.ports.iter().any(|port| {
            // A new pod is published on every address only.
            port.host_ip.is_some()
                || port.host_port == 0
                || port.container_port == 0
                || !matches!(port.protocol.as_str(), "tcp" | "udp")
        })
    {
        return Some("those aren't ports a pod can publish".to_string());
    }
    None
}

/// The body of libpod's `pods/create` for it.
pub fn create_body(asked: &PodCreateRequest) -> Value {
    let ports: Vec<Value> = asked
        .ports
        .iter()
        .map(|port| {
            json!({
                "host_port": port.host_port,
                "container_port": port.container_port,
                "protocol": port.protocol,
            })
        })
        .collect();
    json!({ "name": asked.name, "portmappings": ports })
}

/// Makes the pod through Podman's own API (never on Docker: it has none).
pub async fn create(
    socket: &Path,
    asked: &PodCreateRequest,
    allowed: &[String],
) -> Result<String, String> {
    if let Some(why) = create_refusal(asked, allowed) {
        return Err(why);
    }
    let (status, body) = libpod::post_json(socket, "pods/create", &create_body(asked)).await?;
    match status {
        200..=299 => Ok(format!("made the pod {}", asked.name)),
        409 => Err(format!("there is a pod named {} already", asked.name)),
        404 => Err("only Podman has pods".to_string()),
        _ => Err(format!(
            "Podman refused the pod: {}",
            String::from_utf8_lossy(&body)
                .chars()
                .take(200)
                .collect::<String>()
        )),
    }
}

#[cfg(test)]
#[path = "pods_tests.rs"]
mod tests;
