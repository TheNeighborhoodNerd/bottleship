//! A compose project as quadlets (containers C3, plan Task 10), pure. The
//! mapping is pinned in the plan's table; anything it doesn't know is
//! refused by name, never guessed. Output order is stable: services by
//! name, keys in the table's order. The files are shown before anything is
//! written, and Ghostship checks them again.

use std::collections::BTreeMap;

use ghostship_proto::stacks::StackFile;
use yaml_rust2::{Yaml, YamlLoader};

use super::words;

/// The converted files, the notes on what changed, and what couldn't be
/// converted (when any, no files).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Converted {
    pub files: Vec<StackFile>,
    pub notes: Vec<String>,
    pub refused: Vec<String>,
}

// ------------------------------------------------------------ variables

/// The project's `.env` file: `KEY=value` lines, quotes taken off.
pub fn read_env(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        out.insert(key.trim().to_string(), value.to_string());
    }
    out
}

/// Fills `${VAR}`, `${VAR:-d}`, `${VAR-d}` and `$VAR` from `env`; `$$` is
/// `$`. Each unset variable without a default is named in `unset`.
pub fn fill(text: &str, env: &BTreeMap<String, String>, unset: &mut Vec<String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    // Compose's letters: it matches names whatever the case, which takes in
    // the long s and the kelvin sign.
    let is_letter = |c: char| c.is_ascii_alphabetic() || matches!(c, '\u{17f}' | '\u{212a}');
    let is_name = |c: char| is_letter(c) || c.is_ascii_digit() || c == '_';
    while i < chars.len() {
        let c = chars[i];
        if c != '$' {
            out.push(c);
            i += 1;
            continue;
        }
        match chars.get(i + 1) {
            Some('$') => {
                out.push('$');
                i += 2;
            }
            Some('{') => {
                let Some(end) = chars[i + 2..].iter().position(|c| *c == '}') else {
                    out.push(c);
                    i += 1;
                    continue;
                };
                let inner: String = chars[i + 2..i + 2 + end].iter().collect();
                let (name, default) = if let Some((name, default)) = inner.split_once(":-") {
                    (name.to_string(), Some(default.to_string()))
                } else if let Some((name, default)) = inner.split_once('-') {
                    (name.to_string(), Some(default.to_string()))
                } else {
                    (inner.clone(), None)
                };
                match (env.get(&name).filter(|value| !value.is_empty()), default) {
                    (Some(value), _) => out.push_str(value),
                    (None, Some(default)) => out.push_str(&default),
                    (None, None) => {
                        if !unset.contains(&name) {
                            unset.push(name);
                        }
                    }
                }
                i += 3 + end;
            }
            Some(next) if is_letter(*next) || *next == '_' => {
                let start = i + 1;
                let mut end = start;
                while end < chars.len() && is_name(chars[end]) {
                    end += 1;
                }
                let name: String = chars[start..end].iter().collect();
                match env.get(&name) {
                    Some(value) => out.push_str(value),
                    None => {
                        if !unset.contains(&name) {
                            unset.push(name);
                        }
                    }
                }
                i = end;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

// ------------------------------------------------------------ helpers

/// An image's full name: Docker Hub's when no registry is named.
pub fn full_image(image: &str) -> String {
    let first = image.split('/').next().unwrap_or("");
    let has_registry =
        image.contains('/') && (first.contains('.') || first.contains(':') || first == "localhost");
    if has_registry {
        image.to_string()
    } else if image.contains('/') {
        format!("docker.io/{image}")
    } else {
        format!("docker.io/library/{image}")
    }
}

/// One word of a command line, quoted when it needs it.
fn quoted(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '\\' | '$' | ';' | '#'));
    if plain {
        word.to_string()
    } else {
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// `KEY=value`, in quotes when the value has spaces or quotes.
fn environment_line(key: &str, value: &str) -> String {
    let pair = format!("{key}={value}");
    if pair
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
    {
        format!(
            "Environment=\"{}\"",
            pair.replace('\\', "\\\\").replace('"', "\\\"")
        )
    } else {
        format!("Environment={pair}")
    }
}

/// A YAML scalar as text (strings, numbers and booleans).
fn scalar(value: &Yaml) -> Option<String> {
    match value {
        Yaml::String(text) | Yaml::Real(text) => Some(text.clone()),
        Yaml::Integer(number) => Some(number.to_string()),
        Yaml::Boolean(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// A list of scalars, or one scalar as a list of one.
fn scalars(value: &Yaml) -> Vec<String> {
    match value {
        Yaml::Array(items) => items.iter().filter_map(scalar).collect(),
        other => scalar(other).into_iter().collect(),
    }
}

/// `key: value` pairs from a map, or `key=value` items from a list.
fn pairs(value: &Yaml) -> Vec<(String, Option<String>)> {
    match value {
        Yaml::Hash(map) => map
            .iter()
            .filter_map(|(key, value)| Some((scalar(key)?, scalar(value))))
            .collect(),
        Yaml::Array(items) => items
            .iter()
            .filter_map(scalar)
            .map(|item| match item.split_once('=') {
                Some((key, value)) => (key.to_string(), Some(value.to_string())),
                None => (item, None),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Seconds from a compose duration (`1m30s`, `90s`, `2h`, `500ms` rounds
/// up); `None` when it isn't one.
pub fn seconds(duration: &str) -> Option<u64> {
    let duration = duration.trim();
    if let Ok(plain) = duration.parse::<u64>() {
        return Some(plain);
    }
    let mut total_ms: u64 = 0;
    let mut number = String::new();
    let mut chars = duration.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let value: u64 = number.parse().ok()?;
        number.clear();
        let unit_ms = match c {
            'h' => 3_600_000,
            'm' if chars.peek() == Some(&'s') => {
                chars.next();
                1
            }
            'm' => 60_000,
            's' => 1_000,
            _ => return None,
        };
        total_ms = total_ms.checked_add(value.checked_mul(unit_ms)?)?;
        any = true;
    }
    if !number.is_empty() || !any {
        return None;
    }
    Some(total_ms.div_ceil(1_000))
}

fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

// ------------------------------------------------------------ services

/// The keys of a service, in the table's order of handling.
const KNOWN_KEYS: &[&str] = &[
    "image",
    "container_name",
    "ports",
    "volumes",
    "environment",
    "env_file",
    "restart",
    "command",
    "entrypoint",
    "user",
    "working_dir",
    "hostname",
    "labels",
    "depends_on",
    "healthcheck",
    "cap_add",
    "cap_drop",
    "devices",
    "tmpfs",
    "sysctls",
    "ulimits",
    "extra_hosts",
    "dns",
    "read_only",
    "security_opt",
    "privileged",
    "shm_size",
    "mem_limit",
    "deploy",
    "network_mode",
    "stop_grace_period",
    "stop_signal",
    "init",
    "group_add",
    "expose",
    "cpus",
    "cpu_shares",
    "mem_reservation",
    "platform",
    "pid",
    "ipc",
    "userns_mode",
    "networks",
    "pull_policy",
    // Ignored, with a note.
    "logging",
    "tty",
    "stdin_open",
    // Refused, by name.
    "build",
    "extends",
    "volumes_from",
    "secrets",
    "configs",
];

/// Refused by name (besides the ones in [`KNOWN_KEYS`]' last group).
const REFUSED_KEYS: &[&str] = &[
    "build",
    "extends",
    "volumes_from",
    "secrets",
    "configs",
    "profiles",
    "runtime",
];

struct Project<'a> {
    project: &'a str,
    stack: &'a str,
    rootless: bool,
    auto_update: bool,
    has_env: bool,
    services: Vec<(String, &'a Yaml)>,
    top_volumes: Option<&'a yaml_rust2::yaml::Hash>,
    top_networks: Option<&'a yaml_rust2::yaml::Hash>,
}

#[derive(Default)]
struct Out {
    /// Each service's sections, by service name.
    containers: BTreeMap<String, Sections>,
    volumes: BTreeMap<String, String>,
    networks: BTreeMap<String, String>,
    default_network: bool,
    env_file: bool,
    notes: Vec<String>,
    refused: Vec<String>,
}

#[derive(Default)]
struct Sections {
    unit: Vec<String>,
    container: Vec<String>,
    service: Vec<String>,
}

impl Project<'_> {
    fn container_name(&self, service: &str) -> String {
        self.services
            .iter()
            .find(|(name, _)| name == service)
            .and_then(|(_, yaml)| yaml["container_name"].as_str().map(str::to_string))
            .unwrap_or_else(|| service.to_string())
    }

    fn volume_name(&self, name: &str) -> String {
        let top = self
            .top_volumes
            .and_then(|map| map.get(&Yaml::String(name.to_string())));
        match top.and_then(|volume| volume["name"].as_str()) {
            Some(given) => given.to_string(),
            None if top.is_some_and(|volume| volume["external"].as_bool() == Some(true)) => {
                name.to_string()
            }
            None => format!("{}_{name}", self.project),
        }
    }

    fn network_name(&self, name: &str) -> String {
        let top = self
            .top_networks
            .and_then(|map| map.get(&Yaml::String(name.to_string())));
        match top.and_then(|network| network["name"].as_str()) {
            Some(given) => given.to_string(),
            None if top.is_some_and(|network| network["external"].as_bool() == Some(true)) => {
                name.to_string()
            }
            None => format!("{}_{name}", self.project),
        }
    }
}

fn volume_line(project: &Project<'_>, out: &mut Out, service: &str, item: &Yaml) {
    let stack = project.stack;
    // Long form.
    if let Yaml::Hash(_) = item {
        let kind = item["type"].as_str().unwrap_or("volume");
        let source = item["source"].as_str().unwrap_or("");
        let Some(target) = item["target"].as_str() else {
            out.refused
                .push(format!("{service}: a volume without a target"));
            return;
        };
        let mut options = Vec::new();
        if item["read_only"].as_bool() == Some(true) {
            options.push("ro".to_string());
        }
        match kind {
            "bind" => {
                if !source.starts_with('/') {
                    out.refused
                        .push(words::convert_relative(source, project.project));
                    return;
                }
                if let Some(label @ ("z" | "Z")) = item["bind"]["selinux"].as_str() {
                    options.push(label.to_string());
                }
                let options = if options.is_empty() {
                    String::new()
                } else {
                    format!(":{}", options.join(","))
                };
                out.containers
                    .entry(service.to_string())
                    .or_default()
                    .container
                    .push(format!("Volume={source}:{target}{options}"));
            }
            "volume" if !source.is_empty() => {
                let file = format!("{stack}-{source}.volume");
                out.volumes
                    .insert(file.clone(), project.volume_name(source));
                let options = if options.is_empty() {
                    String::new()
                } else {
                    format!(":{}", options.join(","))
                };
                out.containers
                    .entry(service.to_string())
                    .or_default()
                    .container
                    .push(format!("Volume={file}:{target}{options}"));
            }
            "volume" => out
                .containers
                .entry(service.to_string())
                .or_default()
                .container
                .push(format!("Volume={target}")),
            "tmpfs" => out
                .containers
                .entry(service.to_string())
                .or_default()
                .container
                .push(format!("Tmpfs={target}")),
            other => out
                .refused
                .push(format!("{service}: volumes of type {other}")),
        }
        return;
    }
    let Some(short) = scalar(item) else {
        return;
    };
    let mut parts = short.splitn(3, ':');
    let source = parts.next().unwrap_or("");
    let line = match (parts.next(), parts.next()) {
        // Only a path inside the container: an anonymous volume.
        (None, _) => format!("Volume={source}"),
        (Some(target), options) => {
            let options = options.map_or(String::new(), |options| format!(":{options}"));
            if source.starts_with('/') {
                format!("Volume={source}:{target}{options}")
            } else if source.starts_with('.') || source.starts_with('~') || source.starts_with('$')
            {
                out.refused
                    .push(words::convert_relative(source, project.project));
                return;
            } else {
                let file = format!("{stack}-{source}.volume");
                out.volumes
                    .insert(file.clone(), project.volume_name(source));
                format!("Volume={file}:{target}{options}")
            }
        }
    };
    out.containers
        .entry(service.to_string())
        .or_default()
        .container
        .push(line);
}

fn port_line(item: &Yaml) -> Option<String> {
    if let Yaml::Hash(_) = item {
        let target = scalar(&item["target"])?;
        let protocol = item["protocol"]
            .as_str()
            .filter(|protocol| *protocol != "tcp");
        let mut line = String::new();
        if let Some(ip) = item["host_ip"].as_str() {
            line.push_str(ip);
            line.push(':');
        }
        if let Some(published) = scalar(&item["published"]) {
            line.push_str(&published);
            line.push(':');
        }
        line.push_str(&target);
        if let Some(protocol) = protocol {
            line.push('/');
            line.push_str(protocol);
        }
        return Some(format!("PublishPort={line}"));
    }
    scalar(item).map(|port| format!("PublishPort={port}"))
}

fn healthcheck(service: &str, check: &Yaml, out: &mut Out) {
    let lines = &mut out
        .containers
        .entry(service.to_string())
        .or_default()
        .container;
    if check["disable"].as_bool() == Some(true) {
        lines.push("HealthCmd=none".into());
        return;
    }
    match &check["test"] {
        Yaml::Array(items) => {
            let words: Vec<String> = items.iter().filter_map(scalar).collect();
            match words.first().map(String::as_str) {
                Some("NONE") => lines.push("HealthCmd=none".into()),
                Some("CMD-SHELL") => lines.push(format!("HealthCmd={}", words[1..].join(" "))),
                Some("CMD") => lines.push(format!(
                    "HealthCmd={}",
                    words[1..]
                        .iter()
                        .map(|word| quoted(word))
                        .collect::<Vec<_>>()
                        .join(" ")
                )),
                _ => lines.push(format!(
                    "HealthCmd={}",
                    words
                        .iter()
                        .map(|word| quoted(word))
                        .collect::<Vec<_>>()
                        .join(" ")
                )),
            }
        }
        other => {
            if let Some(test) = scalar(other) {
                lines.push(format!("HealthCmd={test}"));
            }
        }
    }
    for (key, quadlet) in [
        ("interval", "HealthInterval"),
        ("timeout", "HealthTimeout"),
        ("retries", "HealthRetries"),
        ("start_period", "HealthStartPeriod"),
    ] {
        if let Some(value) = scalar(&check[key]) {
            lines.push(format!("{quadlet}={value}"));
        }
    }
}

fn service(project: &Project<'_>, out: &mut Out, name: &str, yaml: &Yaml) {
    let Some(map) = yaml.as_hash() else {
        out.refused.push(format!("{name}: not a service"));
        return;
    };
    if !name_ok(name) {
        out.refused.push(format!(
            "{name}: a service name Bottleship can't use as a file name"
        ));
        return;
    }
    let get = |key: &str| &yaml[key];
    for key in map.keys().filter_map(Yaml::as_str) {
        if REFUSED_KEYS.contains(&key) {
            out.refused.push(words::convert_refused_key(name, key));
        } else if key.starts_with("x-") || matches!(key, "logging" | "tty" | "stdin_open") {
            out.notes.push(words::convert_ignored(name, key));
        } else if !KNOWN_KEYS.contains(&key) {
            out.refused.push(words::convert_unknown(name, key));
        }
    }
    let sections = out.containers.entry(name.to_string()).or_default();
    sections.unit.push(format!(
        "Description={}",
        ghostship_proto::stacks::files::converted_description(name, project.project)
    ));
    // Image and name.
    match get("image").as_str() {
        Some(image) => {
            let full = full_image(image);
            if full != image {
                let note = words::CONVERT_FULL_IMAGE.to_string();
                if !out.notes.contains(&note) {
                    out.notes.push(note);
                }
            }
            sections.container.push(format!("Image={full}"));
        }
        None => out
            .refused
            .push(format!("{name}: no image (Bottleship never builds images)")),
    }
    let sections = out.containers.entry(name.to_string()).or_default();
    sections
        .container
        .push(format!("ContainerName={}", project.container_name(name)));
    if project.auto_update {
        sections.container.push("AutoUpdate=registry".into());
    }
    if let Some(policy) = get("pull_policy").as_str() {
        sections.container.push(format!("Pull={policy}"));
    }
    // Networks.
    match get("network_mode").as_str() {
        Some("host") => sections.container.push("Network=host".into()),
        Some("none") => sections.container.push("Network=none".into()),
        Some(mode) if mode.starts_with("service:") => {
            let other = &mode["service:".len()..];
            if project.services.iter().any(|(service, _)| service == other) {
                sections
                    .container
                    .push(format!("Network={other}.container"));
                sections.unit.push(format!("Requires={other}.service"));
                sections.unit.push(format!("After={other}.service"));
            } else {
                out.refused.push(words::convert_refused_key(name, mode));
            }
        }
        Some(mode) => out.refused.push(words::convert_refused_key(
            name,
            &format!("network_mode: {mode}"),
        )),
        None => {
            let given: Vec<String> = match get("networks") {
                Yaml::Hash(map) => map.keys().filter_map(scalar).collect(),
                other => scalars(other),
            };
            if given.is_empty() || given.iter().all(|network| network == "default") {
                out.default_network = true;
                sections
                    .container
                    .push(format!("Network={}.network", project.stack));
            } else {
                for network in given {
                    if network == "default" {
                        out.default_network = true;
                        sections
                            .container
                            .push(format!("Network={}.network", project.stack));
                        continue;
                    }
                    let file = format!("{}-{network}.network", project.stack);
                    sections.container.push(format!("Network={file}"));
                    out.networks.insert(file, project.network_name(&network));
                }
            }
        }
    }
    let sections = out.containers.entry(name.to_string()).or_default();
    for port in get("ports")
        .as_vec()
        .into_iter()
        .flatten()
        .filter_map(port_line)
    {
        sections.container.push(port);
    }
    for item in get("volumes").as_vec().cloned().unwrap_or_default() {
        volume_line(project, out, name, &item);
    }
    let sections = out.containers.entry(name.to_string()).or_default();
    for (key, value) in pairs(get("environment")) {
        // A bare name takes its value from the project's .env.
        if let Some(value) = value {
            sections.container.push(environment_line(&key, &value));
        }
    }
    for file in match get("env_file") {
        Yaml::Array(items) => items
            .iter()
            .filter_map(|item| scalar(item).or_else(|| item["path"].as_str().map(str::to_string)))
            .collect(),
        Yaml::Hash(_) => get("env_file")["path"]
            .as_str()
            .map(str::to_string)
            .into_iter()
            .collect(),
        other => scalars(other),
    } {
        if file == ".env" || file == "./.env" {
            if project.has_env {
                out.env_file = true;
                sections
                    .container
                    .push(format!("EnvironmentFile=./{}.env", project.stack));
            } else {
                out.refused.push(words::convert_env_file_name(&file));
            }
        } else if file.starts_with('/') {
            sections.container.push(format!("EnvironmentFile={file}"));
        } else {
            out.refused.push(words::convert_env_file_name(&file));
        }
    }
    match get("restart").as_str() {
        Some("always" | "unless-stopped") => sections.service.push("Restart=always".into()),
        Some(policy) if policy.starts_with("on-failure") => {
            sections.service.push("Restart=on-failure".into())
        }
        _ => {}
    }
    match get("command") {
        Yaml::Array(items) => sections.container.push(format!(
            "Exec={}",
            items
                .iter()
                .filter_map(scalar)
                .map(|word| quoted(&word))
                .collect::<Vec<_>>()
                .join(" ")
        )),
        other => {
            if let Some(command) = scalar(other) {
                sections.container.push(format!("Exec={command}"));
            }
        }
    }
    match get("entrypoint") {
        Yaml::Array(items) => sections.container.push(format!(
            "Entrypoint={}",
            items
                .iter()
                .filter_map(scalar)
                .map(|word| quoted(&word))
                .collect::<Vec<_>>()
                .join(" ")
        )),
        other => {
            if let Some(entrypoint) = scalar(other) {
                sections.container.push(format!("Entrypoint={entrypoint}"));
            }
        }
    }
    for (key, quadlet) in [
        ("user", "User"),
        ("working_dir", "WorkingDir"),
        ("hostname", "HostName"),
    ] {
        if let Some(value) = scalar(get(key)) {
            sections.container.push(format!("{quadlet}={value}"));
        }
    }
    for (key, value) in pairs(get("labels")) {
        sections
            .container
            .push(format!("Label={key}={}", value.unwrap_or_default()));
    }
    for (key, quadlet) in [
        ("cap_add", "AddCapability"),
        ("cap_drop", "DropCapability"),
        ("devices", "AddDevice"),
        ("tmpfs", "Tmpfs"),
        ("dns", "DNS"),
        ("group_add", "GroupAdd"),
        ("expose", "ExposeHostPort"),
    ] {
        for value in scalars(get(key)) {
            sections.container.push(format!("{quadlet}={value}"));
        }
    }
    for (key, value) in pairs(get("sysctls")) {
        sections
            .container
            .push(format!("Sysctl={key}={}", value.unwrap_or_default()));
    }
    if let Some(limits) = get("ulimits").as_hash() {
        for (key, value) in limits {
            let Some(key) = scalar(key) else { continue };
            let limit = match value {
                Yaml::Hash(_) => match (scalar(&value["soft"]), scalar(&value["hard"])) {
                    (Some(soft), Some(hard)) => format!("{soft}:{hard}"),
                    (Some(one), None) | (None, Some(one)) => one,
                    (None, None) => continue,
                },
                other => match scalar(other) {
                    Some(one) => one,
                    None => continue,
                },
            };
            sections.container.push(format!("Ulimit={key}={limit}"));
        }
    }
    match get("extra_hosts") {
        Yaml::Hash(map) => {
            for (host, address) in map {
                if let (Some(host), Some(address)) = (scalar(host), scalar(address)) {
                    sections.container.push(format!("AddHost={host}:{address}"));
                }
            }
        }
        other => {
            for host in scalars(other) {
                sections
                    .container
                    .push(format!("AddHost={}", host.replacen('=', ":", 1)));
            }
        }
    }
    if get("read_only").as_bool() == Some(true) {
        sections.container.push("ReadOnly=true".into());
    }
    for option in scalars(get("security_opt")) {
        if option == "no-new-privileges:true" || option == "no-new-privileges" {
            sections.container.push("NoNewPrivileges=true".into());
        } else {
            sections
                .container
                .push(format!("PodmanArgs=--security-opt={option}"));
        }
    }
    if get("privileged").as_bool() == Some(true) {
        sections.container.push("PodmanArgs=--privileged".into());
    }
    if let Some(size) = scalar(get("shm_size")) {
        sections.container.push(format!("ShmSize={size}"));
    }
    let deploy_memory = scalar(&get("deploy")["resources"]["limits"]["memory"]);
    if let Some(memory) = scalar(get("mem_limit")).or(deploy_memory) {
        sections
            .container
            .push(format!("PodmanArgs=--memory={memory}"));
    }
    if let Some(deploy) = get("deploy").as_hash() {
        let only_memory = deploy.len() == 1
            && get("deploy")["resources"]
                .as_hash()
                .is_some_and(|resources| resources.len() == 1)
            && get("deploy")["resources"]["limits"]
                .as_hash()
                .is_some_and(|limits| limits.len() == 1)
            && scalar(&get("deploy")["resources"]["limits"]["memory"]).is_some();
        if !only_memory {
            out.refused.push(words::convert_refused_key(name, "deploy"));
        }
    }
    let sections = out.containers.entry(name.to_string()).or_default();
    for (key, flag) in [
        ("cpus", "--cpus"),
        ("cpu_shares", "--cpu-shares"),
        ("mem_reservation", "--memory-reservation"),
        ("platform", "--platform"),
    ] {
        if let Some(value) = scalar(get(key)) {
            sections
                .container
                .push(format!("PodmanArgs={flag}={value}"));
        }
    }
    if get("pid").as_str() == Some("host") {
        sections.container.push("PodmanArgs=--pid=host".into());
    }
    if get("ipc").as_str() == Some("host") {
        sections.container.push("PodmanArgs=--ipc=host".into());
    }
    match get("userns_mode").as_str() {
        Some("keep-id") if project.rootless => sections.container.push("UserNS=keep-id".into()),
        Some(mode) => out.refused.push(words::convert_refused_key(
            name,
            &format!("userns_mode: {mode}"),
        )),
        None => {}
    }
    let sections = out.containers.entry(name.to_string()).or_default();
    if let Some(grace) = scalar(get("stop_grace_period")) {
        match seconds(&grace) {
            Some(seconds) => sections.container.push(format!("StopTimeout={seconds}")),
            None => out.refused.push(words::convert_refused_key(
                name,
                &format!("stop_grace_period: {grace}"),
            )),
        }
    }
    let sections = out.containers.entry(name.to_string()).or_default();
    if let Some(signal) = scalar(get("stop_signal")) {
        sections.container.push(format!("StopSignal={signal}"));
    }
    if get("init").as_bool() == Some(true) {
        sections.container.push("RunInit=true".into());
    }
    if !get("healthcheck").is_badvalue() {
        healthcheck(name, get("healthcheck"), out);
    }
}

fn depends(project: &Project<'_>, out: &mut Out, name: &str, yaml: &Yaml) {
    let mut list: Vec<(String, String)> = Vec::new();
    match &yaml["depends_on"] {
        Yaml::Hash(map) => {
            for (other, how) in map {
                let Some(other) = scalar(other) else { continue };
                let condition = how["condition"]
                    .as_str()
                    .unwrap_or("service_started")
                    .to_string();
                list.push((other, condition));
            }
        }
        other => list.extend(
            scalars(other)
                .into_iter()
                .map(|other| (other, "service_started".into())),
        ),
    }
    for (other, condition) in list {
        let found = project
            .services
            .iter()
            .find(|(service, _)| *service == other);
        let Some((_, other_yaml)) = found else {
            out.refused.push(words::convert_refused_key(
                name,
                &format!("depends_on: {other}"),
            ));
            continue;
        };
        match condition.as_str() {
            "service_started" => {}
            "service_healthy" => {
                if other_yaml["healthcheck"].is_badvalue() {
                    out.refused.push(words::convert_no_healthcheck(&other));
                    continue;
                }
                let line = "Notify=healthy".to_string();
                let lines = &mut out.containers.entry(other.clone()).or_default().container;
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
            other_condition => {
                out.refused.push(words::convert_refused_key(
                    name,
                    &format!("depends_on condition {other_condition}"),
                ));
                continue;
            }
        }
        let unit = &mut out.containers.entry(name.to_string()).or_default().unit;
        unit.push(format!("Requires={other}.service"));
        unit.push(format!("After={other}.service"));
    }
}

fn file_text(project: &str, sections: &[(&str, &[String])]) -> String {
    let mut text = format!("{}\n", words::convert_header(project));
    for (section, lines) in sections {
        if lines.is_empty() {
            continue;
        }
        text.push_str(&format!("\n[{section}]\n"));
        for line in *lines {
            // systemd reads `%` as a specifier: values are kept as written.
            match line.split_once('=') {
                Some((key, value)) => {
                    text.push_str(key);
                    text.push('=');
                    text.push_str(&value.replace('%', "%%"));
                }
                None => text.push_str(line),
            }
            text.push('\n');
        }
    }
    text
}

/// Converts `compose` (the project `project`'s compose file, with its
/// `.env` text when it has one) into the quadlet stack `stack`.
pub fn convert(
    project: &str,
    stack: &str,
    compose: &str,
    env: Option<&str>,
    rootless: bool,
    auto_update: bool,
) -> Converted {
    let mut unset = Vec::new();
    let filled = fill(compose, &read_env(env.unwrap_or("")), &mut unset);
    let mut refused: Vec<String> = unset
        .iter()
        .map(|name| words::convert_unset(name))
        .collect();
    let documents = match YamlLoader::load_from_str(&filled) {
        Ok(documents) => documents,
        Err(error) => {
            refused.push(format!("compose file: {error}"));
            return Converted {
                refused,
                ..Converted::default()
            };
        }
    };
    let Some(document) = documents.first() else {
        refused.push("compose file: empty".into());
        return Converted {
            refused,
            ..Converted::default()
        };
    };
    let mut notes = Vec::new();
    for key in document
        .as_hash()
        .map(|map| map.keys().filter_map(Yaml::as_str).collect::<Vec<_>>())
        .unwrap_or_default()
    {
        match key {
            "services" | "volumes" | "networks" | "name" => {}
            "version" => notes.push(words::convert_ignored("compose file", key)),
            key if key.starts_with("x-") => notes.push(words::convert_ignored("compose file", key)),
            "include" | "secrets" | "configs" => {
                refused.push(words::convert_refused_key("compose file", key))
            }
            other => refused.push(words::convert_unknown("compose file", other)),
        }
    }
    let mut services: Vec<(String, &Yaml)> = document["services"]
        .as_hash()
        .map(|map| {
            map.iter()
                .filter_map(|(name, service)| Some((scalar(name)?, service)))
                .collect()
        })
        .unwrap_or_default();
    services.sort_by(|a, b| a.0.cmp(&b.0));
    if services.is_empty() {
        refused.push("compose file: no services".into());
    }
    let context = Project {
        project,
        stack,
        rootless,
        auto_update,
        has_env: env.is_some(),
        services: services.clone(),
        top_volumes: document["volumes"].as_hash(),
        top_networks: document["networks"].as_hash(),
    };
    let mut out = Out {
        notes,
        refused,
        ..Out::default()
    };
    for (name, yaml) in &services {
        service(&context, &mut out, name, yaml);
    }
    for (name, yaml) in &services {
        depends(&context, &mut out, name, yaml);
    }
    if !out.refused.is_empty() {
        return Converted {
            files: Vec::new(),
            notes: out.notes,
            refused: out.refused,
        };
    }
    let wanted_by = if rootless {
        "default.target"
    } else {
        "multi-user.target"
    };
    let install = vec![format!("WantedBy={wanted_by}")];
    let mut files = Vec::new();
    for (name, sections) in &out.containers {
        files.push(StackFile {
            name: format!("{name}.container"),
            text: file_text(
                project,
                &[
                    ("Unit", &sections.unit),
                    ("Container", &sections.container),
                    ("Service", &sections.service),
                    ("Install", &install),
                ],
            ),
        });
    }
    if out.default_network {
        files.push(StackFile {
            name: format!("{stack}.network"),
            text: file_text(
                project,
                &[("Network", &[format!("NetworkName={project}_default")])],
            ),
        });
    }
    for (file, network) in &out.networks {
        files.push(StackFile {
            name: file.clone(),
            text: file_text(project, &[("Network", &[format!("NetworkName={network}")])]),
        });
    }
    for (file, volume) in &out.volumes {
        files.push(StackFile {
            name: file.clone(),
            text: file_text(project, &[("Volume", &[format!("VolumeName={volume}")])]),
        });
    }
    if out.env_file
        && let Some(env) = env
    {
        files.push(StackFile {
            name: format!("{stack}.env"),
            text: env.to_string(),
        });
    }
    Converted {
        files,
        notes: out.notes,
        refused: Vec::new(),
    }
}

#[cfg(test)]
#[path = "convert_tests.rs"]
mod tests;
