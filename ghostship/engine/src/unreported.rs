//! Settings a Podman container has that the Docker-style inspect leaves out,
//! so a container made again from it would lose them: devices (rootless
//! Podman), sysctls, the log's driver and size, the capabilities a user other
//! than root has in hand, and open-file limits.
//!
//! They come from three places: the start command Podman kept, Podman's own
//! inspect, and Ghostship's own note of what it set itself (a container made
//! over the engine's interface has no start command).
//!
//! A start command is written by whoever made the container. It is untrusted
//! text: only the few options named here are read from it, and anything that
//! can't be read for certain is an error, never a guess.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, DeviceMapping, EndpointSettings, HostConfig, HostConfigLogConfig,
    ResourcesUlimits,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most words of a start command that are read.
const MAX_WORDS: usize = 2000;
/// The most of one setting.
const MAX_ITEMS: usize = 64;
/// The most containers the note keeps.
const MAX_NOTED: usize = 300;

// What follows lists the options of `podman run` and `podman create` whose
// setting a container made again gets (from the engine's inspect or from
// here), and those that set nothing on the container. Any other option is
// refused by name: a list of the ones that get lost could never be complete.

/// Options without a value.
const SWITCHES: [&str; 18] = [
    "--detach",
    "--disable-content-trust",
    "--env-host",
    "--help",
    "--init",
    "--interactive",
    "--no-healthcheck",
    "--oom-kill-disable",
    "--privileged",
    "--publish-all",
    "--quiet",
    "--read-only",
    "--replace",
    "--rm",
    "--rmi",
    "--sig-proxy",
    "--tls-verify",
    "--tty",
];
/// Options with a value.
const VALUES: [&str; 92] = [
    "--add-host",
    "--annotation",
    "--arch",
    "--attach",
    "--authfile",
    "--blkio-weight",
    "--cap-add",
    "--cap-drop",
    "--cidfile",
    "--cpu-period",
    "--cpu-quota",
    "--cpu-shares",
    "--cpus",
    "--cpuset-cpus",
    "--cpuset-mems",
    "--detach-keys",
    "--device",
    "--dns",
    "--dns-option",
    "--dns-opt",
    "--dns-search",
    "--domainname",
    "--entrypoint",
    "--env",
    "--env-file",
    "--expose",
    "--group-add",
    "--health-cmd",
    "--healthcheck-command",
    "--healthcheck-interval",
    "--healthcheck-retries",
    "--healthcheck-start-period",
    "--healthcheck-timeout",
    "--health-interval",
    "--health-retries",
    "--health-start-period",
    "--health-timeout",
    "--hostname",
    "--ipc",
    "--label",
    "--label-file",
    "--log-driver",
    "--log-level",
    "--log-opt",
    "--memory",
    "--memory-reservation",
    "--memory-swap",
    "--memory-swappiness",
    "--mount",
    "--name",
    "--oom-score-adj",
    "--net",
    "--network",
    "--network-alias",
    "--os",
    "--pid",
    "--pids-limit",
    "--platform",
    "--publish",
    "--pull",
    "--restart",
    "--retry",
    "--retry-delay",
    "--security-opt",
    "--shm-size",
    "--stop-signal",
    "--stop-timeout",
    "--sysctl",
    "--tmpfs",
    "--ulimit",
    "--user",
    "--userns",
    "--uts",
    "--variant",
    "--volume",
    "--volumes-from",
    "--workdir",
    "--cgroupns",
    "--tz",
    "--conmon-pidfile",
    "--decryption-key",
    "--env-merge",
    "--gpus",
    "--ip",
    "--ip6",
    "--mac-address",
    "--pidfile",
    "--preserve-fd",
    "--preserve-fds",
    // Judged where the container is looked at: a pod's member, and one that
    // requires others.
    "--pod",
    "--pod-id-file",
    "--requires",
];
/// Options kept only with these values (the engine's own when not given).
const ONLY: [(&str, &[&str]); 8] = [
    ("--cgroups", &["enabled", "no-conmon"]),
    ("--health-on-failure", &["none"]),
    ("--http-proxy", &["true"]),
    ("--umask", &["0022"]),
    ("--passwd", &["true"]),
    ("--read-only-tmpfs", &["true"]),
    ("--sdnotify", &["container", "ignore"]),
    ("--systemd", &["true"]),
];
/// Short options, and whether each takes a value.
const SHORT: [(char, &str, bool); 15] = [
    ('P', "--publish-all", false),
    ('a', "--attach", true),
    ('c', "--cpu-shares", true),
    ('d', "--detach", false),
    ('e', "--env", true),
    ('h', "--hostname", true),
    ('i', "--interactive", false),
    ('l', "--label", true),
    ('m', "--memory", true),
    ('p', "--publish", true),
    ('q', "--quiet", false),
    ('t', "--tty", false),
    ('u', "--user", true),
    ('v', "--volume", true),
    ('w', "--workdir", true),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub host: String,
    pub container: String,
    /// Some of `r`, `w`, `m`.
    pub mode: String,
}

/// A fixed address on one network; an empty part wasn't fixed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Address {
    pub ipv4: String,
    pub ipv6: String,
    pub mac: String,
}

impl Address {
    /// Takes one `ip=`, `ip6` or `mac=` value.
    fn set(&mut self, key: &str, value: &str) {
        let part = match key {
            "mac" => &mut self.mac,
            _ if value.contains(':') => &mut self.ipv6,
            _ => &mut self.ipv4,
        };
        *part = value.to_string();
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unreported {
    pub devices: Vec<Device>,
    pub sysctls: BTreeMap<String, String>,
    /// Empty: not said.
    pub log_driver: String,
    pub log_options: BTreeMap<String, String>,
    /// As `CAP_CHOWN`, or `ALL`.
    pub cap_add: BTreeSet<String>,
    /// By name (`nofile`): soft and hard limit.
    pub ulimits: BTreeMap<String, (i64, i64)>,
    /// By network; "" where the command names none: the only one.
    pub addresses: BTreeMap<String, Address>,
}

const UNREADABLE: &str =
    "the command it was started with can't be read for certain, so settings could be lost";

fn unreadable() -> String {
    UNREADABLE.to_string()
}

/// Options of the program itself (before `run`) that set nothing on the
/// container.
const GLOBAL: [&str; 16] = [
    "--cgroup-manager",
    "--config",
    "--conmon",
    "--db-backend",
    "--events-backend",
    "--log-level",
    "--network-cmd-path",
    "--network-config-dir",
    "--remote",
    "--root",
    "--runroot",
    "--storage-driver",
    "--syslog",
    "--tmpdir",
    "--transient-store",
    "--volumepath",
];

/// The parts a `-v` may end in, and the keys a `--mount` may have.
/// `U` hands the files to the container's user when it is first made: they
/// are its already, and the user stays.
const VOLUME_PARTS: [&str; 19] = [
    "U", "ro", "rw", "z", "Z", "bind", "rbind", "private", "rprivate", "shared", "rshared",
    "slave", "rslave", "dev", "nodev", "exec", "noexec", "suid", "nosuid",
];
const MOUNT_KEYS: [&str; 17] = [
    "U",
    "chown",
    "Z",
    "bind-propagation",
    "consistency",
    "destination",
    "dst",
    "readonly",
    "relabel",
    "ro",
    "rw",
    "source",
    "src",
    "target",
    "tmpfs-mode",
    "tmpfs-size",
    "z",
];

/// Whether this value of a listed option is one a container made again gets.
fn value_kept(option: &str, value: &str) -> bool {
    match option {
        // Aliases and fixed addresses are carried; a helper's own options
        // don't come along.
        "--net" | "--network" => {
            value.starts_with("container:")
                || value.split_once(':').is_none_or(|(_, options)| {
                    options.split(',').all(|option| {
                        ["alias=", "ip=", "ip6=", "mac="]
                            .iter()
                            .any(|known| option.starts_with(known))
                    })
                })
        }
        // An Update pulls for the machine's own platform.
        "--os" => value == "linux",
        "--arch" => value == own_arch(),
        "--variant" => own_variant(value),
        "--platform" => {
            let mut parts = value.split('/');
            let (first, second) = (parts.next().unwrap_or_default(), parts.next());
            match second {
                None => first == own_arch(),
                Some(arch) => {
                    first == "linux" && arch == own_arch() && parts.next().is_none_or(own_variant)
                }
            }
        }
        "--ipc" | "--pid" | "--userns" | "--uts" => !value.starts_with("ns:"),
        // The interface has no such setting: the new one gets its own.
        "--cgroupns" => value != "host" && !value.starts_with("ns:"),
        // No limit on swap, a check that is never timed and no name server:
        // the interface makes each of these something else.
        "--memory-swap" => value != "-1",
        "--health-interval" | "--healthcheck-interval" => {
            value.chars().any(|c| matches!(c, '1'..='9'))
        }
        "--dns" => value != "none",
        // Podman 5.4 takes an empty list for none given: the image's own
        // entrypoint would come back.
        "--entrypoint" => value != "[]",
        "--volume" => value
            .splitn(3, ':')
            .nth(2)
            .is_none_or(|parts| parts.split(',').all(|part| VOLUME_PARTS.contains(&part))),
        "--mount" => value.split(',').all(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            match key {
                "type" => ["bind", "tmpfs", "volume"].contains(&value),
                key => MOUNT_KEYS.contains(&key),
            }
        }),
        "--security-opt" => ["apparmor", "label", "no-new-privileges", "seccomp"]
            .contains(&value.split(['=', ':']).next().unwrap_or_default()),
        _ => true,
    }
}

/// The machine's processor as image platforms name it.
fn own_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        other => other,
    }
}

fn own_variant(value: &str) -> bool {
    match own_arch() {
        "arm64" => value == "v8",
        "arm" => value == "v7",
        _ => false,
    }
}

/// Whether `word` names one of the container's images.
fn is_image(word: &str, images: &[&str]) -> bool {
    let word = word.strip_prefix("docker://").unwrap_or(word);
    let digest = word.split_once('@').map(|(_, digest)| digest);
    images
        .iter()
        .filter(|image| !image.is_empty())
        .any(|image| {
            crate::images::plain_name(image) == crate::images::plain_name(word)
                // A short name the engine found on another registry.
                || image.ends_with(&format!("/{word}"))
                || image.ends_with(&format!("/{word}:latest"))
                || digest.is_some_and(|digest| image.ends_with(digest))
                || (word.len() >= 12
                    && image
                        .strip_prefix("sha256:")
                        .unwrap_or(image)
                        .starts_with(word))
        })
}

/// The options of a start command with their values, up to the image.
fn options(words: &[String], images: &[&str]) -> Result<Vec<(String, String)>, String> {
    // The program and its own options, then `run` or `create`.
    let mut at = words
        .iter()
        .take(12)
        .position(|word| word == "run" || word == "create")
        .ok_or_else(unreadable)?
        + 1;
    let not_kept = |option: &str| {
        let option: String = option.chars().take(40).collect();
        format!("it was started with {option}, which isn't known to be kept")
    };
    for word in words.iter().take(at - 1).skip(1) {
        let option = word.split('=').next().unwrap_or_default();
        if option.starts_with('-') && !GLOBAL.contains(&option) {
            return Err(not_kept(option));
        }
    }
    let mut found: Vec<(String, String)> = Vec::new();
    while let Some(word) = words.get(at) {
        at += 1;
        if word == "--" {
            let image = words.get(at).ok_or_else(unreadable)?;
            return is_image(image, images)
                .then_some(found)
                .ok_or_else(unreadable);
        }
        if word.starts_with("--") {
            let (option, inline) = match word.split_once('=') {
                Some((option, value)) => (option, Some(value.to_string())),
                None => (word.as_str(), None),
            };
            if SWITCHES.contains(&option) {
                continue;
            }
            let mut value = || match &inline {
                Some(value) => Ok(value.clone()),
                None => {
                    at += 1;
                    words.get(at - 1).cloned().ok_or_else(unreadable)
                }
            };
            if let Some((_, kept)) = ONLY.iter().find(|(name, _)| *name == option) {
                // Some of these are switches: alone they mean "true".
                let given = if kept.contains(&"true") {
                    inline.clone().unwrap_or_else(|| "true".to_string())
                } else {
                    value()?
                };
                if !kept.contains(&given.as_str()) {
                    return Err(not_kept(option));
                }
            } else if VALUES.contains(&option) {
                let value = value()?;
                if !value_kept(option, &value) {
                    return Err(not_kept(&format!("{option} set this way")));
                }
                found.push((option.to_string(), value));
            } else {
                return Err(not_kept(option));
            }
        } else if let Some(mut letters) = word.strip_prefix('-').filter(|rest| !rest.is_empty()) {
            while let Some(letter) = letters.chars().next() {
                letters = &letters[letter.len_utf8()..];
                let Some((_, option, takes)) = SHORT.iter().find(|(c, ..)| *c == letter) else {
                    return Err(not_kept(&format!("-{letter}")));
                };
                if !takes {
                    continue;
                }
                let value = if letters.is_empty() {
                    at += 1;
                    words.get(at - 1).cloned().ok_or_else(unreadable)?
                } else {
                    letters.strip_prefix('=').unwrap_or(letters).to_string()
                };
                if !value_kept(option, &value) {
                    return Err(not_kept(&format!("{option} set this way")));
                }
                found.push(((*option).to_string(), value));
                break;
            }
        } else {
            return is_image(word, images)
                .then_some(found)
                .ok_or_else(unreadable);
        }
    }
    Err(unreadable())
}

fn device(value: &str) -> Option<Device> {
    // A card given by name (`nvidia.com/gpu=all`): asked for by name again.
    if let Some(name) = cdi(value) {
        return Some(Device {
            host: name,
            container: String::new(),
            mode: String::new(),
        });
    }
    let mode_only = |part: &str| !part.is_empty() && part.chars().all(|c| "rwm".contains(c));
    let parts: Vec<&str> = value.split(':').collect();
    // "rwm" only where no mode was given: a narrower one stays narrower.
    let (host, container, mode) = match parts.as_slice() {
        [host] => (*host, *host, "rwm"),
        [host, mode] if mode_only(mode) => (*host, *host, *mode),
        [host, container] => (*host, *container, "rwm"),
        [host, container, mode] if mode_only(mode) => (*host, *container, *mode),
        _ => return None,
    };
    (host.starts_with('/') && container.starts_with('/')).then(|| Device {
        host: host.to_string(),
        container: container.to_string(),
        mode: mode.to_string(),
    })
}

/// A device's name in the CDI form, `vendor/kind=name`.
fn cdi(value: &str) -> Option<String> {
    let (kind, name) = value.split_once('=')?;
    let plain = |part: &str, also: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || also.contains(c))
    };
    let (vendor, class) = kind.split_once('/')?;
    (plain(vendor, "") && plain(class, "") && plain(name, ":")).then(|| value.to_string())
}

pub(crate) fn capability(value: &str) -> Option<String> {
    let upper = value.trim().to_ascii_uppercase();
    let plain = !upper.is_empty() && upper.chars().all(|c| c.is_ascii_uppercase() || c == '_');
    plain.then(|| {
        if upper == "ALL" || upper.starts_with("CAP_") {
            upper
        } else {
            ["CAP_", &upper].concat()
        }
    })
}

/// An open-file limit's name, the same however the engine writes it.
pub(crate) fn limit_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_prefix("rlimit_").unwrap_or(&lower).to_string()
}

impl Unreported {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether it has a device asked for by name (a graphics card).
    pub fn has_cards(&self) -> bool {
        self.devices
            .iter()
            .any(|device| device.container.is_empty())
    }

    /// What a container made from `host` has that no inspect may say again.
    pub fn set_on(host: Option<&HostConfig>) -> Self {
        let mut found = Self::default();
        let Some(host) = host else { return found };
        for request in host.device_requests.iter().flatten() {
            if request.driver.as_deref() != Some("cdi") {
                continue;
            }
            for name in request.device_ids.iter().flatten() {
                found.devices.extend(cdi(name).map(|host| Device {
                    host,
                    container: String::new(),
                    mode: String::new(),
                }));
            }
        }
        for device in host.devices.iter().flatten() {
            if let (Some(on_host), Some(inside)) = (&device.path_on_host, &device.path_in_container)
            {
                let mode = device.cgroup_permissions.clone();
                found.devices.push(Device {
                    host: on_host.clone(),
                    container: inside.clone(),
                    mode: mode
                        .filter(|m| !m.is_empty())
                        .unwrap_or_else(|| "rwm".to_string()),
                });
            }
        }
        found.sysctls = host
            .sysctls
            .clone()
            .unwrap_or_default()
            .into_iter()
            .collect();
        found
    }

    fn too_much(&self) -> bool {
        [
            self.devices.len(),
            self.sysctls.len(),
            self.log_options.len(),
            self.cap_add.len(),
            self.ulimits.len(),
            self.addresses.len(),
        ]
        .iter()
        .any(|count| *count > MAX_ITEMS)
    }

    /// One option of a start command with its value.
    fn read_one(&mut self, option: &str, value: &str) -> Result<(), String> {
        match option {
            "--device" => self.devices.push(
                device(value)
                    .ok_or_else(|| "a device it was given can't be asked for again".to_string())?,
            ),
            "--gpus" => self.devices.push(
                device(&["nvidia.com/gpu=", value].concat())
                    .ok_or_else(|| "a device it was given can't be asked for again".to_string())?,
            ),
            "--ip" | "--ip6" => self.address("").set("ip", value),
            "--mac-address" => self.address("").set("mac", value),
            "--net" | "--network" if !value.starts_with("container:") => {
                if let Some((network, options)) = value.split_once(':') {
                    // "bridge" is the engine's own network under another name.
                    let network = if network == "bridge" { "" } else { network };
                    for (key, value) in options.split(',').filter_map(|one| one.split_once('=')) {
                        if matches!(key, "ip" | "ip6" | "mac") {
                            self.address(network).set(key, value);
                        }
                    }
                }
            }
            "--sysctl" => {
                for one in value.split(',') {
                    let (name, value) = one.split_once('=').ok_or_else(unreadable)?;
                    self.sysctls.insert(name.to_string(), value.to_string());
                }
            }
            "--log-driver" => self.log_driver = value.to_string(),
            "--log-opt" => {
                let (name, value) = value.split_once('=').ok_or_else(unreadable)?;
                self.log_options.insert(name.to_string(), value.to_string());
            }
            "--cap-add" => {
                for one in value.split(',') {
                    self.cap_add.insert(capability(one).ok_or_else(unreadable)?);
                }
            }
            "--ulimit" if value == "host" => {}
            "--ulimit" => {
                let (name, limits) = value.split_once('=').ok_or_else(unreadable)?;
                let (soft, hard) = limits.split_once(':').unwrap_or((limits, limits));
                let number = |text: &str| text.parse::<i64>().map_err(|_| unreadable());
                self.ulimits
                    .insert(limit_name(name), (number(soft)?, number(hard)?));
            }
            _ => {}
        }
        Ok(())
    }

    fn address(&mut self, network: &str) -> &mut Address {
        self.addresses.entry(network.to_string()).or_default()
    }

    /// What a start command says. `images`: the names the container's image
    /// goes by.
    pub fn from_command(words: &[String], images: &[&str]) -> Result<Self, String> {
        let mut found = Self::default();
        if words.is_empty() {
            return Ok(found);
        }
        if words.len() > MAX_WORDS {
            return Err(unreadable());
        }
        let mut networks = Vec::new();
        for (option, value) in options(words, images)? {
            found.read_one(&option, &value)?;
            if found.too_much() {
                return Err(unreadable());
            }
            if matches!(option.as_str(), "--net" | "--network") {
                networks.push(value.split(':').next().unwrap_or_default().to_string());
            }
        }
        // `--network web --ip …`: the address is that network's. "bridge" is
        // the engine's own network under another name.
        if let [only] = networks.as_slice()
            && only != "bridge"
            && let Some(bare) = found.addresses.remove("")
        {
            found.addresses.insert(only.clone(), bare);
        }
        Ok(found)
    }

    /// What Podman's own inspect adds: the log's driver and size, the limits,
    /// and what a user other than root has in hand.
    pub fn from_inspect(inspect: &Value) -> Self {
        let mut found = Self::default();
        let host = &inspect["HostConfig"];
        if let Some(driver) = host["LogConfig"]["Type"].as_str() {
            found.log_driver = driver.to_string();
        }
        if let Some(tag) = host["LogConfig"]["Tag"].as_str().filter(|t| !t.is_empty()) {
            found.log_options.insert("tag".to_string(), tag.to_string());
        }
        // The engine's own place for the log holds the container's id: any
        // other was asked for.
        let id = inspect["Id"].as_str().unwrap_or_default();
        if let Some(path) = host["LogConfig"]["Path"]
            .as_str()
            .filter(|path| !path.is_empty() && !id.is_empty() && !path.contains(id))
        {
            found
                .log_options
                .insert("path".to_string(), path.to_string());
        }
        // "-1B" and "0B": no limit.
        if let Some(size) = host["LogConfig"]["Size"].as_str()
            && size.starts_with(|c: char| c.is_ascii_digit() && c != '0')
        {
            found
                .log_options
                .insert("max-size".to_string(), size.to_ascii_lowercase());
        }
        for limit in host["Ulimits"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_ITEMS)
        {
            if let (Some(name), Some(soft), Some(hard)) = (
                limit["Name"].as_str(),
                limit["Soft"].as_i64(),
                limit["Hard"].as_i64(),
            ) {
                found.ulimits.insert(limit_name(name), (soft, hard));
            }
        }
        let user = inspect["Config"]["User"].as_str().unwrap_or_default();
        let user = user.split(':').next().unwrap_or_default();
        if !matches!(user, "" | "0" | "root") {
            found.cap_add = inspect["EffectiveCaps"]
                .as_array()
                .into_iter()
                .flatten()
                .take(MAX_ITEMS)
                .filter_map(|cap| cap.as_str().and_then(capability))
                .collect();
        }
        found
    }

    /// Everything known of one container: its start command where it has one,
    /// else `noted`, over what Podman's own inspect says.
    pub fn of_inspect(inspect: &Value, noted: Option<&Self>) -> Result<Self, String> {
        if let Some(other) = inspect["OCIRuntime"]
            .as_str()
            .filter(|runtime| !matches!(*runtime, "" | "crun" | "runc"))
        {
            let other: String = other.chars().take(40).collect();
            return Err(format!(
                "it runs under {other}, which isn't known to be kept"
            ));
        }
        let mut found = Self::from_inspect(inspect);
        let said = Self::said(inspect, noted)?;
        found.devices = said.devices;
        found.sysctls = said.sysctls;
        if !said.log_driver.is_empty() {
            found.log_driver = said.log_driver;
        }
        found.log_options.extend(said.log_options);
        found.cap_add.extend(said.cap_add);
        // What Podman says the container has wins over what was asked for:
        // rootless Podman lowers some.
        for (name, limit) in said.ulimits {
            found.ulimits.entry(name).or_insert(limit);
        }
        Ok(found)
    }

    /// What somebody set on this container: its start command where it has
    /// one, else `noted`.
    pub fn said(inspect: &Value, noted: Option<&Self>) -> Result<Self, String> {
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|one| one.as_str().map(str::to_string))
                .collect()
        };
        let words = strings(&inspect["Config"]["CreateCommand"]);
        if words.is_empty() {
            let mut kept = noted.cloned().unwrap_or_default();
            kept.addresses_as_they_are(inspect);
            return Ok(kept);
        }
        let images: Vec<&str> = [
            &inspect["ImageName"],
            &inspect["Config"]["Image"],
            &inspect["Image"],
            &inspect["ImageDigest"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .collect();
        let mut said = Self::from_command(&words, &images)?;
        said.addresses_as_they_are(inspect);
        Ok(said)
    }

    /// An address fixed again after the start (a network left and joined) is
    /// the one the running container has now.
    fn addresses_as_they_are(&mut self, inspect: &Value) {
        let Some(networks) = inspect["NetworkSettings"]["Networks"].as_object() else {
            return;
        };
        for (name, address) in &mut self.addresses {
            let now = if name.is_empty() && networks.len() == 1 {
                networks.values().next()
            } else {
                networks.get(name)
            };
            let Some(now) = now else { continue };
            for (part, key) in [
                (&mut address.ipv4, "IPAddress"),
                (&mut address.ipv6, "GlobalIPv6Address"),
                (&mut address.mac, "MacAddress"),
            ] {
                if let Some(has) = now[key].as_str().filter(|has| !has.is_empty())
                    && !part.is_empty()
                {
                    *part = has.to_string();
                }
            }
        }
    }

    /// Sets the fixed addresses on the networks the new container joins:
    /// the first is in `body`, the rest are joined `later`. `moved`: a person
    /// changed its networks. Answers with those set, under their network: an
    /// address of a network it left isn't kept for another day.
    pub fn lay_addresses(
        &self,
        body: &mut ContainerCreateBody,
        later: &mut [(String, EndpointSettings)],
        moved: bool,
    ) -> BTreeMap<String, Address> {
        let mut laid = BTreeMap::new();
        if self.addresses.is_empty() {
            return laid;
        }
        let mut joined: Vec<(&String, &mut EndpointSettings)> = body
            .networking_config
            .iter_mut()
            .flat_map(|config| config.endpoints_config.iter_mut().flatten())
            .chain(
                later
                    .iter_mut()
                    .map(|(network, endpoint)| (&*network, endpoint)),
            )
            .collect();
        let only = joined.len() == 1;
        for (network, endpoint) in &mut joined {
            let Some(fixed) = self
                .addresses
                .get(network.as_str())
                // Unnamed: it was given on the default network, or on the
                // only one it was on.
                .or_else(|| {
                    self.addresses
                        .get("")
                        .filter(|_| network.as_str() == "podman" || (only && !moved))
                })
            else {
                continue;
            };
            let part = |part: &String| (!part.is_empty()).then(|| part.clone());
            if !fixed.ipv4.is_empty() || !fixed.ipv6.is_empty() {
                let ipam = endpoint.ipam_config.get_or_insert_default();
                ipam.ipv4_address = part(&fixed.ipv4).or_else(|| ipam.ipv4_address.take());
                ipam.ipv6_address = part(&fixed.ipv6).or_else(|| ipam.ipv6_address.take());
            }
            if !fixed.mac.is_empty() {
                endpoint.mac_address = Some(fixed.mac.clone());
            }
            laid.insert((*network).clone(), fixed.clone());
        }
        laid
    }

    /// Sets them in what a container is made from. A device the engine lists
    /// without a mode gets the one known, or "rwm": Podman won't take it back
    /// without.
    pub fn lay_on(&self, host: &mut HostConfig) {
        let mut devices = host.devices.take().unwrap_or_default();
        let names: Vec<String> = self
            .devices
            .iter()
            .filter(|known| known.container.is_empty())
            .map(|known| known.host.clone())
            .collect();
        if !names.is_empty() {
            // Those listed include what the named cards brought along: only
            // the ones asked for are asked for again.
            devices.clear();
            host.device_requests = Some(vec![bollard::models::DeviceRequest {
                driver: Some("cdi".to_string()),
                device_ids: Some(names),
                ..Default::default()
            }]);
        }
        for known in self
            .devices
            .iter()
            .filter(|known| !known.container.is_empty())
        {
            // A folder of devices is listed back one by one: asked for as
            // the folder again.
            let below = [known.container.trim_end_matches('/'), "/"].concat();
            devices.retain(|one| {
                !one.path_in_container
                    .as_deref()
                    .is_some_and(|path| path.starts_with(&below))
            });
            let there = devices
                .iter_mut()
                .find(|d| d.path_in_container.as_deref() == Some(known.container.as_str()));
            let mapping = DeviceMapping {
                path_on_host: Some(known.host.clone()),
                path_in_container: Some(known.container.clone()),
                cgroup_permissions: Some(known.mode.clone()),
            };
            match there {
                Some(there) => *there = mapping,
                None => devices.push(mapping),
            }
        }
        for one in &mut devices {
            if one.cgroup_permissions.as_deref().is_none_or(str::is_empty) {
                one.cgroup_permissions = Some("rwm".to_string());
            }
        }
        host.devices = (!devices.is_empty()).then_some(devices);
        if !self.sysctls.is_empty() {
            let mut sysctls = host.sysctls.take().unwrap_or_default();
            sysctls.extend(self.sysctls.clone());
            host.sysctls = Some(sysctls);
        }
        if !self.log_driver.is_empty() {
            let options: HashMap<String, String> = self.log_options.clone().into_iter().collect();
            host.log_config = Some(HostConfigLogConfig {
                typ: Some(self.log_driver.clone()),
                config: (!options.is_empty()).then_some(options),
            });
        }
        if !self.cap_add.is_empty() {
            let mut caps: BTreeSet<String> = host
                .cap_add
                .iter()
                .flatten()
                .filter_map(|cap| capability(cap))
                .collect();
            caps.extend(self.cap_add.clone());
            host.cap_add = Some(caps.into_iter().collect());
        }
        if !self.ulimits.is_empty() {
            let mut limits: Vec<ResourcesUlimits> = host
                .ulimits
                .take()
                .unwrap_or_default()
                .into_iter()
                .filter(|one| {
                    one.name
                        .as_deref()
                        .is_none_or(|name| !self.ulimits.contains_key(&limit_name(name)))
                })
                .collect();
            limits.extend(
                self.ulimits
                    .iter()
                    .map(|(name, (soft, hard))| ResourcesUlimits {
                        name: Some(name.clone()),
                        soft: Some(*soft),
                        hard: Some(*hard),
                    }),
            );
            host.ulimits = Some(limits);
        }
    }
}

/// Whether nothing says what was set on this container: it has no start
/// command (it was made over the engine's interface) and Ghostship has no note
/// of it.
pub fn untold(inspect: &Value, noted: Option<&Unreported>) -> bool {
    noted.is_none()
        && inspect["Config"]["CreateCommand"]
            .as_array()
            .is_none_or(Vec::is_empty)
}

/// Ghostship's note of what it set on containers it made, by container id:
/// only what no inspect reports.
type Notes = BTreeMap<String, Unreported>;

fn note_path(data: &Path) -> PathBuf {
    data.join("kept-settings.json")
}

fn notes(data: &Path) -> Result<Notes, String> {
    match std::fs::read(note_path(data)) {
        Ok(text) => serde_json::from_slice(&text)
            .map_err(|_| "Ghostship's note of container settings can't be read".to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Notes::new()),
        Err(error) => Err(format!(
            "Ghostship's note of container settings can't be read ({error})"
        )),
    }
}

/// What the note says of the container with this id.
pub fn noted(data: &Path, id: &str) -> Result<Option<Unreported>, String> {
    Ok(notes(data)?.remove(id))
}

/// One writer of the note at a time.
static NOTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Notes what was just set on the container `id` that no inspect will say
/// again (devices and sysctls), and drops containers that are gone. Noted
/// where nothing was set too: that much is then known.
pub async fn remember(
    docker: &Docker,
    data: &Path,
    id: &str,
    set: &Unreported,
) -> Result<(), String> {
    let _one = NOTING.lock().await;
    let kept = Unreported {
        devices: set.devices.clone(),
        sysctls: set.sysctls.clone(),
        ulimits: set.ulimits.clone(),
        addresses: set.addresses.clone(),
        ..Unreported::default()
    };
    let kept_is_empty = kept.is_empty();
    // Never written over: what an unreadable one holds may still be read.
    let mut all = notes(data)?;
    for known in all.keys().cloned().collect::<Vec<_>>() {
        if matches!(
            docker.inspect_container(&known, None).await,
            Err(bollard::errors::Error::DockerResponseServerError {
                status_code: 404,
                ..
            })
        ) {
            all.remove(&known);
        }
    }
    if all.len() < MAX_NOTED {
        all.insert(id.to_string(), kept);
    } else if !kept_is_empty {
        return Err("Ghostship's note of container settings is full".to_string());
    }
    let saved = serde_json::to_vec(&all)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::files::write_private(&note_path(data), &bytes));
    match saved {
        // Nothing to keep: a failed tidy-up loses nothing.
        Err(error) if !kept_is_empty => Err(format!(
            "Ghostship's note of container settings couldn't be saved ({error})"
        )),
        _ => Ok(()),
    }
}

/// Everything known of the container `id` on Podman, from its own inspect and
/// the note. Fails where Podman can't be asked or something can't be read.
pub async fn of(socket: &str, data: &Path, id: &str) -> Result<Unreported, String> {
    let path = ["containers/", id, "/json"].concat();
    let answer = crate::libpod::get(Path::new(socket), &path).await?;
    let inspect: Value = serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
    Unreported::of_inspect(&inspect, noted(data, id)?.as_ref())
}

#[cfg(test)]
#[path = "unreported_tests.rs"]
mod tests;
