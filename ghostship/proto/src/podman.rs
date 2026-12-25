//! What Podman's own API (libpod) says that its Docker-compatible API does
//! not: pods and their members, which container is a pod's infra container,
//! whether the engine runs rootless, its cgroup version, disk use, and
//! Podman-only events (C5 task 1b). Portainer reads only the Docker API, so it
//! shows none of these on Podman (measured 2026-12-13).
use serde::{Deserialize, Serialize};

/// One published port: `host_port` on `host_ip` (empty: all addresses) to
/// `container_port` inside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedPort {
    pub host_ip: String,
    pub host_port: u16,
    pub container_port: u16,
    pub protocol: String,
}

/// A container as libpod lists it, with what the Docker API leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodmanContainer {
    pub id: String,
    pub name: String,
    pub state: String,
    /// The pod's name, when the container is in one.
    pub pod: Option<String>,
    /// A pod's own placeholder container: never shown as an app.
    pub is_infra: bool,
    /// Set by quadlets (`--cidfile`); a hint only, systemd decides.
    pub cid_file: Option<String>,
    pub exit_code: i32,
    pub restarts: u32,
    pub ports: Vec<PublishedPort>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodMember {
    pub id: String,
    pub name: String,
    pub state: String,
}

/// A pod: its members (infra container left out) and the ports it
/// publishes, which belong to the pod, not to each member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pod {
    pub id: String,
    pub name: String,
    pub state: String,
    pub infra_id: Option<String>,
    pub members: Vec<PodMember>,
    pub networks: Vec<String>,
    pub ports: Vec<PublishedPort>,
    /// The systemd unit that runs it, when it is a quadlet pod (its own
    /// `PODMAN_SYSTEMD_UNIT` label, measured 2026-12-13; podman-compose's
    /// `podman-compose@` units are not quadlets).
    #[serde(default)]
    pub unit: Option<String>,
}

/// Ghostship answers [`PodsRequest`] and [`PodActionRequest`] (allowed by
/// `pods`; Podman only).
pub const FEATURE_PODS: &str = "pods";
/// The most pods listed.
pub const MAX_PODS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodsRequest {
    pub id: u64,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodActionRequest {
    pub id: u64,
    pub at: i64,
    pub pod: String,
    pub action: PodAction,
}

/// Pods made by Ghostship through the engine (C5 Task 2b, where there is no
/// quadlet folder to write a `.pod` file in).
pub const FEATURE_POD_CREATE: &str = "pod_create";
/// The most ports a new pod publishes.
pub const MAX_POD_PORTS: usize = 16;

/// One port a new pod publishes on the machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodPort {
    /// The address of the machine it is published on: empty for every
    /// address, left out when the sender doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_ip: Option<String>,
    pub host_port: u16,
    pub container_port: u16,
    /// tcp or udp.
    pub protocol: String,
}

/// Make an empty pod; needs `pods` and `create`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodCreateRequest {
    pub id: u64,
    pub at: i64,
    pub name: String,
    pub ports: Vec<PodPort>,
}

/// A pod's name as Podman allows names: a letter or digit first, then
/// letters, digits and `_ . -`, at most 64.
pub fn pod_name_ok(name: &str) -> bool {
    name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// Ports as typed, one per line or comma: `8080:80` or `8080:80/udp`.
/// `None` when one isn't a port, or there are too many.
pub fn parse_pod_ports(text: &str) -> Option<Vec<PodPort>> {
    let mut ports = Vec::new();
    for item in text
        .split([',', '\n'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let (pair, protocol) = item.split_once('/').unwrap_or((item, "tcp"));
        if protocol != "tcp" && protocol != "udp" {
            return None;
        }
        let (host, inside) = pair.split_once(':')?;
        let host_port: u16 = host.trim().parse().ok().filter(|port| *port > 0)?;
        let container_port: u16 = inside.trim().parse().ok().filter(|port| *port > 0)?;
        ports.push(PodPort {
            host_ip: None,
            host_port,
            container_port,
            protocol: protocol.to_owned(),
        });
    }
    (ports.len() <= MAX_POD_PORTS).then_some(ports)
}

/// What can be done to a whole pod (C5 task 2b, from the Cockpit study).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PodAction {
    Start,
    Stop,
    Restart,
    Remove,
}

impl PodAction {
    pub const ALL: [Self; 4] = [Self::Start, Self::Stop, Self::Restart, Self::Remove];

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.word() == word)
    }

    /// Whether it makes sense for a pod in `state` (Podman's `Running`,
    /// `Degraded`, `Exited`, `Created`, ...). Remove needs a stopped pod
    /// that isn't a quadlet's (its file is in Stacks), as Ghostship checks.
    pub fn fits(self, state: &str, quadlet: bool) -> bool {
        let up = state.eq_ignore_ascii_case("running") || state.eq_ignore_ascii_case("degraded");
        let stopped = state.eq_ignore_ascii_case("exited") || state.eq_ignore_ascii_case("created");
        match self {
            Self::Start => !state.eq_ignore_ascii_case("running"),
            Self::Stop | Self::Restart => up,
            Self::Remove => stopped && !quadlet,
        }
    }

    /// The allow word it needs besides `pods`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Remove => "remove",
        }
    }
}

/// Whether a `PODMAN_SYSTEMD_UNIT` value is a quadlet's unit: podman-compose
/// sets the same label for its own `podman-compose@<project>` units
/// (Cockpit study, finding C3-c).
pub fn quadlet_unit(label: Option<&str>) -> Option<&str> {
    label.filter(|unit| !unit.is_empty() && !unit.starts_with("podman-compose@"))
}

/// The engine itself, in the words Portainer's Host page leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineInfo {
    /// Always "podman" here; Docker answers through the Docker API.
    pub engine: String,
    pub version: String,
    pub rootless: bool,
    pub cgroup_version: String,
    pub storage_driver: String,
    pub os: String,
    pub kernel: String,
}

/// Disk use by kind, in bytes, with counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskUse {
    pub images: u32,
    pub images_bytes: u64,
    pub containers: u32,
    /// Each container's own writable layer.
    pub containers_bytes: u64,
    pub volumes: u32,
    pub volumes_bytes: u64,
}

/// One engine event, kept as the engine named it (`kind` "container", "pod",
/// "image", "volume", "network", "system"; `action` "create", "init",
/// "refresh", ...). Bottleship puts it into words; an action it has no
/// words for is still shown, never dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineEvent {
    /// Seconds since 1970.
    pub at: i64,
    pub kind: String,
    pub action: String,
    /// The container, pod, image, volume or network it is about.
    pub name: Option<String>,
    /// The pod the container is in, when it is in one.
    pub pod_id: Option<String>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::PodAction;

    #[test]
    fn pod_actions_follow_the_state() {
        for action in PodAction::ALL {
            assert_eq!(PodAction::from_word(action.word()), Some(action));
        }
        assert!(PodAction::Start.fits("Exited", false));
        assert!(!PodAction::Start.fits("Running", false));
        assert!(PodAction::Stop.fits("Degraded", false));
        assert!(!PodAction::Stop.fits("Exited", false));
        assert!(PodAction::Remove.fits("Exited", false));
        assert!(!PodAction::Remove.fits("Running", false));
        // A quadlet pod's file is in Stacks.
        assert!(!PodAction::Remove.fits("Exited", true));
    }

    #[test]
    fn new_pod_names_and_ports() {
        assert!(super::pod_name_ok("media"));
        assert!(!super::pod_name_ok("-media"));
        assert!(!super::pod_name_ok("media pod"));
        let ports = super::parse_pod_ports("8080:80\n5353:53/udp, ").unwrap();
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[1].protocol, "udp");
        assert!(super::parse_pod_ports("80").is_none());
        assert!(super::parse_pod_ports("0:80").is_none());
        assert!(super::parse_pod_ports("80:80/sctp").is_none());
        assert_eq!(super::parse_pod_ports("").unwrap().len(), 0);
    }
}
