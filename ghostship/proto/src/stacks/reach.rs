//! What a stack's files hand to a container: folders of the machine, volumes
//! by name and other containers' volumes. [`super::powers`] says what a
//! machine allows; this only lists what is asked, also with `stack_powers`,
//! so that Ghostship can keep its own data out of it.

use yaml_rust2::{Yaml, YamlLoader};

use super::files::{entries, file_kind, stem};
use super::powers::{device_elsewhere, normalise};
use super::{StackFile, StackKind};

/// One thing a file hands over.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// A folder or file of the machine: absolute, or starting `.`, from the
    /// stack's own folder.
    Path(String),
    /// A volume, by the name the engine knows it by.
    Volume(String),
    /// Another container, for all it mounts.
    Container(String),
}

/// Folders of the engines that hold what their volumes hold.
const ENGINE_FOLDERS: [&str; 7] = [
    "/var",
    "/var/lib",
    "/var/lib/docker",
    "/var/lib/docker/volumes",
    "/var/lib/containers",
    "/var/lib/containers/storage",
    "/var/lib/containers/storage/volumes",
];

/// Whether this folder is the whole machine or one that holds an engine's
/// volumes, as far as its name tells. Ghostship's data may be in it.
pub fn holds_engine_data(path: &str) -> bool {
    let Some(plain) = normalise(path) else {
        return false;
    };
    plain == "/"
        || ENGINE_FOLDERS.contains(&plain.as_str())
        // A user's own Podman.
        || [
            "/.local/share/containers",
            "/.local/share/containers/storage",
            "/.local/share/containers/storage/volumes",
        ]
        .iter()
        .any(|end| plain.ends_with(end))
}

/// Everything the files of the stack named `stack` hand over, each with the
/// file that says so. What only systemd or Compose fill in (`%h`, `~`, `$`)
/// isn't listed: it can't be told here.
pub fn reaches(kind: StackKind, stack: &str, files: &[StackFile]) -> Vec<(String, Reach)> {
    let mut found = Vec::new();
    for file in files {
        let mut add = |reach: Reach| found.push((file.name.clone(), reach));
        match (kind, file_kind(&file.name)) {
            (StackKind::Compose, Some("compose")) => compose(stack, &file.text, &mut add),
            (StackKind::Quadlet, Some("yaml")) => kube(&file.text, &mut add),
            (StackKind::Quadlet, Some("env") | Some("compose") | None) => {}
            (StackKind::Quadlet, Some(kind)) => quadlet(kind, file, files, &mut add),
            (StackKind::Compose, _) => {}
        }
    }
    found.sort();
    found.dedup();
    found
}

/// A source that may be a folder or a volume's name.
fn source(value: &str) -> Option<Reach> {
    if value.is_empty() || value.contains(['%', '$']) || value.starts_with('~') {
        None
    } else if value.starts_with('/') || value.starts_with('.') {
        Some(Reach::Path(value.to_string()))
    } else {
        Some(Reach::Volume(value.to_string()))
    }
}

/// A value that is always a path: a relative one starts `./`.
fn path(value: &str) -> Option<Reach> {
    if value.is_empty() || value.contains(['%', '$']) || value.starts_with('~') {
        None
    } else if value.starts_with('/') || value.starts_with('.') {
        Some(Reach::Path(value.to_string()))
    } else {
        Some(Reach::Path(format!("./{value}")))
    }
}

/// The folders a list of mount options names (an overlay's own).
fn option_paths(options: &str, add: &mut impl FnMut(Reach)) {
    for option in options.split(',') {
        for key in ["upperdir=", "workdir=", "lowerdir="] {
            if let Some(value) = option.trim().strip_prefix(key) {
                value.split(':').filter_map(path).for_each(&mut *add);
            }
        }
    }
}

/// `source:destination[:options]` of `Volume=` or `-v`. One field alone is a
/// path in the container. A `.volume` name is left to the caller.
fn volume(value: &str, add: &mut impl FnMut(Reach)) -> Option<String> {
    let mut fields = value.split(':');
    let from = fields.next().unwrap_or_default();
    fields.next()?;
    if let Some(options) = fields.next() {
        option_paths(options, add);
    }
    if from.ends_with(".volume") && !from.starts_with(['/', '.']) {
        return Some(from.to_string());
    }
    source(from).into_iter().for_each(add);
    None
}

/// `type=…,source=…` of `Mount=` or `--mount`. A `.volume` name is left to
/// the caller.
fn mount(value: &str, add: &mut impl FnMut(Reach)) -> Option<String> {
    let value = value.replace(['"', '\''], "");
    let pairs: Vec<(&str, &str)> = value
        .split(',')
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (name.trim(), value.trim())
        })
        .collect();
    let kind = pairs
        .iter()
        .rev()
        .find(|(name, _)| *name == "type")
        .map_or("volume", |(_, value)| *value);
    for (name, from) in &pairs {
        if !matches!(*name, "source" | "src") {
            continue;
        }
        let from = *from;
        match kind {
            "image" | "tmpfs" | "devpts" => {}
            // What the pattern matches is inside the folder before it.
            "glob" => {
                let plain: Vec<&str> = from
                    .split('/')
                    .take_while(|part| !part.contains(['*', '?', '[']))
                    .collect();
                path(&plain.join("/")).into_iter().for_each(&mut *add);
            }
            _ if from.ends_with(".volume") && !from.starts_with(['/', '.']) => {
                return Some(from.to_string());
            }
            _ => source(from).into_iter().for_each(&mut *add),
        }
    }
    None
}

/// The options of `podman run` or `pod create` that hand something over, in
/// `PodmanArgs=` or `GlobalArgs=`.
fn arguments(line: &str, add: &mut impl FnMut(Reach)) {
    let line = line.replace(['"', '\''], "");
    let mut words = line.split_whitespace();
    while let Some(word) = words.next() {
        let (option, attached) = match word.split_once('=') {
            Some((option, value)) if option.starts_with('-') => (option, Some(value)),
            // `-v/a:/b`.
            _ if word.starts_with("-v") && word.len() > 2 => ("-v", Some(&word[2..])),
            _ => (word, None),
        };
        if !matches!(
            option,
            "-v" | "--volume" | "--mount" | "--volumes-from" | "--env-file"
        ) {
            continue;
        }
        let Some(value) = attached.or_else(|| words.next()) else {
            break;
        };
        // A `.volume` name isn't filled in here: it is the name as written.
        let named = match option {
            "-v" | "--volume" => volume(value, add),
            "--mount" => mount(value, add),
            "--volumes-from" => {
                let name = value.split(':').next().unwrap_or_default();
                add(Reach::Container(name.to_string()));
                None
            }
            _ => {
                path(value).into_iter().for_each(&mut *add);
                None
            }
        };
        if let Some(name) = named {
            add(Reach::Volume(name));
        }
    }
}

/// The name of the volume a `.volume` file makes.
fn volume_name(file: &StackFile) -> String {
    super::files::quadlet_value(&file.text, "Volume", "VolumeName")
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("systemd-{}", stem(&file.name)))
}

fn quadlet(kind: &str, file: &StackFile, files: &[StackFile], add: &mut impl FnMut(Reach)) {
    if kind == "volume" {
        add(Reach::Volume(volume_name(file)));
    }
    let lines = entries(&file.text);
    // Podman takes the last line of a key, without the quotes around it.
    let last = |key: &str| {
        lines
            .iter()
            .rev()
            .find(|entry| entry.section == "Volume" && entry.key == key)
            .map_or("", |entry| entry.value.trim_matches('"'))
    };
    let (of_type, options) = (last("Type"), last("Options"));
    // `PodmanArgs=` can set both again.
    let set_again = lines.iter().any(|entry| {
        entry.section == "Volume"
            && entry.key == "PodmanArgs"
            && (entry.value.contains("type=") || entry.value.contains("bind"))
    });
    for entry in &lines {
        let value = entry.value.trim_matches('"');
        let named = match (entry.section.as_str(), entry.key.as_str()) {
            ("Container" | "Pod" | "Build", "Volume") => volume(value, add),
            ("Container" | "Pod" | "Build", "Mount") => mount(value, add),
            ("Container", "Rootfs") => {
                let folder = value.split(':').next().unwrap_or_default();
                path(folder).into_iter().for_each(&mut *add);
                None
            }
            ("Container", "EnvironmentFile") | ("Kube", "ConfigMap" | "Yaml") => {
                path(value).into_iter().for_each(&mut *add);
                None
            }
            ("Volume", "Device")
                if value.starts_with(['/', '.'])
                    && (set_again || !device_elsewhere(value, of_type, options)) =>
            {
                path(value).into_iter().for_each(&mut *add);
                None
            }
            ("Volume", "Options") => {
                option_paths(value, add);
                None
            }
            ("Volume", "PodmanArgs") => {
                let words = value.replace(['"', '\''], "");
                for word in words.split([' ', '\t', ',']) {
                    if let Some((_, device)) = word.split_once("device=") {
                        source(device)
                            .filter(|found| matches!(found, Reach::Path(_)))
                            .into_iter()
                            .for_each(&mut *add);
                    }
                }
                None
            }
            (_, "PodmanArgs" | "GlobalArgs") => {
                arguments(value, add);
                None
            }
            _ => None,
        };
        // The volume of a `.volume` file: this stack's own says its name
        // itself; another's is taken to have quadlet's.
        if let Some(name) = named
            && !files.iter().any(|other| other.name == name)
        {
            add(Reach::Volume(format!("systemd-{}", stem(&name))));
        }
    }
}

/// A key of a mapping, whatever its case (Podman reads it so).
fn field<'a>(value: &'a Yaml, name: &str) -> Option<&'a Yaml> {
    value.as_hash()?.iter().find_map(|(key, value)| {
        key.as_str()
            .is_some_and(|key| key.eq_ignore_ascii_case(name))
            .then_some(value)
    })
}

/// A Kubernetes file's `hostPath`, claimed volumes and borrowed volumes.
fn kube(text: &str, add: &mut impl FnMut(Reach)) {
    fn walk(value: &Yaml, add: &mut impl FnMut(Reach)) {
        match value {
            Yaml::Array(items) => items.iter().for_each(|item| walk(item, add)),
            Yaml::Hash(pairs) => {
                for (key, inner) in pairs {
                    let key = key.as_str().unwrap_or_default();
                    if key.eq_ignore_ascii_case("hostPath") {
                        if let Some(from) = field(inner, "path").and_then(Yaml::as_str) {
                            path(from).into_iter().for_each(&mut *add);
                        }
                    } else if key.eq_ignore_ascii_case("persistentVolumeClaim") {
                        if let Some(name) = field(inner, "claimName").and_then(Yaml::as_str) {
                            add(Reach::Volume(name.to_string()));
                        }
                    } else if key.starts_with("io.podman.annotations.volumes-from") {
                        for other in inner.as_str().unwrap_or_default().split(';') {
                            let name = other.split(':').next().unwrap_or_default();
                            if !name.is_empty() {
                                add(Reach::Container(name.to_string()));
                            }
                        }
                    }
                    walk(inner, add);
                }
            }
            _ => {}
        }
    }
    for document in YamlLoader::load_from_str(text).unwrap_or_default() {
        if field(&document, "kind").and_then(Yaml::as_str) == Some("PersistentVolumeClaim")
            && let Some(name) = field(&document, "metadata")
                .and_then(|metadata| field(metadata, "name"))
                .and_then(Yaml::as_str)
        {
            add(Reach::Volume(name.to_string()));
        }
        walk(&document, add);
    }
}

/// The name of the volume a compose file's `volumes:` entry stands for.
fn compose_volume_name(stack: &str, key: &str, declared: &Yaml) -> String {
    let external = &declared["external"];
    declared["name"]
        .as_str()
        .or_else(|| external["name"].as_str())
        .map_or_else(
            || {
                if external.as_bool() == Some(true) {
                    key.to_string()
                } else {
                    format!("{stack}_{key}")
                }
            },
            str::to_string,
        )
}

/// One string or a list of strings and `{path: …}`.
fn paths(value: &Yaml, add: &mut impl FnMut(Reach)) {
    let one = |item: &Yaml| {
        item.as_str()
            .or_else(|| item["path"].as_str())
            .and_then(path)
    };
    match value {
        Yaml::Array(items) => items.iter().filter_map(one).for_each(add),
        other => one(other).into_iter().for_each(add),
    }
}

fn compose(stack: &str, text: &str, add: &mut impl FnMut(Reach)) {
    for document in YamlLoader::load_from_str(text).unwrap_or_default() {
        let declared = &document["volumes"];
        // A service's volume by its key under the top `volumes:`.
        let named = |key: &str| compose_volume_name(stack, key, &declared[key]);
        for service in document["services"]
            .as_hash()
            .into_iter()
            .flat_map(|services| services.values())
        {
            for item in service["volumes"].as_vec().into_iter().flatten() {
                let reach = match item.as_str() {
                    Some(short) => {
                        let mut fields = short.split(':');
                        let from = fields.next().unwrap_or_default();
                        // One field alone is a path in the container.
                        if fields.next().is_none() {
                            continue;
                        }
                        if let Some(options) = fields.next() {
                            option_paths(options, add);
                        }
                        source(from)
                    }
                    None => match (item["type"].as_str(), item["source"].as_str()) {
                        (Some("bind"), Some(from)) => path(from),
                        (Some("volume") | None, Some(from)) => source(from),
                        _ => None,
                    },
                };
                match reach {
                    Some(Reach::Volume(key)) => add(Reach::Volume(named(&key))),
                    Some(other) => add(other),
                    None => {}
                }
            }
            for other in service["volumes_from"].as_vec().into_iter().flatten() {
                // A service of this stack otherwise.
                if let Some(name) = other
                    .as_str()
                    .and_then(|other| other.strip_prefix("container:"))
                {
                    let name = name.split(':').next().unwrap_or_default();
                    add(Reach::Container(name.to_string()));
                }
            }
            paths(&service["env_file"], add);
        }
        for (key, volume) in declared.as_hash().into_iter().flatten() {
            let Some(key) = key.as_str() else { continue };
            add(Reach::Volume(compose_volume_name(stack, key, volume)));
            let options = &volume["driver_opts"];
            let mounted = options["o"].as_str().unwrap_or_default();
            option_paths(mounted, add);
            let device = options["device"].as_str().unwrap_or_default();
            let of_type = options["type"].as_str().unwrap_or_default();
            // `//server/share` is on another machine, unless it is bound.
            if !device_elsewhere(device, of_type, mounted) && device.starts_with(['/', '.']) {
                path(device).into_iter().for_each(&mut *add);
            }
        }
        for section in ["secrets", "configs"] {
            for item in document[section]
                .as_hash()
                .into_iter()
                .flat_map(|items| items.values())
            {
                if let Some(found) = item["file"].as_str().and_then(path) {
                    add(found);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../stacks_reach_tests.rs"]
mod tests;
