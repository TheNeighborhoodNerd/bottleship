//! Powers over the host (security review, 2026-12-13): what a stack's files
//! may ask of the machine. Refused unless the machine's own
//! `GHOSTSHIP_ALLOW` has the host-only word [`ALLOW_STACK_POWERS`], which
//! Bottleship can never give: a privileged container, extra capabilities,
//! devices, the host's network, process or IPC namespaces, SELinux,
//! seccomp or AppArmor turned off, running as root by name, a folder of the
//! machine outside the stack's own folder and the owner's bind roots, an
//! engine socket, and the same in a `.kube` file's YAML. YAML anchors,
//! aliases, tags and merge keys are refused (they can hide a key), and so is
//! `${...}` in a compose key that decides any of the above: those two stay
//! refused even with `stack_powers`, so the review always shows what runs.
//!
//! Without `stack_powers` the keys are allow-lists, not deny-lists: a key
//! this module hasn't vetted is refused (so are keys a later Podman or
//! Compose adds), and the vetted ones have their values checked.
//!
//! A quadlet stack never mounts its own folder or anything in it (Podman
//! reads quadlet files in subfolders too, so a container could write a unit
//! there); a compose stack may mount a subfolder, never the folder itself
//! or its files. Ghostship also runs these checks on the files on disk
//! before every deploy, start, restart and undo, and refuses a mount
//! through a symbolic link.
//!
//! Ghostship enforces these on the files as they will be on disk;
//! Bottleship runs the same code to preview an edit.

use yaml_rust2::parser::{Event, EventReceiver, Parser};
use yaml_rust2::{Yaml, YamlLoader};

/// The host-only allow word for stacks with powers over the host. With it,
/// a stack can do anything root can on the machine.
pub const ALLOW_STACK_POWERS: &str = "stack_powers";
/// The most bind roots a machine names (`GHOSTSHIP_STACK_BIND_ROOTS`).
pub const MAX_BIND_ROOTS: usize = 8;

/// Writing stacks gives Bottleship's admins root on the machine (the same
/// as Portainer): for now it needs `stack_powers` as well as `stack_write`.
/// The checks without powers still run, for the review's warnings, and are
/// hardened further before writing can go without powers. One thing to add
/// then: compose makes a volume `<stack>_<volume>`, a name that must be
/// compared with the volumes Ghostship remembers for protected containers
/// when the stack is run (2026-12-24).
pub fn writes_stacks(allowed: &[String]) -> bool {
    allowed.iter().any(|word| word == "stack_write")
        && allowed.iter().any(|word| word == ALLOW_STACK_POWERS)
}

/// What Ghostship says when a write or a change is refused for that.
pub const WRITE_NEEDS_POWERS: &str = "this machine doesn't let Bottleship write stacks: that needs both \"stack_write\" and \"stack_powers\" in GHOSTSHIP_ALLOW, because writing stacks gives Bottleship's admins root on this machine";

/// What a machine allows a stack's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    /// `stack_powers`: the power checks are off (anchors, aliases, tags,
    /// merge keys and `${...}` in deciding keys are still refused).
    pub powers: bool,
    /// Folders of the machine a stack may mount, besides its own folder
    /// (normalised, absolute).
    pub bind_roots: Vec<String>,
    /// The stack's name, when the check knows it: a named volume outside
    /// the stack's own `.volume` files must start with it (volume names
    /// are the machine's, not the stack's). Empty: none is allowed.
    pub stack: String,
}

impl Limits {
    /// The same limits for the stack named `stack`.
    #[must_use]
    pub fn for_stack(mut self, stack: &str) -> Self {
        self.stack = stack.to_string();
        self
    }

    /// Whether a machine-wide name (a named volume) is this stack's:
    /// `<stack>`, `<stack>-…` or `<stack>_…`.
    pub fn owns_name(&self, name: &str) -> bool {
        !self.stack.is_empty()
            && (name == self.stack
                || name
                    .strip_prefix(self.stack.as_str())
                    .is_some_and(|rest| rest.starts_with(['-', '_'])))
    }

    pub fn new(allowed: &[String], bind_roots: &[String]) -> Self {
        Self {
            powers: allowed.iter().any(|word| word == ALLOW_STACK_POWERS),
            bind_roots: bind_roots
                .iter()
                .filter_map(|root| normalise(root))
                .filter(|root| root.starts_with('/') && bind_root_ok(root))
                .take(MAX_BIND_ROOTS)
                .collect(),
            stack: String::new(),
        }
    }
}

/// A power a file asks for: the words shown, as `key` or `key=value`.
pub type Power = String;

/// Folders that are never a bind root: the system's own, the engines'
/// data and sockets.
const NEVER_ROOTS: [&str; 17] = [
    "/etc",
    "/usr",
    "/boot",
    "/proc",
    "/sys",
    "/dev",
    "/run",
    "/var/run",
    "/root",
    "/home",
    "/var",
    "/opt",
    "/var/lib",
    "/var/lib/docker",
    "/var/lib/containers",
    "/bin",
    "/sbin",
];

/// Whether a folder may be a bind root: absolute, normalised, not `/`, not
/// one of the system's folders or inside one (but a folder inside `/home/someone`
/// or `/var/lib/x` is fine, other than the engines' own).
pub fn bind_root_ok(root: &str) -> bool {
    if normalise(root).as_deref() != Some(root) || !root.starts_with('/') || root == "/" {
        return false;
    }
    let inside = |top: &str| root == top || root.starts_with(&format!("{top}/"));
    if [
        "/var/lib/docker",
        "/var/lib/containers",
        "/run",
        "/var/run",
        "/proc",
        "/sys",
        "/dev",
        "/etc",
        "/usr",
        "/boot",
        "/root",
        "/bin",
        "/sbin",
        "/lib",
        "/lib32",
        "/lib64",
        "/libx32",
    ]
    .iter()
    .any(|top| inside(top))
    {
        return false;
    }
    // Hidden folders (`~/.config` holds the quadlet folders, `~/.local`
    // Podman's storage) and systemd's folders are never roots.
    if root
        .split('/')
        .any(|part| part.starts_with('.') || part == "systemd")
    {
        return false;
    }
    if NEVER_ROOTS.contains(&root) {
        return false;
    }
    // `/home/<user>` itself holds the account's keys: only folders in it.
    !root
        .strip_prefix("/home/")
        .is_some_and(|rest| !rest.contains('/'))
}

/// A path made plain: `.` and empty parts dropped, `..` taking one part
/// off. `None` when a relative path climbs out of its folder or the path
/// has something a shell or systemd would read (`%`, `$`, `~`).
pub fn normalise(path: &str) -> Option<String> {
    if path.is_empty() || path.contains(['%', '$', '\\']) || path.starts_with('~') {
        return None;
    }
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                // An absolute path can't climb above `/`; a relative one
                // can't climb out of the stack's folder.
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    let joined = parts.join("/");
    Some(if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    })
}

/// Whether a stack may mount this folder of the machine: inside its own
/// folder (relative), or inside a bind root.
pub fn bind_ok(source: &str, limits: &Limits) -> bool {
    if limits.powers {
        return true;
    }
    // Never `..`: Podman may not clean a path the way this check does.
    if source.split('/').any(|part| part == "..") {
        return false;
    }
    let Some(plain) = normalise(source) else {
        return false;
    };
    if !plain.starts_with('/') {
        // Never the stack's folder itself (it holds the checked files).
        return plain != ".";
    }
    limits
        .bind_roots
        .iter()
        .any(|root| plain == *root || plain.starts_with(&format!("{root}/")))
}

/// Unicode format characters (bidirectional marks, zero-width letters and
/// the like, general category Cf) and the line and paragraph separators:
/// they make text read differently from what it does.
pub fn hidden_char(letter: char) -> bool {
    matches!(
        u32::from(letter),
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x2028..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// `[Container]` keys a stack may use without `stack_powers`, each vetted:
/// none reaches the host beyond what the value checks below allow.
pub const CONTAINER_KEYS: &[&str] = &[
    "AddHost",
    "AutoUpdate",
    "ContainerName",
    "DNS",
    "DNSOption",
    "DNSSearch",
    "DropCapability",
    "Entrypoint",
    "Environment",
    "EnvironmentFile",
    "Exec",
    "ExposeHostPort",
    "Group",
    "GroupAdd",
    "HealthCmd",
    "HealthInterval",
    "HealthMaxLogCount",
    "HealthMaxLogSize",
    "HealthOnFailure",
    "HealthRetries",
    "HealthStartPeriod",
    "HealthStartupCmd",
    "HealthStartupInterval",
    "HealthStartupRetries",
    "HealthStartupSuccess",
    "HealthStartupTimeout",
    "HealthTimeout",
    "HostName",
    "IP",
    "IP6",
    "Image",
    "Label",
    "LogDriver",
    "LogOpt",
    "Mount",
    "Network",
    "NetworkAlias",
    "NoNewPrivileges",
    "Notify",
    "PidsLimit",
    "Pod",
    "PodmanArgs",
    "PublishPort",
    "Pull",
    "ReadOnly",
    "ReadOnlyTmpfs",
    "Retry",
    "RetryDelay",
    "RunInit",
    "ServiceName",
    "ShmSize",
    "StartWithPod",
    "StopSignal",
    "StopTimeout",
    "Sysctl",
    "Timezone",
    "Tmpfs",
    "Ulimit",
    "User",
    "UserNS",
    "Volume",
    "WorkingDir",
];
pub const POD_KEYS: &[&str] = &[
    "AddHost",
    "DNS",
    "DNSOption",
    "DNSSearch",
    "ExitPolicy",
    "HostName",
    "IP",
    "IP6",
    "Label",
    "Network",
    "NetworkAlias",
    "PodName",
    "PodmanArgs",
    "PublishPort",
    "ServiceName",
    "ShmSize",
    "StopTimeout",
    "UserNS",
    "Volume",
];
pub const NETWORK_KEYS: &[&str] = &[
    "DNS",
    "DisableDNS",
    "Driver",
    "Gateway",
    "IPAMDriver",
    "IPRange",
    "IPv6",
    "Internal",
    "Label",
    "NetworkDeleteOnStop",
    "NetworkName",
    "Options",
    "PodmanArgs",
    "ServiceName",
    "Subnet",
];
pub const VOLUME_KEYS: &[&str] = &[
    "Copy",
    "Device",
    "Driver",
    "Group",
    "Image",
    "Label",
    "Options",
    "PodmanArgs",
    "ServiceName",
    "Type",
    "User",
    "VolumeName",
];
pub const KUBE_KEYS: &[&str] = &[
    "AutoUpdate",
    "ConfigMap",
    "ExitCodePropagation",
    "KubeDownForce",
    "LogDriver",
    "Network",
    "PodmanArgs",
    "PublishPort",
    "ServiceName",
    "SetWorkingDirectory",
    "UserNS",
    "Yaml",
];
/// `[Image]`: never `AuthFile`, `CertDir`, `TLSVerify`, `Creds` or
/// `DecryptionKey` (files of the host, or trust turned off).
pub const IMAGE_KEYS: &[&str] = &[
    "AllTags",
    "Arch",
    "Image",
    "ImageTag",
    "OS",
    "PodmanArgs",
    "Retry",
    "RetryDelay",
    "ServiceName",
    "Variant",
];

/// Whether a quadlet key is on the allow-list for its section.
pub fn quadlet_key_allowed(section: &str, key: &str) -> bool {
    match section {
        "Container" => CONTAINER_KEYS.contains(&key),
        "Pod" => POD_KEYS.contains(&key),
        "Network" => NETWORK_KEYS.contains(&key),
        "Volume" => VOLUME_KEYS.contains(&key),
        "Kube" => KUBE_KEYS.contains(&key),
        "Image" => IMAGE_KEYS.contains(&key),
        "Quadlet" => key == "DefaultDependencies",
        _ => false,
    }
}

/// A systemd specifier in a value (`%p`, `%n`, `%h`…): expanded when the
/// unit runs, so `Network=%p` in `host.container` would be the host's
/// network. Only `%%` (a plain `%`), and `%h` in `Environment=` and
/// `Volume=`.
pub fn specifier_power(key: &str, value: &str) -> Option<Power> {
    let rest = value.replace("%%", "");
    let mut letters = rest.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            continue;
        }
        let next = letters.next();
        let home_ok = next == Some('h') && matches!(key, "Environment" | "Volume");
        if !home_ok {
            return Some(format!(
                "{key}= with the systemd specifier %{}",
                next.map(String::from).unwrap_or_default()
            ));
        }
    }
    None
}

/// Sysctls a container has its own copy of (never the host's).
fn namespaced_sysctl(name: &str) -> bool {
    name.starts_with("net.")
        || name.starts_with("kernel.shm")
        || name.starts_with("kernel.msg")
        || name == "kernel.sem"
        || name.starts_with("fs.mqueue.")
}

/// A plain name: letters, digits, `_`, `.`, `-`, starting with a letter
/// or digit.
fn plain_name(name: &str) -> bool {
    let mut letters = name.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && letters.all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '.' | '-'))
}

/// `Network=` of a container or pod: `none`, `private`, `bridge`, a plain
/// network name or one of the stack's `.network` files, with only the
/// options a bridge network takes (`ip`, `ip6`, `mac`, `alias`,
/// `interface_name`). Never `host`, `pasta`, `slirp4netns`, `ns:` or
/// `container:` (nor their options: `allow_host_loopback`, `--map-gw`…).
pub fn network_value_ok(value: &str) -> bool {
    let (name, options) = value.split_once(':').unwrap_or((value, ""));
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "host" | "pasta" | "slirp4netns" | "ns" | "container"
    ) || !plain_name(name)
    {
        return false;
    }
    if matches!(lower.as_str(), "none" | "private") {
        return options.is_empty();
    }
    options.is_empty()
        || options.split(',').all(|option| {
            let (key, value) = option.split_once('=').unwrap_or((option, ""));
            matches!(key, "ip" | "ip6" | "mac" | "alias" | "interface_name")
                && !value.is_empty()
                && value.chars().all(|letter| {
                    letter.is_ascii_alphanumeric() || matches!(letter, '.' | ':' | '-' | '_')
                })
        })
}

/// A user or `user:group` that is root, or empty: `root`, `0`, `00`,
/// `000:0`. Numbers are read as numbers.
pub fn root_or_empty_id(value: &str) -> bool {
    let value = value.trim_matches(|letter: char| letter == '"' || letter == '\'');
    if value.is_empty() {
        return true;
    }
    value.split(':').enumerate().any(|(place, part)| {
        (place == 0 && part.is_empty())
            || part == "root"
            || (!part.is_empty()
                && part.chars().all(|letter| letter.is_ascii_digit())
                && part.trim_start_matches('0').is_empty())
    })
}

/// `UserNS=` / `userns_mode`: `keep-id` (with only `uid=`, `gid=`,
/// `size=` numbers), `auto` only with `size=`, `nomap`, `private`.
pub fn userns_ok(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let (mode, options) = lower.split_once(':').unwrap_or((lower.as_str(), ""));
    let numbers = |allowed: &[&str]| {
        options.split(',').all(|option| {
            option.split_once('=').is_some_and(|(key, number)| {
                allowed.contains(&key)
                    && !number.is_empty()
                    && number.chars().all(|letter| letter.is_ascii_digit())
            })
        })
    };
    match mode {
        "keep-id" => options.is_empty() || numbers(&["uid", "gid", "size"]),
        "auto" => !options.is_empty() && numbers(&["size"]),
        "nomap" | "private" => options.is_empty(),
        _ => false,
    }
}

/// `Timezone=`: `local` or a zone name like `Europe/Berlin`.
fn timezone_ok(value: &str) -> bool {
    value == "local"
        || value.split('/').all(|part| {
            !part.is_empty()
                && part.chars().all(|letter| {
                    letter.is_ascii_alphanumeric() || matches!(letter, '_' | '+' | '-')
                })
        })
}

/// Network options a stack may set (never `parent`, which puts a network on
/// a host interface).
const NETWORK_OPTIONS: [&str; 6] = [
    "mtu",
    "isolate",
    "metric",
    "no_default_route",
    "vlan",
    "com.docker.network.driver.mtu",
];

/// `.network` `Options=`: `key=value` pairs from the short list.
fn network_options_ok(value: &str) -> bool {
    value.split(',').all(|option| {
        let key = option.split_once('=').map_or(option, |(key, _)| key).trim();
        NETWORK_OPTIONS.contains(&key)
    })
}

/// Podman's image transports other than a registry: an image from a file or
/// from another store of the machine's.
const IMAGE_TRANSPORTS: [&str; 9] = [
    "containers-storage",
    "dir",
    "docker-archive",
    "docker-daemon",
    "oci",
    "oci-archive",
    "ostree",
    "sif",
    "tarball",
];

/// An image reference from a registry (`docker://` allowed), or a
/// `.image` file of the stack's: never a file or another store.
pub fn image_ok(value: &str) -> bool {
    let value = value.trim();
    let plain = value.strip_prefix("docker://").unwrap_or(value);
    let transport = plain.split(':').next().unwrap_or("").to_ascii_lowercase();
    !plain.is_empty()
        && !IMAGE_TRANSPORTS.contains(&transport.as_str())
        && plain
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
        && plain.chars().all(|letter| {
            letter.is_ascii_alphanumeric() || matches!(letter, '.' | '_' | '-' | '/' | ':' | '@')
        })
}

/// Values of vetted keys that would still reach the host.
fn value_power(section: &str, key: &str, value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    match (section, key) {
        ("Container" | "Pod", "Network") => !network_value_ok(value),
        ("Container", "User" | "Group") => root_or_empty_id(value),
        ("Container", "Timezone") => !timezone_ok(value),
        ("Network", "Options") => !network_options_ok(value),
        ("Network", "IPAMDriver") => !matches!(lower.as_str(), "host-local" | "none"),
        ("Container" | "Image" | "Volume", "Image") => !image_ok(value),
        (_, "LogDriver") => !matches!(lower.as_str(), "journald" | "k8s-file" | "none"),
        // Never `path=` (conmon writes there as the engine's user).
        (_, "LogOpt") => !["max-size=", "max-file=", "tag="]
            .iter()
            .any(|safe| lower.starts_with(safe)),
        (_, "UserNS") => !userns_ok(value),
        (_, "Sysctl") => value
            .split_whitespace()
            // A word without `=` is part of the value before it
            // (`net.ipv4.ping_group_range=0 2000000`).
            .filter_map(|pair| pair.split_once('=').map(|(name, _)| name))
            .any(|name| !namespaced_sysctl(name)),
        (_, "GroupAdd") => lower == "keep-groups",
        // Never macvlan or ipvlan: they put containers on the LAN past the
        // machine's own firewall.
        ("Network", "Driver") => lower != "bridge",
        ("Volume", "Driver") => !matches!(lower.as_str(), "local" | "image"),
        _ => false,
    }
}

/// What a quadlet line asks of the host, when it asks too much.
/// `section` and `key` as written, `value` trimmed.
pub fn quadlet_power(section: &str, key: &str, value: &str, limits: &Limits) -> Option<Power> {
    if limits.powers {
        return None;
    }
    if !quadlet_key_allowed(section, key) {
        return Some(format!("[{section}] {key}="));
    }
    if let Some(what) = specifier_power(key, value) {
        return Some(what);
    }
    if value_power(section, key, value) {
        return Some(format!("{key}={value}"));
    }
    let lower = value.to_ascii_lowercase();
    let truthy = matches!(lower.as_str(), "true" | "yes" | "1" | "on");
    let shown = || Some(format!("{key}={value}"));
    match (section, key) {
        (
            "Container",
            "AddCapability"
            | "AddDevice"
            | "Rootfs"
            | "Unmask"
            | "SecurityLabelType"
            | "SecurityLabelLevel"
            | "SecurityLabelFileType",
        ) => shown(),
        ("Container", "SecurityLabelDisable") if truthy => shown(),
        ("Container", "SeccompProfile") if lower.contains("unconfined") => shown(),
        ("Container" | "Pod" | "Kube", "UserNS")
            if lower == "host" || lower.starts_with("host:") =>
        {
            shown()
        }
        ("Container" | "Pod" | "Kube", "Network")
            if lower == "host" || lower.starts_with("container:") || lower.starts_with("ns:") =>
        {
            shown()
        }
        ("Container" | "Pod", "Volume") => {
            let fields: Vec<&str> = value.split(':').collect();
            let source = fields.first().copied().unwrap_or("");
            let refused = fields.len() > 3
                || fields
                    .get(2)
                    .is_some_and(|options| !volume_options_ok(options))
                || if fields.len() == 1 {
                    // Only a path in the container: an anonymous volume.
                    false
                } else if crate::stacks::files::is_host_path(source) {
                    !quadlet_bind_ok(source, limits)
                } else {
                    // A named volume is the machine's: only the stack's own
                    // `.volume` files (checked with the files).
                    !source.ends_with(".volume")
                };
            refused.then(|| format!("{key}={value}"))
        }
        ("Volume", "VolumeName") if !limits.owns_name(value) => shown(),
        ("Container" | "Pod", "Mount") => {
            mount_power(value, limits).then(|| format!("{key}={value}"))
        }
        ("Container" | "Kube", "EnvironmentFile" | "ConfigMap") => (value.starts_with('/')
            || value.split('/').any(|part| part == "..")
            || normalise(value).is_none())
        .then(|| format!("{key}={value}")),
        (_, "PodmanArgs") => podman_args_power(value),
        _ => None,
    }
}

/// The options a `Volume=` may carry (its third field). Never `O` (an
/// overlay whose `upperdir=`/`workdir=` write anywhere), nor anything with
/// `=`.
pub const VOLUME_OPTIONS: [&str; 14] = [
    "ro", "rw", "z", "Z", "U", "copy", "nocopy", "noexec", "nosuid", "nodev", "private",
    "rprivate", "slave", "rslave",
];

/// Whether a `Volume=`'s options are all on [`VOLUME_OPTIONS`].
pub fn volume_options_ok(options: &str) -> bool {
    options
        .split(',')
        .all(|option| VOLUME_OPTIONS.contains(&option.trim()))
}

/// A quadlet bind: only an absolute folder inside a bind root. Never a
/// relative one: the stack's folder is where Podman reads quadlet files,
/// subfolders included.
pub fn quadlet_bind_ok(source: &str, limits: &Limits) -> bool {
    limits.powers || (source.starts_with('/') && bind_ok(source, limits))
}

/// What a `.volume` file asks of the host: `Device=` is only a folder
/// inside a bind root mounted with `bind` (or `Type=none`/`bind`), or
/// `tmpfs`. `entries`: the file's `[Volume]` lines as (key, value).
pub fn quadlet_volume_power(entries: &[(&str, &str)], limits: &Limits) -> Option<Power> {
    if limits.powers {
        return None;
    }
    let get = |name: &str| {
        entries
            .iter()
            .rev()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.trim())
    };
    let device = get("Device")?;
    let kind = get("Type").unwrap_or("");
    let options = get("Options").unwrap_or("");
    device_power(device, kind, options, limits).then(|| format!("Device={device}"))
}

/// Whether a volume is a share on another machine or a `tmpfs`, mounted as
/// such: its device names no folder of this one.
pub fn device_elsewhere(device: &str, kind: &str, options: &str) -> bool {
    // With no bind root, only these pass.
    !device_power(device, kind, options, &Limits::new(&[], &[]))
}

/// Whether a volume's device reaches the host: `true` when refused.
fn device_power(device: &str, kind: &str, options: &str, limits: &Limits) -> bool {
    let binds = matches!(kind, "none" | "bind" | "rbind")
        || options
            .split(',')
            .any(|option| matches!(option.trim(), "bind" | "rbind"));
    if binds {
        return !(device.starts_with('/') && bind_ok(device, limits));
    }
    match kind {
        "tmpfs" => device != "tmpfs",
        // A share on another machine, mounted as such.
        "nfs" | "nfs4" => !device.starts_with(':') || device.contains(['%', '$']),
        "cifs" => !device.starts_with("//") || device.contains(['%', '$']),
        _ => true,
    }
}

/// `Mount=` keys Podman knows that reach nothing of the host's.
const MOUNT_KEYS: [&str; 20] = [
    "type",
    "source",
    "src",
    "destination",
    "dst",
    "target",
    "ro",
    "readonly",
    "rw",
    "relabel",
    "bind-propagation",
    "bind-nonrecursive",
    "U",
    "chown",
    "idmap",
    "tmpfs-size",
    "tmpfs-mode",
    "tmpcopyup",
    "notmpcopyup",
    "subpath",
];

/// Whether a `Mount=` reaches the host: `true` when refused. Quotes, a key
/// twice (Podman takes the last, a reader the first) and keys it doesn't
/// know are refused, so it reads one way only.
fn mount_power(value: &str, limits: &Limits) -> bool {
    if value.contains(['"', '\'', '\\']) {
        return true;
    }
    let pairs: Vec<(&str, &str)> = value
        .split(',')
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (name.trim(), value.trim())
        })
        .collect();
    let mut seen: Vec<&str> = Vec::new();
    for (name, _) in &pairs {
        let same = match *name {
            "src" => "source",
            "dst" | "target" => "destination",
            "readonly" | "rw" => "ro",
            other => other,
        };
        if !MOUNT_KEYS.contains(name) || seen.contains(&same) {
            return true;
        }
        seen.push(same);
    }
    let get = |names: &[&str]| {
        pairs
            .iter()
            .find(|(name, _)| names.contains(name))
            .map(|(_, value)| *value)
    };
    match get(&["type"]) {
        Some("bind") | None => {
            get(&["source", "src"]).is_some_and(|source| !quadlet_bind_ok(source, limits))
        }
        // A named volume only of this stack's own `.volume` files (checked
        // with the files); none at all is an anonymous one.
        Some("volume") => get(&["source", "src"])
            .is_some_and(|source| !source.is_empty() && !source.ends_with(".volume")),
        // An image only of this stack's own `.image` files, or one an
        // `Image=` could name.
        Some("image") => get(&["source", "src"])
            .is_none_or(|source| !(source.ends_with(".image") || image_ok(source))),
        Some("tmpfs") => false,
        // devpts, glob, ramfs and the rest reach the host.
        Some(_) => true,
    }
}

/// `PodmanArgs` options a stack may use without `stack_powers`: limits and
/// small settings that reach nothing of the host's.
pub const SAFE_PODMAN_ARGS: [&str; 12] = [
    "--memory",
    "--memory-reservation",
    "--memory-swap",
    "--cpus",
    "--cpu-shares",
    "--cpu-quota",
    "--cpu-period",
    "--pids-limit",
    "--shm-size",
    "--stop-timeout",
    "--init",
    "--platform",
];

fn podman_args_power(value: &str) -> Option<Power> {
    // Quotes and backslashes change how the line splits into arguments.
    if let Some(letter) = value
        .chars()
        .find(|&letter| matches!(letter, '"' | '\'' | '\\'))
    {
        return Some(format!("PodmanArgs with {letter}"));
    }
    // A word not starting with `-` is only the value of the safe option
    // just before it, written without `=` (`--memory 1g`); anything else
    // could be an image or command Podman reads in another place.
    let mut value_next = false;
    for arg in value.split_whitespace() {
        if !arg.starts_with('-') {
            if !value_next {
                return Some(format!("PodmanArgs {arg}"));
            }
            value_next = false;
            continue;
        }
        let safe = SAFE_PODMAN_ARGS
            .iter()
            .find(|safe| arg == **safe || arg.starts_with(&format!("{safe}=")));
        match safe {
            None => return Some(format!("PodmanArgs {arg}")),
            // `--init` takes no value.
            Some(safe) => value_next = !arg.contains('=') && *safe != "--init",
        }
    }
    None
}

/// Anchors, aliases, tags and merge keys in YAML text: refused, since they
/// can make a key say something other than what is written there.
/// `Some(what)` when found.
pub fn yaml_trick(text: &str) -> Option<&'static str> {
    /// For each open collection: `Some(next is a key)` in a mapping,
    /// `None` in a sequence.
    struct Seen {
        found: Option<&'static str>,
        open: Vec<Option<bool>>,
    }
    impl Seen {
        /// A node starts: whether it is a mapping's key.
        fn node(&mut self) -> bool {
            match self.open.last_mut() {
                Some(Some(next_is_key)) => {
                    let was = *next_is_key;
                    *next_is_key = !was;
                    was
                }
                _ => false,
            }
        }
        fn marks(&mut self, anchor: usize, tagged: bool) {
            if anchor != 0 {
                self.found = Some("an anchor (&)");
            } else if tagged {
                self.found = Some("a tag (!)");
            }
        }
    }
    impl EventReceiver for Seen {
        fn on_event(&mut self, event: Event) {
            if self.found.is_some() {
                return;
            }
            match event {
                Event::Alias(_) => self.found = Some("an alias (*)"),
                Event::Scalar(value, _, anchor, tag) => {
                    let key = self.node();
                    self.marks(anchor, tag.is_some());
                    if key && value == "<<" {
                        self.found = Some("a merge key (<<)");
                    }
                }
                Event::SequenceStart(anchor, tag) => {
                    self.node();
                    self.marks(anchor, tag.is_some());
                    self.open.push(None);
                }
                Event::MappingStart(anchor, tag) => {
                    self.node();
                    self.marks(anchor, tag.is_some());
                    self.open.push(Some(true));
                }
                Event::SequenceEnd | Event::MappingEnd => {
                    self.open.pop();
                }
                _ => {}
            }
        }
    }
    let mut seen = Seen {
        found: None,
        open: Vec::new(),
    };
    // Text that isn't YAML is refused by the reader after this.
    if Parser::new_from_str(text).load(&mut seen, true).is_err() {
        return None;
    }
    seen.found
}

/// Whether text has a `${...}` or `$NAME` compose would fill in (`$$` is a
/// plain `$`). A name may start with more than the ASCII letters: compose
/// matches names whatever the case, so any letter counts.
pub fn interpolates(text: &str) -> bool {
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter != '$' {
            continue;
        }
        match letters.peek() {
            Some('$') => {
                letters.next();
            }
            Some(next) if *next == '{' || *next == '_' || next.is_alphabetic() => {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn any_text(value: &Yaml, found: &mut impl FnMut(&str) -> bool) -> bool {
    match value {
        Yaml::String(text) => found(text),
        Yaml::Array(items) => items.iter().any(|item| any_text(item, found)),
        Yaml::Hash(pairs) => pairs
            .iter()
            .any(|(key, value)| any_text(key, found) || any_text(value, found)),
        _ => false,
    }
}

/// Compose service keys whose values decide what the host gives: no
/// `${...}` in them.
pub const DECIDING_KEYS: [&str; 22] = [
    "image",
    "build",
    "extends",
    "include",
    "env_file",
    "privileged",
    "cap_add",
    "devices",
    "device_cgroup_rules",
    "network_mode",
    "pid",
    "ipc",
    "uts",
    "user",
    "userns_mode",
    "security_opt",
    "volumes",
    "volumes_from",
    "cgroup",
    "cgroup_parent",
    "labels",
    "group_add",
];

fn truthy(value: &Yaml) -> bool {
    match value {
        Yaml::Boolean(yes) => *yes,
        Yaml::String(text) => !matches!(
            text.to_ascii_lowercase().as_str(),
            "false" | "no" | "0" | "off" | ""
        ),
        Yaml::Integer(number) => *number != 0,
        _ => false,
    }
}

fn host_namespace(value: &Yaml) -> bool {
    value
        .as_str()
        .is_some_and(|text| text == "host" || text.starts_with("container:"))
}

/// Compose service keys a stack may use without `stack_powers`, each
/// vetted (never `post_start`/`pre_stop` hooks, `gpus`, `devices`,
/// `runtime`, `pid`, `ipc`, `uts`, `cgroup`, `userns_mode` and the like).
/// `x-` keys are free text.
pub const COMPOSE_SERVICE_KEYS: &[&str] = &[
    "cap_drop",
    "command",
    "container_name",
    "cpu_shares",
    "cpus",
    "depends_on",
    "deploy",
    "dns",
    "dns_opt",
    "dns_search",
    "domainname",
    "entrypoint",
    "env_file",
    "environment",
    "expose",
    "extra_hosts",
    "group_add",
    "healthcheck",
    "hostname",
    "image",
    "init",
    "ipc",
    "labels",
    "links",
    "logging",
    "mac_address",
    "mem_limit",
    "mem_reservation",
    "memswap_limit",
    "network_mode",
    "networks",
    "pids_limit",
    "platform",
    "ports",
    "privileged",
    "profiles",
    "pull_policy",
    "read_only",
    "restart",
    "security_opt",
    "shm_size",
    "stdin_open",
    "stop_grace_period",
    "stop_signal",
    "sysctls",
    "tmpfs",
    "tty",
    "ulimits",
    "user",
    "userns_mode",
    "volumes",
    "working_dir",
];

/// Keys of a mapping that aren't in `allowed` (and don't start `x-`).
fn unknown_key<'a>(value: &'a Yaml, allowed: &[&str]) -> Option<&'a str> {
    value.as_hash().and_then(|pairs| {
        pairs.keys().find_map(|key| match key.as_str() {
            Some(key) if allowed.contains(&key) || key.starts_with("x-") => None,
            Some(key) => Some(key),
            None => Some("?"),
        })
    })
}

/// What a compose service's keys ask beyond the allow-list.
fn compose_keys_power(service: &Yaml) -> Option<String> {
    if let Some(key) = unknown_key(service, COMPOSE_SERVICE_KEYS) {
        return Some(key.to_string());
    }
    let deploy = &service["deploy"];
    if let Some(key) = unknown_key(deploy, &["resources", "restart_policy", "replicas", "mode"]) {
        return Some(format!("deploy {key}"));
    }
    let resources = &deploy["resources"];
    if let Some(key) = unknown_key(resources, &["limits", "reservations"]) {
        return Some(format!("deploy resources {key}"));
    }
    for part in ["limits", "reservations"] {
        if let Some(key) = unknown_key(&resources[part], &["cpus", "memory", "pids"]) {
            return Some(format!("deploy resources {part} {key}"));
        }
    }
    let logging = &service["logging"];
    if let Some(key) = unknown_key(logging, &["driver", "options"]) {
        return Some(format!("logging {key}"));
    }
    if let Some(driver) = logging["driver"].as_str()
        && !matches!(driver, "json-file" | "local" | "journald" | "none")
    {
        return Some(format!("logging driver {driver}"));
    }
    if let Some(key) = unknown_key(
        &logging["options"],
        &[
            "max-size",
            "max-file",
            "compress",
            "tag",
            "mode",
            "max-buffer-size",
        ],
    ) {
        return Some(format!("logging option {key}"));
    }
    let sysctls: Vec<String> = match &service["sysctls"] {
        Yaml::Hash(pairs) => pairs
            .keys()
            .filter_map(Yaml::as_str)
            .map(str::to_string)
            .collect(),
        Yaml::Array(list) => list
            .iter()
            .filter_map(Yaml::as_str)
            .map(|pair| pair.split('=').next().unwrap_or("").to_string())
            .collect(),
        _ => Vec::new(),
    };
    if let Some(name) = sysctls.iter().find(|name| !namespaced_sysctl(name)) {
        return Some(format!("sysctls {name}"));
    }
    if let Some(mode) = service["userns_mode"].as_str()
        && !userns_ok(mode)
    {
        return Some(format!("userns_mode {mode}"));
    }
    if let Some(mode) = service["ipc"].as_str()
        && !(matches!(mode, "private" | "shareable" | "none") || mode.starts_with("service:"))
    {
        return Some(format!("ipc {mode}"));
    }
    if service["group_add"]
        .as_vec()
        .into_iter()
        .flatten()
        .any(|group| group.as_str() == Some("keep-groups"))
    {
        return Some("group_add keep-groups".to_string());
    }
    if let Some(mode) = service["network_mode"].as_str()
        && !(matches!(mode, "bridge" | "none" | "default") || mode.starts_with("service:"))
    {
        return Some(format!("network_mode {mode}"));
    }
    for volume in service["volumes"].as_vec().into_iter().flatten() {
        if let Some(key) = unknown_key(
            volume,
            &[
                "type",
                "source",
                "target",
                "read_only",
                "bind",
                "volume",
                "tmpfs",
                "consistency",
            ],
        ) {
            return Some(format!("volume {key}"));
        }
        if let Some(key) = unknown_key(
            &volume["bind"],
            &["propagation", "create_host_path", "selinux"],
        ) {
            return Some(format!("volume bind {key}"));
        }
        if let Some(propagation) = volume["bind"]["propagation"].as_str()
            && !matches!(propagation, "private" | "rprivate")
        {
            return Some(format!("volume bind propagation {propagation}"));
        }
    }
    None
}

/// What one compose service asks of the host, when it asks too much.
pub fn compose_service_power(name: &str, service: &Yaml, limits: &Limits) -> Option<Power> {
    for key in DECIDING_KEYS {
        if any_text(&service[key], &mut interpolates) {
            return Some(format!("{name}: {key} with ${{...}}"));
        }
    }
    if limits.powers {
        return None;
    }
    let shown = |key: &str| Some(format!("{name}: {key}"));
    if let Some(what) = compose_keys_power(service) {
        return shown(&what);
    }
    if truthy(&service["privileged"]) {
        return shown("privileged");
    }
    for key in ["cap_add", "devices", "device_cgroup_rules", "volumes_from"] {
        if service[key].as_vec().is_some_and(|list| !list.is_empty()) {
            return shown(key);
        }
    }
    for key in ["runtime", "cgroup_parent"] {
        if !service[key].is_badvalue() {
            return shown(key);
        }
    }
    for key in ["network_mode", "pid", "ipc", "uts", "userns_mode", "cgroup"] {
        if host_namespace(&service[key]) {
            return shown(&format!("{key}: {}", service[key].as_str().unwrap_or("")));
        }
    }
    if let Some(options) = service["security_opt"].as_vec()
        && let Some(option) = options
            .iter()
            .filter_map(Yaml::as_str)
            .find(|option| !option.starts_with("no-new-privileges"))
    {
        return shown(&format!("security_opt {option}"));
    }
    let user = match &service["user"] {
        Yaml::String(text) => Some(text.clone()),
        Yaml::Integer(number) => Some(number.to_string()),
        _ => None,
    };
    if user.as_deref().is_some_and(root_or_empty_id) {
        return shown("user: root");
    }
    if let Some(image) = service["image"].as_str()
        && !image_ok(image)
    {
        return shown(&format!("image {image}"));
    }
    let networks: Vec<&str> = match &service["networks"] {
        Yaml::Array(list) => list.iter().filter_map(Yaml::as_str).collect(),
        Yaml::Hash(pairs) => pairs.keys().filter_map(Yaml::as_str).collect(),
        _ => Vec::new(),
    };
    if let Some(network) = networks.iter().find(|network| host_network_name(network)) {
        return shown(&format!("networks {network}"));
    }
    if let Some(volumes) = service["volumes"].as_vec() {
        for volume in volumes {
            let (kind, source) = match volume.as_str() {
                Some(short) => {
                    let source = short.split(':').next().unwrap_or("");
                    let kind = if crate::stacks::files::is_host_path(source) {
                        "bind"
                    } else {
                        "volume"
                    };
                    (kind.to_string(), source.to_string())
                }
                None => (
                    volume["type"].as_str().unwrap_or("volume").to_string(),
                    volume["source"].as_str().unwrap_or("").to_string(),
                ),
            };
            let refused = match kind.as_str() {
                "bind" => !compose_bind_ok(&source, limits),
                "volume" | "tmpfs" => false,
                _ => true,
            };
            if refused {
                return shown(&format!("volume {source}"));
            }
        }
    }
    None
}

/// A compose bind: a subfolder of the stack (never the folder itself, its
/// files or a hidden name like `.env`), or a folder inside a bind root.
pub fn compose_bind_ok(source: &str, limits: &Limits) -> bool {
    if limits.powers {
        return true;
    }
    if !bind_ok(source, limits) {
        return false;
    }
    let Some(plain) = normalise(source) else {
        return false;
    };
    if plain.starts_with('/') {
        return true;
    }
    let first = plain.split('/').next().unwrap_or("");
    !first.starts_with('.') && !crate::stacks::files::COMPOSE_NAMES.contains(&first)
}

/// What a compose file's top-level networks ask of the host: one made
/// elsewhere (`external`), or named like the host's own.
pub fn compose_network_power(name: &str, network: &Yaml, limits: &Limits) -> Option<Power> {
    if any_text(network, &mut interpolates) {
        return Some(format!("network {name} with ${{...}}"));
    }
    if limits.powers {
        return None;
    }
    if let Some(key) = unknown_key(
        network,
        &[
            "driver",
            "driver_opts",
            "ipam",
            "internal",
            "attachable",
            "labels",
            "name",
            "enable_ipv6",
            "external",
        ],
    ) {
        return Some(format!("network {name}: {key}"));
    }
    // Never another's network: `external` in any form but null (a
    // mapping is the older way to write it), and never `name:`, which
    // can name any network on the machine.
    if given(&network["external"]) {
        return Some(format!("network {name}: external"));
    }
    if given(&network["name"]) {
        return Some(format!("network {name}: name"));
    }
    if host_network_name(name) {
        return Some(format!("network {name}"));
    }
    // Never macvlan or ipvlan: they put containers on the LAN past the
    // machine's own firewall.
    let driver = network["driver"].as_str().unwrap_or("bridge");
    if driver != "bridge" {
        return Some(format!("network {name}: driver {driver}"));
    }
    if let Some(key) = unknown_key(&network["driver_opts"], &NETWORK_OPTIONS) {
        return Some(format!("network {name}: driver_opts {key}"));
    }
    let ipam = &network["ipam"];
    if let Some(key) = unknown_key(ipam, &["driver", "config"]) {
        return Some(format!("network {name}: ipam {key}"));
    }
    if let Some(driver) = ipam["driver"].as_str()
        && driver != "default"
    {
        return Some(format!("network {name}: ipam driver {driver}"));
    }
    for config in ipam["config"].as_vec().into_iter().flatten() {
        if let Some(key) = unknown_key(config, &["subnet", "ip_range", "gateway"]) {
            return Some(format!("network {name}: ipam {key}"));
        }
    }
    None
}

/// Whether a key is there with any value but null.
fn given(value: &Yaml) -> bool {
    !(value.is_badvalue() || value.is_null())
}

fn host_network_name(name: &str) -> bool {
    matches!(name, "host" | "none") || name.starts_with("container:")
}

/// What a compose file's top-level volumes ask of the host: a local
/// volume that is really a folder or device of the machine.
pub fn compose_volume_power(name: &str, volume: &Yaml, limits: &Limits) -> Option<Power> {
    if any_text(volume, &mut interpolates) {
        return Some(format!("volume {name} with ${{...}}"));
    }
    if limits.powers {
        return None;
    }
    if let Some(key) = unknown_key(
        volume,
        &["driver", "driver_opts", "name", "labels", "external"],
    ) {
        return Some(format!("volume {name}: {key}"));
    }
    if let Some(key) = unknown_key(&volume["driver_opts"], &["type", "o", "device"]) {
        return Some(format!("volume {name}: driver_opts {key}"));
    }
    // Volume names are the machine's: only the project's own.
    if given(&volume["external"]) {
        return Some(format!("volume {name}: external"));
    }
    if given(&volume["name"]) {
        return Some(format!("volume {name}: name"));
    }
    let driver = volume["driver"].as_str().unwrap_or("local");
    if driver != "local" {
        return Some(format!("volume {name}: driver {driver}"));
    }
    let opts = &volume["driver_opts"];
    if opts.is_badvalue() || opts.is_null() {
        return None;
    }
    let device = opts["device"].as_str().unwrap_or("");
    let kind = opts["type"].as_str().unwrap_or("");
    let options = opts["o"].as_str().unwrap_or("");
    if device_power(device, kind, options, limits) {
        return Some(format!("volume {name}: device {device}"));
    }
    None
}

/// What a `.kube` file's YAML asks of the host, when it asks too much.
pub fn kube_power(text: &str, limits: &Limits) -> Option<Power> {
    if let Some(trick) = yaml_trick(text) {
        return Some(trick.to_string());
    }
    if limits.powers {
        return None;
    }
    let Ok(documents) = YamlLoader::load_from_str(text) else {
        return Some("text that isn't YAML".to_string());
    };
    documents
        .iter()
        .find_map(|document| kube_walk(document, limits))
}

/// A mapping's value by key, case ignored (Podman reads kube YAML field
/// names that way: `HostNetwork` is `hostNetwork`).
fn field<'a>(value: &'a Yaml, name: &str) -> Option<&'a Yaml> {
    value.as_hash().and_then(|pairs| {
        pairs.iter().find_map(|(key, inner)| {
            key.as_str()
                .is_some_and(|key| key.eq_ignore_ascii_case(name))
                .then_some(inner)
        })
    })
}

fn field_text<'a>(value: &'a Yaml, name: &str) -> Option<&'a str> {
    field(value, name).and_then(Yaml::as_str)
}

fn kube_walk(value: &Yaml, limits: &Limits) -> Option<Power> {
    match value {
        Yaml::Array(items) => items.iter().find_map(|item| kube_walk(item, limits)),
        Yaml::Hash(pairs) => {
            for (key, inner) in pairs {
                let Some(key) = key.as_str() else { continue };
                let lower = key.to_ascii_lowercase();
                let power = match lower.as_str() {
                    "hostnetwork"
                    | "hostpid"
                    | "hostipc"
                    | "hostusers"
                    | "privileged"
                    | "allowprivilegeescalation"
                        if truthy(inner) =>
                    {
                        Some(key.to_string())
                    }
                    "hostpath" => {
                        let path = field_text(inner, "path").unwrap_or("");
                        (!path.starts_with('/') || !bind_ok(path, limits))
                            .then(|| format!("hostPath {path}"))
                    }
                    "volumedevices" | "selinuxoptions" => Some(key.to_string()),
                    "procmount"
                        if !inner
                            .as_str()
                            .is_some_and(|mount| mount.eq_ignore_ascii_case("Default")) =>
                    {
                        Some(key.to_string())
                    }
                    "capabilities"
                        if field(inner, "add")
                            .and_then(Yaml::as_vec)
                            .is_some_and(|add| !add.is_empty()) =>
                    {
                        Some("capabilities add".to_string())
                    }
                    "seccompprofile" | "apparmorprofile"
                        if field_text(inner, "type")
                            .is_some_and(|kind| !kind.eq_ignore_ascii_case("RuntimeDefault")) =>
                    {
                        Some(format!("{key} {}", field_text(inner, "type").unwrap_or("")))
                    }
                    "runasuser" if inner.as_i64() == Some(0) => Some("runAsUser 0".to_string()),
                    "sysctls" => inner.as_vec().and_then(|list| {
                        list.iter()
                            .filter_map(|item| field_text(item, "name"))
                            .find(|name| !namespaced_sysctl(name))
                            .map(|name| format!("sysctl {name}"))
                    }),
                    "annotations" => inner.as_hash().and_then(|notes| {
                        notes
                            .keys()
                            .filter_map(Yaml::as_str)
                            .find(|note| {
                                let note = note.to_ascii_lowercase();
                                note.starts_with("io.podman.")
                                    || note.starts_with("io.containers.")
                                    || note.contains("apparmor")
                                    || note.contains("seccomp")
                                    || note.contains("selinux")
                            })
                            .map(|note| format!("annotation {note}"))
                    }),
                    _ => None,
                };
                if power.is_some() {
                    return power;
                }
                if let Some(found) = kube_walk(inner, limits) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// Every folder of the machine a stack's files mount (`Volume=`, `Mount=`,
/// `.volume` `Device=`, compose binds and bind devices), as written, and
/// whether it is mounted read-only.
pub fn bind_mounts(kind: super::StackKind, files: &[super::StackFile]) -> Vec<(String, bool)> {
    use crate::stacks::files::{entries, file_kind, is_host_path};
    let options_ro = |options: &str| {
        options
            .split(',')
            .any(|option| matches!(option.trim(), "ro" | "readonly"))
    };
    let mut found: Vec<(String, bool)> = Vec::new();
    match kind {
        super::StackKind::Quadlet => {
            for file in files {
                if matches!(file_kind(&file.name), Some("yaml" | "env") | None) {
                    continue;
                }
                let lines = entries(&file.text);
                for entry in &lines {
                    let mount = match entry.key.as_str() {
                        "Volume" if entry.section != "Volume" => {
                            let mut parts = entry.value.split(':');
                            let source = parts.next().unwrap_or("").to_string();
                            let options = parts.nth(1).unwrap_or("");
                            Some((source, options_ro(options)))
                        }
                        "Mount" => {
                            let pairs: Vec<(&str, &str)> = entry
                                .value
                                .split(',')
                                .map(|pair| {
                                    let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                                    (name.trim(), value.trim())
                                })
                                .collect();
                            let source = pairs
                                .iter()
                                .find(|(name, _)| matches!(*name, "source" | "src"))
                                .map(|(_, value)| (*value).to_string());
                            let ro = pairs.iter().any(|(name, value)| {
                                matches!(*name, "ro" | "readonly")
                                    && matches!(*value, "" | "true" | "1")
                            });
                            source.map(|source| (source, ro))
                        }
                        "Device" if entry.section == "Volume" => {
                            let ro = lines.iter().any(|other| {
                                other.section == "Volume"
                                    && other.key == "Options"
                                    && options_ro(&other.value)
                            });
                            Some((entry.value.clone(), ro))
                        }
                        _ => None,
                    };
                    if let Some(mount) = mount.filter(|(source, _)| is_host_path(source)) {
                        found.push(mount);
                    }
                }
            }
        }
        super::StackKind::Compose => {
            let Some(compose) = files.iter().find(|file| file.name == "compose.yaml") else {
                return found;
            };
            let Ok(documents) = YamlLoader::load_from_str(&compose.text) else {
                return found;
            };
            for document in &documents {
                if let Some(services) = document["services"].as_hash() {
                    for service in services.values() {
                        for volume in service["volumes"].as_vec().into_iter().flatten() {
                            let mount = match volume.as_str() {
                                Some(short) => {
                                    let mut parts = short.split(':');
                                    let source = parts.next().unwrap_or("").to_string();
                                    let options = parts.nth(1).unwrap_or("");
                                    (source, options_ro(options))
                                }
                                None => (
                                    volume["source"].as_str().unwrap_or("").to_string(),
                                    truthy(&volume["read_only"]),
                                ),
                            };
                            if is_host_path(&mount.0) {
                                found.push(mount);
                            }
                        }
                    }
                }
                if let Some(volumes) = document["volumes"].as_hash() {
                    for volume in volumes.values() {
                        let device = volume["driver_opts"]["device"].as_str().unwrap_or("");
                        if device.starts_with('/') {
                            let ro = options_ro(volume["driver_opts"]["o"].as_str().unwrap_or(""));
                            found.push((device.to_string(), ro));
                        }
                    }
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Every folder of the machine a stack's files mount, as written:
/// Ghostship walks each before running the stack and refuses a symbolic
/// link on the way.
pub fn bind_sources(kind: super::StackKind, files: &[super::StackFile]) -> Vec<String> {
    let mut sources: Vec<String> = bind_mounts(kind, files)
        .into_iter()
        .map(|(source, _)| source)
        .collect();
    sources.dedup();
    sources
}

/// A folder mounted inside another folder the same stack mounts writable:
/// a container could swap part of the way for a symbolic link, which a
/// later restart would follow. `Some(words)` when there is one.
pub fn nested_bind(mounts: &[(String, bool)]) -> Option<Power> {
    let plain: Vec<(String, bool)> = mounts
        .iter()
        .filter_map(|(source, ro)| Some((normalise(source)?, *ro)))
        .collect();
    for (outer, ro) in &plain {
        if *ro {
            continue;
        }
        if let Some((inner, _)) = plain
            .iter()
            .find(|(inner, _)| inner.starts_with(&format!("{outer}/")))
        {
            return Some(format!(
                "{inner} is inside {outer}, which a container can write to"
            ));
        }
    }
    None
}

#[cfg(test)]
#[path = "../stacks_powers_tests.rs"]
mod tests;
