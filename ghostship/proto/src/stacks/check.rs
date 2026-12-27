//! The file checks for writing a stack (spec section 5), pinned. Ghostship
//! refuses a write that fails any of them, with nothing written; Bottleship
//! runs the very same code to preview an edit before it is sent.
//!
//! `[Unit]`, `[Service]` and `[Install]` are allow-listed because keys like
//! `ExecStartPre=` run any command on the host as the unit's user (root on
//! a rootful machine). Container powers (privileged, host network, devices)
//! stay allowed: they are what a quadlet is for, and the review page warns
//! about each one.

use yaml_rust2::{Yaml, YamlLoader};

use super::files::{
    COMPOSE_NAMES, comment_continues, file_kind, images, marked_protected, quadlet_values, stem,
    unit_names,
};
use super::powers::{
    Limits, bind_mounts, compose_network_power, compose_service_power, compose_volume_power,
    hidden_char, kube_power, nested_bind, normalise, quadlet_power, quadlet_volume_power,
    specifier_power, yaml_trick,
};
use super::{MAX_FILE_BYTES, MAX_STACK_FILES, MAX_WRITE_BYTES, StackFile, StackKind};
use crate::protected::is_protected_image;
use crate::units::unit_denied;

/// `[Unit]` keys a stack may set.
pub const UNIT_KEYS: [&str; 10] = [
    "Description",
    "Documentation",
    "After",
    "Before",
    "Requires",
    "Wants",
    "BindsTo",
    "PartOf",
    "StartLimitIntervalSec",
    "StartLimitBurst",
];
/// `[Unit]` keys that tie a unit to others.
pub const DEPENDENCY_KEYS: [&str; 6] =
    ["After", "Before", "Requires", "Wants", "BindsTo", "PartOf"];
/// The only units outside the stack those keys may name.
pub const DEPENDENCY_TARGETS: [&str; 3] = [
    "network-online.target",
    "network.target",
    "multi-user.target",
];
/// `[Service]` keys a stack may set.
pub const SERVICE_KEYS: [&str; 4] = ["Restart", "RestartSec", "TimeoutStartSec", "TimeoutStopSec"];
/// `[Install]` keys a stack may set, and the only targets they may name.
pub const INSTALL_KEYS: [&str; 2] = ["WantedBy", "RequiredBy"];
pub const INSTALL_TARGETS: [&str; 2] = ["default.target", "multi-user.target"];
/// `PodmanArgs=` options refused (they run host programs as the unit's
/// user). Everything else passes, and the review page warns about powers.
pub const PODMAN_ARG_PREFIXES: [&str; 7] = [
    "--hooks-dir",
    "--runtime",
    "--conmon",
    "--root",
    "--runroot",
    "--module",
    "--storage-",
];
/// Keys refused in the quadlet sections. `Memory=` because Podman 5.4.2
/// doesn't know it and skips the whole file (measured, 2026-12-13).
pub const REFUSED_CONTAINER_KEYS: [&str; 3] = ["GlobalArgs", "ContainersConfModule", "Memory"];
/// Quadlet sections Podman reads, beside `[Unit]`, `[Service]`, `[Install]`.
const QUADLET_SECTIONS: [&str; 7] = [
    "Container",
    "Pod",
    "Network",
    "Volume",
    "Kube",
    "Image",
    "Quadlet",
];
/// Compose top-level keys a written stack may have (`x-` keys too).
const COMPOSE_TOP_KEYS: [&str; 4] = ["services", "networks", "volumes", "name"];

/// Why a write was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    BadName(String),
    BadKind(String),
    /// A `COMPOSE_…` name a compose stack's `.env` may not set.
    ComposeSetting(String),
    TooBig(String),
    NotText(String),
    Denied(String),
    /// A new file, and where the file it clashes with is.
    Clash(String, String),
    Key {
        file: String,
        section: String,
        key: String,
    },
    PodmanArg {
        file: String,
        arg: String,
    },
    Build(String),
    Protected,
    TooMany,
    NoYamlOwner(String),
    ComposeKey {
        file: String,
        key: String,
    },
    NetworkWithPod(String),
    MemoryKey(String),
    /// Asks for power over the machine itself, without `stack_powers`.
    Power {
        file: String,
        what: String,
    },
    /// YAML anchors, aliases, tags or merge keys.
    YamlTrick {
        file: String,
        what: String,
    },
    /// An invisible format character.
    Hidden(String),
    /// A comment line that continues, or is continued.
    CommentContinues(String),
    /// A `ServiceName=` that isn't a plain unit name.
    ServiceName(String),
}

impl Refusal {
    /// Plain words, for the answer and the page.
    pub fn words(&self) -> String {
        match self {
            Self::BadName(name) => format!(
                "\"{name}\" isn't a name Bottleship writes: letters, digits, dots, dashes and underscores, starting with a letter or digit"
            ),
            Self::BadKind(name) => format!(
                "{name} isn't a file a stack can have: .container, .pod, .network, .volume, .kube, .image, .env, or the .yaml a .kube names"
            ),
            Self::ComposeSetting(name) => format!(
                ".env sets {name}: of Compose's own COMPOSE_… settings, a stack's .env may set only COMPOSE_PROJECT_NAME and COMPOSE_PROFILES. Remove that line."
            ),
            Self::TooBig(name) if name.is_empty() => format!(
                "This stack is too big to send in one go: at most {} KiB of text.",
                MAX_WRITE_BYTES / 1024
            ),
            Self::TooBig(name) => {
                format!(
                    "{name} is too big: at most {} KiB a file.",
                    MAX_FILE_BYTES / 1024
                )
            }
            Self::NotText(name) => {
                format!("{name} isn't plain text (it has a control character).")
            }
            Self::Denied(name) => format!(
                "{name} would take the name of a system service, Ghostship, Bottleship or Caddy."
            ),
            Self::Clash(name, place) => {
                format!("{name} has the same name as a file already on this machine ({place}).")
            }
            Self::Key { file, section, key } if section.is_empty() => {
                format!("{file}: {key}= is outside any section.")
            }
            Self::Key { file, section, key } => format!(
                "{file}: [{section}] {key}= isn't allowed, as it could run a command on the machine."
            ),
            Self::PodmanArg { file, arg } => format!(
                "{file}: PodmanArgs {arg} isn't allowed, as it runs a program on the machine."
            ),
            Self::Build(name) => format!("{name}: Bottleship never builds images from source."),
            Self::Protected => {
                "Bottleship doesn't write stacks for Ghostship, Bottleship or Caddy.".to_string()
            }
            Self::TooMany => format!("A stack has at most {MAX_STACK_FILES} files."),
            Self::NoYamlOwner(name) => {
                format!("{name} isn't named by any .kube file's Yaml= in this stack.")
            }
            Self::ComposeKey { file, key } if key.is_empty() => {
                format!("{file} isn't a compose file Bottleship can read.")
            }
            Self::ComposeKey { file, key } => format!("{file}: {key} isn't allowed here."),
            Self::NetworkWithPod(file) => format!(
                "{file} has both Pod= and Network=. A container in a pod uses the pod's network, so Podman would refuse to start it. Put Network= on the .pod file instead."
            ),
            Self::Power { file, what } => format!(
                "{file}: {what} would give the stack power over the machine itself. Only the machine's owner can allow that, with stack_powers in GHOSTSHIP_ALLOW on the machine."
            ),
            Self::YamlTrick { file, what } => format!(
                "{file} uses {what}, which can hide what a key really says. Write each value out in full."
            ),
            Self::Hidden(file) => format!(
                "{file} has an invisible character (a direction mark or a zero-width letter), so it would read differently from what it does."
            ),
            Self::CommentContinues(file) => format!(
                "{file} has a comment line that ends in \\ or sits inside a continued line, which systemd and Bottleship could read differently."
            ),
            Self::ServiceName(file) => format!(
                "{file}: ServiceName= must be a plain name: letters, digits, dots, dashes and underscores."
            ),
            Self::MemoryKey(file) => format!(
                "{file} uses Memory=, which this Podman doesn't know, so it would skip the whole file. Use PodmanArgs=--memory=512m instead."
            ),
        }
    }
}

/// `^[a-z0-9][a-z0-9_-]{0,39}$`
pub fn stack_name_ok(name: &str) -> bool {
    let mut letters = name.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && name.len() <= 40
        && letters.all(|letter| {
            letter.is_ascii_lowercase() || letter.is_ascii_digit() || matches!(letter, '_' | '-')
        })
}

/// Names a stack may not have: the machine's own services, and anything
/// Ghostship would refuse as a unit name.
pub const RESERVED_STACKS: [&str; 6] = [
    "systemd",
    "caddy",
    "bottleship",
    "ghostship",
    "podman",
    "docker",
];

/// Whether a stack name is kept for the machine's own services. A compose
/// stack named like Bottleship's own project would take its containers
/// with it on `down` or `up --remove-orphans`.
pub fn stack_name_reserved(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    RESERVED_STACKS.iter().any(|word| lower.starts_with(word))
        || unit_denied(name)
        || unit_denied(&format!("{name}.service"))
}

/// Whether two stack (or compose project) names overlap: the same, or one
/// is the other followed by `-…` or `_…` (whose names for volumes,
/// networks and containers could be taken for the other's).
pub fn names_overlap(one: &str, other: &str) -> bool {
    let extends = |long: &str, short: &str| {
        long.strip_prefix(short)
            .is_some_and(|rest| rest.starts_with(['-', '_']))
    };
    one == other || extends(one, other) || extends(other, one)
}

/// `^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$`, no `..`, and a kind the stack may
/// have: quadlet files, `*.env` and `.yaml`/`.yml` for quadlet stacks;
/// `compose.yaml` and `*.env` for compose stacks. The one hidden name is a
/// compose stack's `.env`, which Compose reads by itself.
pub fn file_name_ok(name: &str, kind: StackKind) -> bool {
    if name == ".env" {
        return kind == StackKind::Compose;
    }
    let mut letters = name.chars();
    let plain = letters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name.len() <= 64
        && letters
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '.' | '-'))
        && !name.contains("..");
    if !plain {
        return false;
    }
    match kind {
        StackKind::Quadlet => matches!(
            file_kind(name),
            Some("container" | "pod" | "network" | "volume" | "kube" | "image" | "env" | "yaml")
        ),
        StackKind::Compose => name == "compose.yaml" || file_kind(name) == Some("env"),
    }
}

pub use super::files::{Entry, entries};

/// Size, count and text checks for every kind; CRLF made LF.
fn plain_text(files: &[StackFile]) -> Result<Vec<StackFile>, Refusal> {
    if files.len() > MAX_STACK_FILES {
        return Err(Refusal::TooMany);
    }
    let mut total = 0usize;
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        if file.text.len() > MAX_FILE_BYTES {
            return Err(Refusal::TooBig(file.name.clone()));
        }
        total += file.text.len();
        if total > MAX_WRITE_BYTES {
            return Err(Refusal::TooBig(String::new()));
        }
        let text = file.text.replace("\r\n", "\n");
        if text
            .chars()
            .any(|letter| letter.is_control() && letter != '\t' && letter != '\n')
        {
            return Err(Refusal::NotText(file.name.clone()));
        }
        if text.chars().any(hidden_char) {
            return Err(Refusal::Hidden(file.name.clone()));
        }
        out.push(StackFile {
            name: file.name.clone(),
            text,
        });
    }
    Ok(out)
}

/// A unit or file name on the deny list (system services, Ghostship,
/// Bottleship), or Caddy's.
fn denied(name: &str) -> bool {
    unit_denied(name) || name.to_ascii_lowercase().starts_with("caddy")
}

fn quadlet_key_ok(file: &str, entry: &Entry, limits: &Limits) -> Result<(), Refusal> {
    let refused = || Refusal::Key {
        file: file.to_string(),
        section: entry.section.clone(),
        key: entry.key.clone(),
    };
    // `Memory=` has its own words (this Podman doesn't know it).
    if entry.key == "Memory" && QUADLET_SECTIONS.contains(&entry.section.as_str()) {
        return Err(Refusal::MemoryKey(file.to_string()));
    }
    // Specifiers in [Unit], [Service] and [Install] too.
    if !limits.powers
        && !QUADLET_SECTIONS.contains(&entry.section.as_str())
        && let Some(what) = specifier_power(&entry.key, &entry.value)
    {
        return Err(Refusal::Power {
            file: file.to_string(),
            what,
        });
    }
    match entry.section.as_str() {
        "Unit" if UNIT_KEYS.contains(&entry.key.as_str()) => Ok(()),
        "Service" if SERVICE_KEYS.contains(&entry.key.as_str()) => Ok(()),
        "Install" if INSTALL_KEYS.contains(&entry.key.as_str()) => {
            if entry
                .value
                .split_whitespace()
                .all(|target| INSTALL_TARGETS.contains(&target))
            {
                Ok(())
            } else {
                Err(refused())
            }
        }
        section if QUADLET_SECTIONS.contains(&section) => {
            // The refusals with their own words first, then the
            // allow-list and the powers (`quadlet_power`).
            if REFUSED_CONTAINER_KEYS.contains(&entry.key.as_str()) {
                return Err(refused());
            }
            if entry.key == "PodmanArgs"
                && let Some(arg) = entry.value.split_whitespace().find(|arg| {
                    let arg = arg.trim_matches(|letter: char| letter == '"' || letter == '\'');
                    PODMAN_ARG_PREFIXES
                        .iter()
                        .any(|prefix| arg.starts_with(prefix))
                })
            {
                return Err(Refusal::PodmanArg {
                    file: file.to_string(),
                    arg: arg.to_string(),
                });
            }
            if entry.key == "ServiceName" && !service_name_ok(&entry.value) {
                return Err(Refusal::ServiceName(file.to_string()));
            }
            if let Some(what) = quadlet_power(section, &entry.key, &entry.value, limits) {
                return Err(Refusal::Power {
                    file: file.to_string(),
                    what,
                });
            }
            Ok(())
        }
        _ => Err(refused()),
    }
}

/// A `ServiceName=`: `^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$`, no `..`.
pub fn service_name_ok(name: &str) -> bool {
    let mut letters = name.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name.len() <= 64
        && letters.all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '.' | '-'))
        && !name.contains("..")
}

/// The checks for a quadlet stack's files: the whole stack as it will be on
/// disk, never only the files changed. The files as they will be written
/// (CRLF made LF).
pub fn check_quadlet_files(
    files: &[StackFile],
    limits: &Limits,
) -> Result<Vec<StackFile>, Refusal> {
    for file in files {
        if file.name.ends_with(".build") {
            return Err(Refusal::Build(file.name.clone()));
        }
        if !file_name_ok(&file.name, StackKind::Quadlet) {
            let looks_plain = file
                .name
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphanumeric())
                && !file.name.contains(['/', '\\'])
                && !file.name.contains("..");
            return Err(if looks_plain {
                Refusal::BadKind(file.name.clone())
            } else {
                Refusal::BadName(file.name.clone())
            });
        }
    }
    let files = plain_text(files)?;
    // Kubernetes YAML is a second language with its own ways to the host
    // (volume annotations, device limits, Secret kinds): powers only.
    if !limits.powers
        && let Some(file) = files
            .iter()
            .find(|file| file_kind(&file.name) == Some("kube"))
    {
        return Err(Refusal::Power {
            file: file.name.clone(),
            what: String::from("a .kube file (Kubernetes YAML)"),
        });
    }
    // The YAML each .kube names.
    let owned: Vec<String> = files
        .iter()
        .filter(|file| file_kind(&file.name) == Some("kube"))
        .flat_map(|file| {
            entries(&file.text)
                .into_iter()
                .filter(|entry| entry.section == "Kube" && entry.key == "Yaml")
                .map(|entry| entry.value.trim_start_matches("./").to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    let own_units: Vec<String> = files
        .iter()
        .flat_map(|file| {
            unit_names(
                file_kind(&file.name).unwrap_or(""),
                stem(&file.name),
                &file.text,
            )
        })
        .collect();
    for file in &files {
        let kind = file_kind(&file.name).unwrap_or("");
        if kind == "yaml" {
            if !owned.contains(&file.name) {
                return Err(Refusal::NoYamlOwner(file.name.clone()));
            }
            if let Some(what) = kube_power(&file.text, limits) {
                return Err(Refusal::Power {
                    file: file.name.clone(),
                    what,
                });
            }
            continue;
        }
        if kind == "env" {
            continue;
        }
        if comment_continues(&file.text) {
            return Err(Refusal::CommentContinues(file.name.clone()));
        }
        if denied(stem(&file.name)) {
            return Err(Refusal::Denied(file.name.clone()));
        }
        for unit in unit_names(kind, stem(&file.name), &file.text) {
            if denied(unit.trim_end_matches(".service")) {
                return Err(Refusal::Denied(unit));
            }
        }
        let found = entries(&file.text);
        for entry in &found {
            quadlet_key_ok(&file.name, entry, limits)?;
            // Ordering and dependencies only on this stack's own units and
            // the usual targets: never pulling in or tying to the
            // machine's own services.
            if !limits.powers
                && entry.section == "Unit"
                && DEPENDENCY_KEYS.contains(&entry.key.as_str())
                && let Some(unit) = entry.value.split_whitespace().find(|unit| {
                    !DEPENDENCY_TARGETS.contains(unit) && !own_units.iter().any(|own| own == unit)
                })
            {
                return Err(Refusal::Power {
                    file: file.name.clone(),
                    what: format!("{}={unit}, which isn't a unit of this stack", entry.key),
                });
            }
            // `x.volume`, `x.network`, `x.pod`, `x.image` and `x.build` only
            // of this stack's files.
            let named = match entry.key.as_str() {
                "Volume" | "Network" | "Pod" => entry.value.split(':').next(),
                "Image" => Some(entry.value.as_str()),
                "Mount" => entry.value.split(',').find_map(|pair| {
                    let (name, value) = pair.split_once('=')?;
                    matches!(name.trim(), "source" | "src").then_some(value.trim())
                }),
                _ => None,
            };
            if let Some(named) = named.filter(|_| !limits.powers) {
                let own = |kind: &str| {
                    !named.ends_with(kind) || files.iter().any(|other| other.name == named)
                };
                if !(own(".volume")
                    && own(".network")
                    && own(".pod")
                    && own(".image")
                    && own(".build"))
                {
                    return Err(Refusal::Power {
                        file: file.name.clone(),
                        what: format!("{}={named}, which isn't a file of this stack", entry.key),
                    });
                }
            }
        }
        if kind == "volume" {
            let lines: Vec<(&str, &str)> = found
                .iter()
                .filter(|entry| entry.section == "Volume")
                .map(|entry| (entry.key.as_str(), entry.value.as_str()))
                .collect();
            if let Some(what) = quadlet_volume_power(&lines, limits) {
                return Err(Refusal::Power {
                    file: file.name.clone(),
                    what,
                });
            }
        }
        // A .kube's YAML only from this stack's own folder.
        for yaml in quadlet_values(&file.text, "Kube", "Yaml") {
            let yaml = yaml.trim_start_matches("./");
            if yaml.starts_with('/') || normalise(yaml).is_none() || yaml.contains('/') {
                return Err(Refusal::Power {
                    file: file.name.clone(),
                    what: format!("Yaml={yaml}"),
                });
            }
        }
        if kind == "container" {
            let has = |key: &str| {
                found
                    .iter()
                    .any(|entry| entry.section == "Container" && entry.key == key)
            };
            if has("Pod") && has("Network") {
                return Err(Refusal::NetworkWithPod(file.name.clone()));
            }
        }
        if marked_protected(kind, &file.text)
            || images(kind, &file.text)
                .iter()
                .any(|image| is_protected_image(image))
        {
            return Err(Refusal::Protected);
        }
    }
    if !limits.powers
        && let Some(what) = nested_bind(&bind_mounts(StackKind::Quadlet, &files))
    {
        return Err(Refusal::Power {
            file: String::from("the stack"),
            what,
        });
    }
    Ok(files)
}

/// A path a compose file names that reaches outside its folder.
fn reaches_out(path: &str) -> bool {
    path.starts_with('/') || path.split('/').any(|part| part == "..")
}

/// The `env_file` paths of one service (a path, a list, or `path:` items).
pub fn env_files(value: &Yaml) -> Vec<String> {
    match value {
        Yaml::String(path) => vec![path.clone()],
        Yaml::Array(list) => list
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item["path"].as_str())
                    .map(str::to_string)
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Every service's `env_file` paths in a compose file's text.
pub fn compose_env_files(text: &str) -> Vec<String> {
    let Ok(documents) = YamlLoader::load_from_str(text) else {
        return Vec::new();
    };
    documents
        .iter()
        .filter_map(|document| document["services"].as_hash())
        .flat_map(|services| services.values())
        .flat_map(|service| env_files(&service["env_file"]))
        .collect()
}

/// Compose's own settings a `.env` may set: the command line's `-p`
/// overrides the first, and the second only turns on services of a file
/// that is checked whole.
const DOT_ENV_SETTINGS: [&str; 2] = ["COMPOSE_PROJECT_NAME", "COMPOSE_PROFILES"];

/// The first other `COMPOSE_…` name a `.env` gives a value. Compose takes
/// those from that file as settings for itself (2026-12-26). The whole text
/// is searched: Compose doesn't read the file strictly line by line.
fn compose_setting(text: &str) -> Option<&str> {
    let part_of_name = |c: char| c.is_alphanumeric() || c == '_';
    for line in text.lines() {
        // A comment. One with a quote in it may instead be the end of a
        // value over several lines, so it is still searched.
        if line.trim_start().starts_with('#') && !line.contains(['"', '\'']) {
            continue;
        }
        for (at, _) in line.match_indices("COMPOSE_") {
            if line[..at].chars().next_back().is_some_and(part_of_name) {
                continue;
            }
            let rest = &line[at..];
            let end = rest
                .find(|c: char| !(part_of_name(c) || matches!(c, '.' | '-' | '[' | ']')))
                .unwrap_or(rest.len());
            let name = &rest[..end];
            if !DOT_ENV_SETTINGS.contains(&name) && rest[end..].trim_start().starts_with(['=', ':'])
            {
                return Some(name);
            }
        }
    }
    None
}

/// The checks for a compose stack's files (Docker): `compose.yaml` and
/// `.env` files only; in `.env` no `COMPOSE_…` but [`DOT_ENV_SETTINGS`];
/// no `build`, `include` or
/// `extends`; no `file:` or `env_file` that is absolute or has `..`; no
/// protected image. What decides power over the host takes no `${…}`
/// ([`compose_service_power`]), so a `.env` can't change what is checked.
pub fn check_compose_files(
    files: &[StackFile],
    limits: &Limits,
) -> Result<Vec<StackFile>, Refusal> {
    for file in files {
        if !file_name_ok(&file.name, StackKind::Compose) {
            return Err(if COMPOSE_NAMES.contains(&file.name.as_str()) {
                Refusal::BadKind(file.name.clone())
            } else {
                Refusal::BadName(file.name.clone())
            });
        }
    }
    let files = plain_text(files)?;
    if let Some(name) = files
        .iter()
        .find(|file| file.name == ".env")
        .and_then(|file| compose_setting(&file.text))
    {
        return Err(Refusal::ComposeSetting(name.to_string()));
    }
    let Some(compose) = files.iter().find(|file| file.name == "compose.yaml") else {
        return Err(Refusal::ComposeKey {
            file: "compose.yaml".to_string(),
            key: String::new(),
        });
    };
    let refused = |key: &str| Refusal::ComposeKey {
        file: compose.name.clone(),
        key: key.to_string(),
    };
    if let Some(what) = yaml_trick(&compose.text) {
        return Err(Refusal::YamlTrick {
            file: compose.name.clone(),
            what: what.to_string(),
        });
    }
    let documents = YamlLoader::load_from_str(&compose.text).map_err(|_| refused(""))?;
    // One document only: compose and this check could read others apart.
    if documents.len() != 1 {
        return Err(refused("---"));
    }
    let Some(top) = documents.first().and_then(Yaml::as_hash) else {
        return Err(refused(""));
    };
    for (key, value) in top {
        let Some(key) = key.as_str() else {
            return Err(refused(""));
        };
        if key.starts_with("x-") {
            continue;
        }
        if !COMPOSE_TOP_KEYS.contains(&key) {
            return Err(refused(key));
        }
        // `file:` in a top-level network or volume definition.
        if let Some(entries) = value.as_hash() {
            for (name, definition) in entries {
                if definition["file"].as_str().is_some_and(reaches_out) {
                    return Err(refused("file"));
                }
                let power = match key {
                    "volumes" => {
                        compose_volume_power(name.as_str().unwrap_or(""), definition, limits)
                    }
                    "networks" => {
                        compose_network_power(name.as_str().unwrap_or(""), definition, limits)
                    }
                    _ => None,
                };
                if let Some(what) = power {
                    return Err(Refusal::Power {
                        file: compose.name.clone(),
                        what,
                    });
                }
            }
        }
    }
    let Some(services) = top
        .get(&Yaml::String("services".to_string()))
        .and_then(Yaml::as_hash)
    else {
        return Err(refused("services"));
    };
    for (name, service) in services {
        // Keys that reach outside the stack's own files, named first so
        // the answer says which (the service allow-list refuses them too).
        for key in ["build", "include", "extends"] {
            if !service[key].is_badvalue() {
                return Err(refused(key));
            }
        }
        if let Some(what) = compose_service_power(name.as_str().unwrap_or(""), service, limits) {
            return Err(Refusal::Power {
                file: compose.name.clone(),
                what,
            });
        }
        if env_files(&service["env_file"])
            .iter()
            .any(|path| reaches_out(path))
        {
            return Err(refused("env_file"));
        }
        if service["image"].as_str().is_some_and(is_protected_image) {
            return Err(Refusal::Protected);
        }
    }
    if marked_protected("compose", &compose.text) {
        return Err(Refusal::Protected);
    }
    if !limits.powers {
        let mounts = bind_mounts(StackKind::Compose, &files);
        if let Some(what) = nested_bind(&mounts) {
            return Err(Refusal::Power {
                file: compose.name.clone(),
                what,
            });
        }
        // An env file in a folder a container mounts: the container could
        // change what the next start reads.
        let mounted: Vec<String> = mounts
            .iter()
            .filter_map(|(source, _)| normalise(source))
            .collect();
        for path in compose_env_files(&compose.text) {
            let Some(plain) = normalise(&path) else {
                return Err(refused("env_file"));
            };
            if mounted
                .iter()
                .any(|folder| plain == *folder || plain.starts_with(&format!("{folder}/")))
            {
                return Err(Refusal::Power {
                    file: compose.name.clone(),
                    what: format!("env_file {path} is in a folder a container mounts"),
                });
            }
        }
    }
    Ok(files)
}

/// A new file with the same stem and kind as a quadlet file elsewhere on
/// the machine (`existing`: `stem.kind` and where it is).
pub fn clashes(new: &[StackFile], existing: &[(String, String)]) -> Option<Refusal> {
    new.iter().find_map(|file| {
        existing
            .iter()
            .find(|(name, _)| *name == file.name)
            .map(|(_, place)| Refusal::Clash(file.name.clone(), place.clone()))
    })
}

#[cfg(test)]
#[path = "../stacks_check_tests.rs"]
mod tests;
