//! Making a volume or a network (C5 Task 10). Needs `storage_create`.
//!
//! - A volume: name, driver `local`, labels, and options. The options can
//!   mount a folder of the machine (`type=none`, `o=bind`, `device=/a`):
//!   that folder must be inside the machine's bind roots unless it allows
//!   `stack_powers`, as for any container's folder.
//!   So must any device that is a path, whatever the type. Each option
//!   is given once.
//! - A network: bridge, macvlan or ipvlan; subnet, gateway and range;
//!   internal; labels. Macvlan and ipvlan need the machine's interface
//!   they sit on. The engines' own names can't be made (or removed).

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::stacks::powers::{Limits, bind_ok};

pub const WORD: &str = "storage_create";
pub const FEATURE_STORAGE_CREATE: &str = "storage_create";
/// Most labels or options.
pub const MAX_ITEMS: usize = 32;
const MAX_TEXT: usize = 512;
/// Names the engines make themselves.
pub const BUILT_IN_NETWORKS: [&str; 5] = [
    "bridge",
    "host",
    "none",
    "podman",
    "podman-default-kube-network",
];
/// Volume options taken, and the mount types.
pub const VOLUME_OPTIONS: [&str; 3] = ["type", "o", "device"];
pub const VOLUME_TYPES: [&str; 4] = ["none", "tmpfs", "nfs", "nfs4"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkDriver {
    Bridge,
    Macvlan,
    Ipvlan,
}

impl NetworkDriver {
    pub const ALL: [NetworkDriver; 3] = [Self::Bridge, Self::Macvlan, Self::Ipvlan];

    pub fn word(self) -> &'static str {
        match self {
            Self::Bridge => "bridge",
            Self::Macvlan => "macvlan",
            Self::Ipvlan => "ipvlan",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|driver| driver.word() == word)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeSpec {
    pub name: String,
    #[serde(default)]
    pub options: Vec<(String, String)>,
    #[serde(default)]
    pub labels: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkSpec {
    pub name: String,
    pub driver: NetworkDriver,
    #[serde(default)]
    pub subnet: String,
    #[serde(default)]
    pub gateway: String,
    #[serde(default)]
    pub ip_range: String,
    #[serde(default)]
    pub internal: bool,
    /// Macvlan and ipvlan: the machine's interface, like `eth0`.
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub labels: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Made {
    Volume(VolumeSpec),
    Network(NetworkSpec),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageCreateRequest {
    pub id: u64,
    pub at: i64,
    pub made: Made,
}

/// A volume's or network's name as the engines allow them.
pub fn name_ok(name: &str) -> bool {
    name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// An interface name (at most 15 characters, as Linux allows).
pub fn interface_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

fn text_ok(text: &str) -> bool {
    text.len() <= MAX_TEXT && !text.chars().any(char::is_control)
}

fn pairs_ok(pairs: &[(String, String)]) -> bool {
    pairs.len() <= MAX_ITEMS
        && pairs.iter().all(|(key, value)| {
            !key.is_empty() && text_ok(key) && !key.contains('=') && text_ok(value)
        })
}

/// `10.1.0.0/24`, `fd00::/64`: an address and a prefix that fits it.
pub fn subnet_ok(subnet: &str) -> bool {
    let Some((address, prefix)) = subnet.split_once('/') else {
        return false;
    };
    let (Ok(address), Ok(prefix)) = (address.parse::<IpAddr>(), prefix.parse::<u8>()) else {
        return false;
    };
    prefix <= if address.is_ipv4() { 32 } else { 128 }
}

/// Lines of `key=value` (labels or options); `None` if one doesn't read.
pub fn parse_pairs(text: &str) -> Option<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (key, value) = line.split_once('=')?;
        pairs.push((key.trim().to_string(), value.trim().to_string()));
    }
    pairs_ok(&pairs).then_some(pairs)
}

/// What's wrong with it, before anything is sent (and again on the machine).
pub fn problem(made: &Made, limits: &Limits) -> Option<String> {
    match made {
        Made::Volume(volume) => volume_problem(volume, limits),
        Made::Network(network) => network_problem(network),
    }
}

fn volume_problem(volume: &VolumeSpec, limits: &Limits) -> Option<String> {
    if !name_ok(&volume.name) {
        return Some("a volume's name is letters, digits and _ . - (at most 64)".to_string());
    }
    if !pairs_ok(&volume.labels) || !pairs_ok(&volume.options) {
        return Some("write labels and options as key=value".to_string());
    }
    let option = |key: &str| {
        volume
            .options
            .iter()
            .find(|(given, _)| given == key)
            .map(|(_, value)| value.as_str())
    };
    if let Some((key, _)) = volume
        .options
        .iter()
        .find(|(key, _)| !VOLUME_OPTIONS.contains(&key.as_str()))
    {
        return Some(format!(
            "a volume takes the options type, o and device, not {key}"
        ));
    }
    // Each option once (2026-12-24): the engine keeps the last of two and
    // this check reads the first, so a second one would go unchecked.
    if let Some((key, _)) = volume.options.iter().enumerate().find_map(|(at, pair)| {
        volume.options[..at]
            .iter()
            .any(|(earlier, _)| *earlier == pair.0)
            .then_some(pair)
    }) {
        return Some(format!("give the option {key} once, not twice"));
    }
    let kind = option("type");
    if let Some(kind) = kind
        && !VOLUME_TYPES.contains(&kind)
    {
        return Some(format!("the type is none, tmpfs, nfs or nfs4, not {kind}"));
    }
    // A folder or a disk of the machine: only where a container's folder
    // may be. That is a bind (in `o`, however it is spaced), the type
    // `none`, any device that is a path, and a device with no type at all
    // (Podman finds a disk's type by itself).
    let device = option("device").unwrap_or("");
    let binds = option("o").is_some_and(|o| {
        o.split(',')
            .any(|part| matches!(part.trim(), "bind" | "rbind"))
    });
    let local = binds
        || kind == Some("none")
        || device.starts_with('/')
        || (kind.is_none() && !device.is_empty());
    if local && (!device.starts_with('/') || !bind_ok(device, limits)) {
        return Some(format!(
            "the folder {device} isn't inside this machine's bind roots (or it allows \"stack_powers\")"
        ));
    }
    None
}

fn network_problem(network: &NetworkSpec) -> Option<String> {
    if !name_ok(&network.name) {
        return Some("a network's name is letters, digits and _ . - (at most 64)".to_string());
    }
    if BUILT_IN_NETWORKS.contains(&network.name.as_str()) {
        return Some(format!("{} is the engine's own network", network.name));
    }
    if !pairs_ok(&network.labels) {
        return Some("write labels as key=value".to_string());
    }
    if !network.subnet.is_empty() && !subnet_ok(&network.subnet) {
        return Some("write the subnet like 10.1.0.0/24".to_string());
    }
    for (value, what) in [(&network.gateway, "gateway"), (&network.ip_range, "range")] {
        if value.is_empty() {
            continue;
        }
        if network.subnet.is_empty() {
            return Some(format!("a {what} needs a subnet"));
        }
        let fits = if what == "gateway" {
            value.parse::<IpAddr>().is_ok()
        } else {
            subnet_ok(value)
        };
        if !fits {
            return Some(format!("that {what} isn't an address"));
        }
    }
    match network.driver {
        NetworkDriver::Bridge if !network.parent.is_empty() => {
            Some("only macvlan and ipvlan sit on an interface".to_string())
        }
        NetworkDriver::Macvlan | NetworkDriver::Ipvlan if !interface_ok(&network.parent) => Some(
            "macvlan and ipvlan need the machine's interface they sit on, like eth0".to_string(),
        ),
        _ => None,
    }
}

/// Checked on the machine: the word, then the request.
pub fn refusal(
    request: &StorageCreateRequest,
    allowed: &[String],
    bind_roots: &[String],
) -> Option<String> {
    if !allowed.iter().any(|word| word == WORD) {
        return Some(format!("this machine doesn't allow \"{WORD}\""));
    }
    problem(&request.made, &Limits::new(allowed, bind_roots))
}

#[cfg(test)]
#[path = "storage_create_tests.rs"]
mod tests;
