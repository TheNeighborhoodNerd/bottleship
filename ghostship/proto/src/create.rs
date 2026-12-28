//! Making a container (C5 Task 4): one spec from Bottleship's form, made
//! by the engine (Docker, or Podman without a quadlet folder) or written as
//! a `.container` file through Stacks (decision 3). Duplicate and Edit
//! start from a container's settings; a hidden environment value is
//! "kept" (copied by Ghostship from that container), never sent.

use serde::{Deserialize, Serialize};

use crate::podman::{PodPort, pod_name_ok};
use crate::stacks::powers::{Limits, bind_ok, image_ok, network_value_ok};

#[path = "create_parse.rs"]
mod parse;
pub use parse::{
    parse_binds, parse_cpus, parse_env, parse_labels, parse_list, parse_memory, parse_ports,
    shell_words, split_command,
};

pub const FEATURE_CREATE: &str = "container_create";
/// The allow word; more power also needs the machine-only `stack_powers`.
pub const WORD: &str = "create";
/// Ghostship publishes each port on the address the request names.
pub const FEATURE_PORT_ADDRESSES: &str = "port_addresses";
/// A container made from another one's form (Edit, Duplicate) keeps the
/// settings the form doesn't show. Bottleship saves neither without it.
pub const FEATURE_EDIT_KEEPS: &str = "edit_by_item";
pub const MAX_ITEMS: usize = 64;
pub const MAX_TEXT: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bind {
    /// A named volume, or an absolute folder of the machine.
    pub source: String,
    pub target: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvSetting {
    pub name: String,
    /// `None`: keep the value of the container this one starts from.
    pub value: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerSpec {
    pub name: String,
    pub image: String,
    /// Arguments, split like a shell would (quotes kept together).
    pub command: Vec<String>,
    pub entrypoint: Vec<String>,
    pub ports: Vec<PodPort>,
    pub binds: Vec<Bind>,
    pub env: Vec<EnvSetting>,
    pub labels: Vec<(String, String)>,
    /// One of [`crate::RESTART_POLICIES`], or empty for "no".
    pub restart_policy: String,
    pub networks: Vec<String>,
    pub hostname: String,
    /// Bytes; 0 for no limit.
    pub memory: u64,
    /// Billionths of a CPU; 0 for no limit.
    pub nano_cpus: u64,
    pub devices: Vec<String>,
    pub cap_add: Vec<String>,
    pub privileged: bool,
    /// The Podman pod it joins.
    pub pod: Option<String>,
    /// Download the image again before making it.
    pub pull: bool,
}

/// What Bottleship asks: make `spec`. `from`: the container Duplicate or
/// Edit started from (kept values come from it). `replace`: Edit, which
/// makes it again in `from`'s place (stop, set aside, make, start, remove
/// the old one; the old one is put back if the new one fails).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRequest {
    pub id: u64,
    pub at: i64,
    pub spec: ContainerSpec,
    pub from: Option<String>,
    pub replace: bool,
    pub start: bool,
    /// With `replace`: the form's settings the person changed, by the form's
    /// names. Only these are laid over the container. Sent to a Ghostship that
    /// lists [`FEATURE_EDIT_KEEPS`], which edits nothing without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Vec<String>>,
    /// With `changed`: what the person took away. `spec`'s variables, labels,
    /// ports and folders are then only those added or changed; everything
    /// else stays as the container has it.
    #[serde(default, skip_serializing_if = "Removed::is_empty")]
    pub removed: Removed,
}

/// What an Edit takes away, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Removed {
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub ports: Vec<PodPort>,
    #[serde(default)]
    pub binds: Vec<Bind>,
}

impl Removed {
    pub fn is_empty(&self) -> bool {
        self.env.is_empty()
            && self.labels.is_empty()
            && self.ports.is_empty()
            && self.binds.is_empty()
    }

    /// Why this is too much for one Edit, or `None`.
    pub fn refusal(&self) -> Option<String> {
        (self.env.len() > MAX_ITEMS
            || self.labels.len() > MAX_ITEMS
            || self.binds.len() > MAX_ITEMS
            || self.ports.len() > MAX_ITEMS)
            .then(|| "too much is taken away at once: do it in two edits".to_string())
    }
}

/// Make a container again from its own settings (Recreate), after
/// downloading its image again when `pull`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecreateRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
    pub pull: bool,
}

/// Why `spec` can't be made at all (whatever the machine allows), or
/// `None`.
pub fn spec_problem(spec: &ContainerSpec) -> Option<String> {
    if !pod_name_ok(&spec.name) {
        return Some(
            "a container's name starts with a letter or digit, then letters, digits, _ . or -"
                .to_string(),
        );
    }
    if !image_ok(&spec.image) {
        return Some("that isn't an image from a registry".to_string());
    }
    if !spec.restart_policy.is_empty()
        && !crate::RESTART_POLICIES.contains(&spec.restart_policy.as_str())
    {
        return Some("that isn't a restart policy".to_string());
    }
    // The machine's own network is a power for the review, not a mistake.
    if spec
        .networks
        .iter()
        .any(|network| network != "host" && !network_value_ok(network))
    {
        return Some("that isn't a network".to_string());
    }
    if spec.pod.as_deref().is_some_and(|pod| !pod_name_ok(pod)) {
        return Some("that isn't a pod".to_string());
    }
    if !spec.hostname.is_empty() && !pod_name_ok(&spec.hostname) {
        return Some("that isn't a host name".to_string());
    }
    let mut texts = spec
        .command
        .iter()
        .chain(&spec.entrypoint)
        .chain(spec.env.iter().filter_map(|setting| setting.value.as_ref()))
        .chain(spec.labels.iter().map(|(_, value)| value));
    if texts.any(|text| text.len() > MAX_TEXT || text.contains('\0')) {
        return Some("a value is too long".to_string());
    }
    // It goes into the engine's request and into a line of a .container file.
    if spec
        .ports
        .iter()
        .filter_map(|port| port.host_ip.as_deref())
        .any(|ip| !ip.is_empty() && ip.parse::<std::net::IpAddr>().is_err())
    {
        return Some("that isn't an address".to_string());
    }
    None
}

/// What in `spec` gives the container power over the machine, in words for
/// the review: privileged, devices, extra capabilities, the machine's own
/// network or process space, folders outside the machine's bind roots.
pub fn more_power(spec: &ContainerSpec, limits: &Limits) -> Vec<String> {
    let mut found = Vec::new();
    if spec.privileged {
        found.push("privileged".to_string());
    }
    found.extend(spec.devices.iter().map(|device| format!("device {device}")));
    found.extend(spec.cap_add.iter().map(|cap| format!("capability {cap}")));
    if spec.networks.iter().any(|network| network == "host") {
        found.push("the machine's own network".to_string());
    }
    for bind in &spec.binds {
        let folder = bind.source.starts_with('/');
        let plain = Limits {
            powers: false,
            ..limits.clone()
        };
        if folder && !bind_ok(&bind.source, &plain) {
            found.push(format!("the machine's folder {}", bind.source));
        }
    }
    found
}

/// Why the machine refuses `spec`, or `None`: `create`, and `stack_powers`
/// for [`more_power`]; a named volume's name must be plain.
pub fn refusal(spec: &ContainerSpec, allowed: &[String], bind_roots: &[String]) -> Option<String> {
    if let Some(why) = shape_refusal(spec, allowed) {
        return Some(why);
    }
    let limits = Limits::new(allowed, bind_roots);
    let power = more_power(spec, &limits);
    if !limits.powers && !power.is_empty() {
        return Some(format!(
            "this needs \"stack_powers\" on the machine: {}",
            power.join(", ")
        ));
    }
    None
}

/// What refuses `spec` whatever it asks for: no `create`, a bad shape or a
/// volume name that isn't plain. An Edit is judged on powers and folders by
/// Ghostship, on the finished container: what it already has isn't asked for
/// again.
pub fn shape_refusal(spec: &ContainerSpec, allowed: &[String]) -> Option<String> {
    if !allowed.iter().any(|word| word == WORD) {
        return Some(format!("this machine doesn't allow \"{WORD}\""));
    }
    if let Some(problem) = spec_problem(spec) {
        return Some(problem);
    }
    if spec
        .binds
        .iter()
        .any(|bind| !bind.source.starts_with('/') && !pod_name_ok(&bind.source))
    {
        return Some(
            "a volume's name starts with a letter or digit, then letters, digits, _ . or -"
                .to_string(),
        );
    }
    None
}

fn quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+".contains(c))
    {
        word.to_string()
    } else {
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// `spec` as a quadlet `.container` file, for Stacks to review and write.
/// Kept values can't be written into a file Bottleship never saw: they
/// are left as a comment to fill in.
pub fn quadlet_text(spec: &ContainerSpec) -> String {
    let mut text = String::from("[Container]\n");
    let mut line = |key: &str, value: &str| {
        text.push_str(key);
        text.push('=');
        text.push_str(value);
        text.push('\n');
    };
    line("ContainerName", &spec.name);
    line("Image", &spec.image);
    if !spec.entrypoint.is_empty() {
        line("Entrypoint", &spec.entrypoint.join(" "));
    }
    if !spec.command.is_empty() {
        let words: Vec<String> = spec.command.iter().map(|word| quote(word)).collect();
        line("Exec", &words.join(" "));
    }
    for port in &spec.ports {
        let address = match port.host_ip.as_deref() {
            None | Some("") => String::new(),
            Some(ip) if ip.contains(':') => format!("[{ip}]:"),
            Some(ip) => format!("{ip}:"),
        };
        line(
            "PublishPort",
            &format!(
                "{address}{}:{}/{}",
                port.host_port, port.container_port, port.protocol
            ),
        );
    }
    for bind in &spec.binds {
        let ro = if bind.read_only { ":ro" } else { "" };
        line("Volume", &format!("{}:{}{ro}", bind.source, bind.target));
    }
    for setting in &spec.env {
        match &setting.value {
            Some(value) => line("Environment", &quote(&format!("{}={value}", setting.name))),
            None => line(
                "# Environment",
                &format!("{}=(fill in: hidden on the page)", setting.name),
            ),
        }
    }
    for (key, value) in &spec.labels {
        line("Label", &quote(&format!("{key}={value}")));
    }
    for network in &spec.networks {
        line("Network", network);
    }
    if let Some(pod) = &spec.pod {
        line("Pod", &format!("{pod}.pod"));
    }
    if !spec.hostname.is_empty() {
        line("HostName", &spec.hostname);
    }
    for cap in &spec.cap_add {
        line("AddCapability", cap);
    }
    for device in &spec.devices {
        line("AddDevice", device);
    }
    let mut args = Vec::new();
    if spec.memory > 0 {
        args.push(format!("--memory={}", spec.memory));
    }
    if spec.nano_cpus > 0 {
        #[allow(clippy::cast_precision_loss)]
        let cpus = spec.nano_cpus as f64 / 1e9;
        args.push(format!("--cpus={cpus}"));
    }
    if spec.privileged {
        args.push("--privileged".to_string());
    }
    if !args.is_empty() {
        line("PodmanArgs", &args.join(" "));
    }
    if spec.pull {
        line("Pull", "newer");
    }
    let restart = match spec.restart_policy.as_str() {
        "always" | "unless-stopped" => Some("always"),
        "on-failure" => Some("on-failure"),
        _ => None,
    };
    if let Some(restart) = restart {
        text.push_str("\n[Service]\nRestart=");
        text.push_str(restart);
        text.push('\n');
    }
    text.push_str("\n[Install]\nWantedBy=default.target\n");
    text
}

/// Podman runs a plain container with "always" again after a reboot only
/// when its `podman-restart` service is on: the form says so.
pub fn restart_needs_podman_restart(spec: &ContainerSpec, podman: bool) -> bool {
    podman && matches!(spec.restart_policy.as_str(), "always" | "unless-stopped")
}

#[cfg(test)]
#[path = "create_tests.rs"]
mod tests;
