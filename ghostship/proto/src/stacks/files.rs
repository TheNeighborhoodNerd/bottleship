//! What a stack's files say, read the same way on both sides: the units a
//! quadlet file makes, its host folder mounts, and the SELinux warnings they
//! earn. Ghostship sends the results; Bottleship previews an edit with the
//! same code before anything is written.

use yaml_rust2::{Yaml, YamlLoader};

use super::{MAX_WARNINGS, StackKind, StackWarning, WarningKind};

/// Compose file names, in the order Docker and Podman look for them.
pub const COMPOSE_NAMES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

/// Quadlet file endings Bottleship lists, and the kind each is.
const QUADLET_ENDINGS: [(&str, &str); 7] = [
    (".container", "container"),
    (".pod", "pod"),
    (".network", "network"),
    (".volume", "volume"),
    (".kube", "kube"),
    (".image", "image"),
    // Listed so it can be shown, never written: images are never built
    // from source.
    (".build", "build"),
];

/// A file's kind by its name, or `None` when it isn't part of a stack.
/// `.env` files and the YAML a `.kube` names are listed with their stack.
pub fn file_kind(name: &str) -> Option<&'static str> {
    if COMPOSE_NAMES.contains(&name) {
        return Some("compose");
    }
    if let Some((_, kind)) = QUADLET_ENDINGS
        .iter()
        .find(|(ending, _)| name.len() > ending.len() && name.ends_with(ending))
    {
        return Some(kind);
    }
    if name.ends_with(".env") {
        return Some("env");
    }
    if name.ends_with(".yaml") || name.ends_with(".yml") {
        return Some("yaml");
    }
    None
}

/// The name without its quadlet ending.
pub fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// One `key=value` line of a quadlet file, with its section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub section: String,
    pub key: String,
    pub value: String,
}

/// Every key of a quadlet file, in order: `[Section]` lines, `#` and `;`
/// comments, continued lines (`\` at the end) joined before reading. The
/// one reader of quadlet text: the checks, the deny list, protection and
/// what is shown all use it. (A comment line that would join or be joined
/// is refused by the checks, since readers differ on it.)
pub fn entries(text: &str) -> Vec<Entry> {
    let mut lines: Vec<String> = Vec::new();
    let mut joined = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if joined.is_empty() && (line.starts_with('#') || line.starts_with(';')) {
            continue;
        }
        if let Some(rest) = line.strip_suffix('\\') {
            joined.push_str(rest);
            joined.push(' ');
            continue;
        }
        joined.push_str(line);
        lines.push(std::mem::take(&mut joined));
    }
    if !joined.is_empty() {
        lines.push(joined);
    }
    let mut out = Vec::new();
    let mut section = String::new();
    for line in &lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name.trim().to_string();
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        out.push(Entry {
            section: section.clone(),
            key: key.trim().to_string(),
            value: value.trim().to_string(),
        });
    }
    out
}

/// Whether a comment line ends in `\`, or one sits inside a continued line:
/// systemd and other readers differ on these, so they are refused.
pub fn comment_continues(text: &str) -> bool {
    let mut joining = false;
    for raw in text.lines() {
        let line = raw.trim();
        let comment = line.starts_with('#') || line.starts_with(';');
        if comment && (joining || line.ends_with('\\')) {
            return true;
        }
        joining = line.ends_with('\\');
    }
    false
}

/// Every value of `key` in `[section]` of a quadlet (INI style) file, in
/// order, read by [`entries`].
pub fn quadlet_values(text: &str, section: &str, key: &str) -> Vec<String> {
    entries(text)
        .into_iter()
        .filter(|entry| entry.section == section && entry.key == key)
        .map(|entry| entry.value)
        .collect()
}

/// The value Podman takes for a key that has one: the last line's, without
/// the quotes around it (`Lookup`, Podman 5.4.2).
pub fn quadlet_value(text: &str, section: &str, key: &str) -> Option<String> {
    quadlet_values(text, section, key)
        .pop()
        .map(|value| value.trim_matches('"').to_string())
}

/// The section of a quadlet file's kind (`[Container]` for `.container`).
fn section_of(kind: &str) -> &'static str {
    match kind {
        "container" => "Container",
        "pod" => "Pod",
        "network" => "Network",
        "volume" => "Volume",
        "kube" => "Kube",
        "image" => "Image",
        "build" => "Build",
        _ => "",
    }
}

/// The systemd units a quadlet file makes (pinned, spec section 4):
/// `.container` gives `<stem>.service` (or its `ServiceName=`), `.pod`
/// `<stem>-pod.service`, `.network`, `.volume`, `.image` and `.build`
/// `<stem>-<kind>.service`, `.kube` `<stem>.service`. Other files make none.
pub fn unit_names(kind: &str, stem: &str, text: &str) -> Vec<String> {
    let section = section_of(kind);
    if section.is_empty() {
        return Vec::new();
    }
    if let Some(name) = quadlet_value(text, section, "ServiceName")
        && !name.is_empty()
    {
        return vec![format!("{name}.service")];
    }
    let unit = match kind {
        "container" | "kube" => format!("{stem}.service"),
        _ => format!("{stem}-{kind}.service"),
    };
    vec![unit]
}

/// A source that is a host folder rather than a named volume: a path,
/// anything starting with `.` (compose reads `..`, `.x` and `./x` all as
/// folders), a home folder or a systemd `%` specifier.
pub fn is_host_path(source: &str) -> bool {
    source.starts_with('/')
        || source.starts_with('.')
        || source.starts_with('~')
        || source.starts_with('%')
}

/// System folders that must never be relabelled (spec section 4): exactly
/// these, or `/home/<user>` itself.
pub fn is_system_folder(path: &str) -> bool {
    const SYSTEM: [&str; 11] = [
        "/", "/etc", "/usr", "/var", "/var/lib", "/home", "/root", "/run", "/boot", "/opt", "/srv",
    ];
    let trimmed = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    if SYSTEM.contains(&trimmed) {
        return true;
    }
    trimmed
        .strip_prefix("/home/")
        .is_some_and(|user| !user.is_empty() && !user.contains('/'))
}

/// A host folder mount: its source and whether it asks for `z` or `Z`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bind {
    pub source: String,
    pub labelled: bool,
}

fn has_label(options: &str) -> bool {
    options
        .split(',')
        .any(|option| matches!(option.trim(), "z" | "Z"))
}

/// The host folder mounts of a quadlet file: `Volume=SRC:DST[:OPTS]` and
/// `Mount=type=bind,...`.
pub fn quadlet_binds(kind: &str, text: &str) -> Vec<Bind> {
    let section = section_of(kind);
    let mut out = Vec::new();
    for volume in quadlet_values(text, section, "Volume") {
        let mut parts = volume.splitn(3, ':');
        let source = parts.next().unwrap_or("").to_string();
        let _target = parts.next();
        let options = parts.next().unwrap_or("");
        if is_host_path(&source) {
            out.push(Bind {
                source,
                labelled: has_label(options),
            });
        }
    }
    for mount in quadlet_values(text, section, "Mount") {
        let pairs: Vec<(&str, &str)> = mount
            .split(',')
            .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
            .collect();
        let value = |names: &[&str]| {
            pairs
                .iter()
                .find(|(name, _)| names.contains(&name.trim()))
                .map(|(_, value)| value.trim())
        };
        if value(&["type"]) != Some("bind") {
            continue;
        }
        let Some(source) = value(&["source", "src"]) else {
            continue;
        };
        let labelled = matches!(value(&["relabel"]), Some("shared" | "private"))
            || pairs
                .iter()
                .any(|(name, _)| matches!(name.trim(), "z" | "Z"));
        if is_host_path(source) {
            out.push(Bind {
                source: source.to_string(),
                labelled,
            });
        }
    }
    out
}

/// The services of a compose file, or nothing when it isn't one.
fn compose_services(text: &str) -> Vec<(String, Yaml)> {
    let Ok(documents) = YamlLoader::load_from_str(text) else {
        return Vec::new();
    };
    let Some(services) = documents
        .first()
        .and_then(|document| document["services"].as_hash())
    else {
        return Vec::new();
    };
    services
        .iter()
        .filter_map(|(name, service)| Some((name.as_str()?.to_string(), service.clone())))
        .collect()
}

/// The host folder mounts of a compose file's services, short form
/// (`./data:/data:Z`) and long form (`type: bind` with `bind: {selinux: z}`).
pub fn compose_binds(text: &str) -> Vec<Bind> {
    let mut out = Vec::new();
    for (_, service) in compose_services(text) {
        let Some(volumes) = service["volumes"].as_vec() else {
            continue;
        };
        for volume in volumes {
            if let Some(short) = volume.as_str() {
                let mut parts = short.splitn(3, ':');
                let source = parts.next().unwrap_or("").to_string();
                let _target = parts.next();
                let options = parts.next().unwrap_or("");
                if is_host_path(&source) {
                    out.push(Bind {
                        source,
                        labelled: has_label(options),
                    });
                }
                continue;
            }
            if volume["type"].as_str() != Some("bind") {
                continue;
            }
            let Some(source) = volume["source"].as_str() else {
                continue;
            };
            let labelled = matches!(volume["bind"]["selinux"].as_str(), Some("z" | "Z"));
            if is_host_path(source) {
                out.push(Bind {
                    source: source.to_string(),
                    labelled,
                });
            }
        }
    }
    out
}

/// The images a stack file names: quadlet `Image=`, compose `image:`.
pub fn images(kind: &str, text: &str) -> Vec<String> {
    if kind == "compose" {
        return compose_services(text)
            .iter()
            .filter_map(|(_, service)| service["image"].as_str().map(str::to_string))
            .collect();
    }
    quadlet_values(text, section_of(kind), "Image")
}

/// The images a quadlet stack's containers would download as they start, if
/// the host lacks them: each full registry `Image=`, with its tag, of a unit
/// that says nothing to change how or whether Podman pulls it. A `.image` or
/// `.build` unit, a variable, a short name, `localhost/`, a unit with a
/// condition and one with its own pull or platform arguments are left to
/// Podman.
pub fn fetched_at_start(files: &[super::StackFile]) -> Vec<String> {
    let mut wanted: Vec<String> = files
        .iter()
        .filter(|file| file_kind(&file.name) == Some("container"))
        .filter_map(|file| {
            if !pulls_as_usual(&file.text) {
                return None;
            }
            let name = quadlet_values(&file.text, "Container", "Image").pop()?;
            full_name(name.strip_prefix("docker://").unwrap_or(&name))
        })
        .collect();
    wanted.sort();
    wanted.dedup();
    wanted
}

/// Whether Podman would pull this unit's image as it starts, the plain way.
fn pulls_as_usual(text: &str) -> bool {
    let usual_policy = quadlet_values(text, "Container", "Pull")
        .pop()
        .is_none_or(|policy| policy == "missing");
    let own_arguments = quadlet_values(text, "Container", "PodmanArgs")
        .iter()
        .any(|args| {
            ["--pull", "--platform", "--arch", "--os", "--variant"]
                .iter()
                .any(|flag| args.contains(flag))
        });
    let elsewhere = ["GlobalArgs", "ContainersConfModule"]
        .iter()
        .any(|key| !quadlet_values(text, "Container", key).is_empty());
    let may_not_start = entries(text).iter().any(|entry| {
        entry.section == "Unit"
            && (entry.key.starts_with("Condition") || entry.key.starts_with("Assert"))
    });
    usual_policy && !own_arguments && !elsewhere && !may_not_start
}

/// `name` with its tag, when it says which registry it is on.
fn full_name(name: &str) -> Option<String> {
    let (host, rest) = name.split_once('/')?;
    // A registry is a name, with a port at most: `dir:./x` and the like
    // aren't one.
    let (domain, port) = match host.split_once(':') {
        Some((domain, port)) => (domain, Some(port)),
        None => (host, None),
    };
    let registry = !domain.is_empty()
        && domain
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-'))
        && port.is_none_or(|port| !port.is_empty() && port.chars().all(|d| d.is_ascii_digit()))
        && (port.is_some() || domain.contains('.'));
    if !registry
        || !super::powers::image_ok(name)
        || name.ends_with(".image")
        || name.ends_with(".build")
    {
        return None;
    }
    let tagged = name.contains('@')
        || rest
            .rsplit('/')
            .next()
            .is_some_and(|last| last.contains(':'));
    Some(if tagged {
        name.to_string()
    } else {
        [name, ":latest"].concat()
    })
}

/// Every image name a stack file can make a container from, for the names
/// Ghostship keeps on their images (2026-12-24): [`images`], a quadlet
/// build's `ImageTag=`, and each `image:` of a pod's YAML. Never a name
/// that points at another quadlet file (`web.image`, `web.build`) or holds
/// a variable (`${TAG}`, `%i`): those can't be compared with an image's
/// name.
pub fn held_image_names(kind: &str, text: &str) -> Vec<String> {
    let mut names = match kind {
        "env" => Vec::new(),
        "yaml" => {
            let mut names = Vec::new();
            for document in YamlLoader::load_from_str(text).unwrap_or_default() {
                yaml_images(&document, &mut names, 0);
            }
            names
        }
        "build" => quadlet_values(text, "Build", "ImageTag"),
        _ => images(kind, text),
    };
    names.retain(|name| {
        !name.trim().is_empty()
            && !name.ends_with(".image")
            && !name.ends_with(".build")
            && !name.contains(['$', '%'])
    });
    names.sort();
    names.dedup();
    names
}

fn yaml_images(value: &Yaml, names: &mut Vec<String>, depth: usize) {
    if depth > 32 {
        return;
    }
    match value {
        Yaml::Hash(hash) => {
            for (key, inner) in hash {
                match (key.as_str(), inner.as_str()) {
                    (Some("image"), Some(name)) => names.push(name.to_string()),
                    _ => yaml_images(inner, names, depth + 1),
                }
            }
        }
        Yaml::Array(list) => {
            for inner in list {
                yaml_images(inner, names, depth + 1);
            }
        }
        _ => {}
    }
}

/// Whether a file asks to be left alone: a quadlet `Label=` or compose
/// label `ghostship.protected` with any value but `false`, as for running
/// containers.
pub fn marked_protected(kind: &str, text: &str) -> bool {
    const NAME: &str = "ghostship.protected";
    let protects = |pair: &str| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        name.trim() == NAME && value.trim().trim_matches('"') != "false"
    };
    if kind == "compose" {
        return compose_services(text).iter().any(|(_, service)| {
            let labels = &service["labels"];
            let listed = labels.as_vec().is_some_and(|list| {
                list.iter()
                    .any(|label| label.as_str().is_some_and(protects))
            });
            let mapped = labels.as_hash().is_some_and(|map| {
                map.iter().any(|(name, value)| {
                    name.as_str() == Some(NAME)
                        && value.as_str() != Some("false")
                        && value.as_bool() != Some(false)
                })
            });
            listed || mapped
        });
    }
    quadlet_values(text, section_of(kind), "Label")
        .iter()
        .any(|label| {
            label
                .split_whitespace()
                .any(|pair| protects(pair.trim_matches('"')))
        })
}

/// A name the engine gives something a quadlet file makes. Starting the
/// file's unit replaces what has that name already: `podman run`, `pod
/// create` and `kube play` are each run with `--replace` (Podman 5.4.2,
/// `pkg/systemd/quadlet`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub file: String,
    /// The file's unit, with `.service`.
    pub unit: String,
    /// A pod's name; else a container's.
    pub pod: bool,
    pub name: String,
}

impl Named {
    /// Whether the name is the one the engine will be given: false when
    /// something in it is only filled in as the unit runs.
    pub fn known(&self) -> bool {
        !self.name.contains(['%', '$'])
    }
}

/// The container and pod names of a stack's quadlet files. A `.kube` file
/// names the pods of its YAML, which must be among `files`.
pub fn named(files: &[super::StackFile]) -> Vec<Named> {
    let mut out = Vec::new();
    for file in files {
        let kind = file_kind(&file.name).unwrap_or("");
        let file_stem = stem(&file.name);
        let Some(unit) = unit_names(kind, file_stem, &file.text).pop() else {
            continue;
        };
        let mut add = |pod: bool, name: String| {
            out.push(Named {
                file: file.name.clone(),
                unit: unit.clone(),
                pod,
                name,
            });
        };
        match kind {
            "container" => {
                let name = own_name(&file.text, "Container", "ContainerName")
                    .unwrap_or_else(|| "systemd-%N".to_string());
                add(false, filled(&name, &unit));
            }
            // Without `PodName=` it is the file's name, not the unit's.
            "pod" => {
                let name = own_name(&file.text, "Pod", "PodName")
                    .unwrap_or_else(|| format!("systemd-{file_stem}"));
                add(true, filled(&name, &unit));
            }
            "kube" => {
                let Some(yaml) = quadlet_value(&file.text, "Kube", "Yaml") else {
                    continue;
                };
                let yaml = yaml.trim_start_matches("./");
                for found in files.iter().filter(|other| other.name == yaml) {
                    for name in kube_pods(&found.text) {
                        add(true, name);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The name a file asks for itself: a `--name` in `PodmanArgs=` comes after
/// quadlet's own, so it wins (`-n` too for a pod); else `key=`. An option
/// written with escapes is given as the name, which no check can then tell.
fn own_name(text: &str, section: &str, key: &str) -> Option<String> {
    let arguments = quadlet_values(text, section, "PodmanArgs").join(" ");
    let mut words = arguments
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\'']));
    let pod = section == "Pod";
    let plain = |name: &str| name.trim_matches(['"', '\'']).to_string();
    let mut given = None;
    while let Some(word) = words.next() {
        let option = word.split_once('=').map_or(word, |(option, _)| option);
        if option.starts_with('-') && option.contains('\\') {
            return Some(option.to_string());
        }
        if word == "--name" || (pod && word == "-n") {
            given = words.next().map(str::to_string);
        } else if let Some(name) = word.strip_prefix("--name=") {
            given = Some(plain(name));
        } else if pod && let Some(name) = word.strip_prefix("-n") {
            given = Some(plain(name.strip_prefix('=').unwrap_or(name)));
        }
    }
    given
        .or_else(|| quadlet_value(text, section, key))
        .filter(|name| !name.is_empty())
}

/// `%N`, `%p` (the unit's name, for a unit that is no template), `%n` and
/// `%%` as systemd fills them in; any other specifier is left as it is.
fn filled(name: &str, unit: &str) -> String {
    let short = unit.trim_end_matches(".service");
    let mut out = String::new();
    let mut letters = name.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            out.push(letter);
            continue;
        }
        match letters.next() {
            Some('N' | 'p') => out.push_str(short),
            Some('n') => out.push_str(unit),
            Some('%') => out.push('%'),
            other => {
                out.push('%');
                out.extend(other);
            }
        }
    }
    out
}

/// The pods `podman kube play` makes of this YAML, and removes first: a
/// `Pod`'s name, and `<name>-pod` for a `Deployment`, `DaemonSet` or `Job`
/// (Podman 5.4.2, `PlayKubeDown`).
fn kube_pods(text: &str) -> Vec<String> {
    YamlLoader::load_from_str(text)
        .unwrap_or_default()
        .iter()
        .filter_map(|document| {
            let name = document["metadata"]["name"].as_str()?;
            match document["kind"].as_str()? {
                "Pod" => Some(name.to_string()),
                "Deployment" | "DaemonSet" | "Job" => Some(format!("{name}-pod")),
                _ => None,
            }
        })
        .collect()
}

/// What `Description=` ends with in a file Bottleship made from a compose
/// project, and the project's name after it.
const CONVERTED_FROM: &str = " (from ";

/// The `Description=` of a container converted from a compose project.
pub fn converted_description(service: &str, project: &str) -> String {
    format!("{service}{CONVERTED_FROM}{project})")
}

/// The compose project a file says it was converted from.
pub fn converted_from(text: &str) -> Option<String> {
    let description = quadlet_values(text, "Unit", "Description").pop()?;
    project_in(&description).map(str::to_string)
}

/// The same from the description alone, as systemd gives a unit's.
pub fn project_in(description: &str) -> Option<&str> {
    let (_, project) = description.strip_suffix(')')?.rsplit_once(CONVERTED_FROM)?;
    (!project.is_empty()).then_some(project)
}

/// The pod a `.container` file joins (`Pod=media.pod` gives `media`).
pub fn pod_of(text: &str) -> Option<String> {
    quadlet_values(text, "Container", "Pod")
        .pop()
        .map(|pod| stem(pod.trim()).to_string())
        .filter(|pod| !pod.is_empty())
}

/// SELinux warnings for one file on a machine that uses SELinux, at most
/// [`MAX_WARNINGS`]: a host folder mounted without `z` or `Z`; a system
/// folder mounted with one.
pub fn selinux_warnings(file: &str, kind: StackKind, text: &str) -> Vec<StackWarning> {
    let binds = match kind {
        StackKind::Compose => compose_binds(text),
        StackKind::Quadlet => {
            let Some(file_kind) = file_kind(file) else {
                return Vec::new();
            };
            quadlet_binds(file_kind, text)
        }
    };
    binds
        .into_iter()
        .filter_map(|bind| {
            let kind = if !bind.labelled {
                WarningKind::SelinuxNoLabel
            } else if is_system_folder(&bind.source) {
                WarningKind::SelinuxSystemFolder
            } else {
                return None;
            };
            Some(StackWarning {
                kind,
                file: file.to_string(),
                detail: bind.source,
            })
        })
        .take(MAX_WARNINGS)
        .collect()
}
