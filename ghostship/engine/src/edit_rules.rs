//! What an Edit may and may not do, judged on the container as it will be,
//! not on what the form sent: the labels the machine's owner sets, the
//! volumes and folders it ends up with, settings that give it a hold on the
//! host, and values nobody is shown.
//!
//! A refusal names settings, never a hidden value.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bollard::models::{ContainerCreateBody, ContainerInspectResponse, HostConfig, MountType};
use ghostship_proto::create::ContainerSpec;
use ghostship_proto::inspect::{
    MAX_VALUE, hide_log_line, hide_value, shown_in_full, words_shown_in_full,
};
use ghostship_proto::stacks::powers::{ALLOW_STACK_POWERS, Limits, bind_ok};
use ghostship_proto::stacks::reach::Reach;
use serde_json::Value;

use crate::own_data::OwnData;

/// Labels only the machine's owner gives a container.
pub fn host_label(name: &str) -> bool {
    name.starts_with("ghostship.")
        || matches!(
            name,
            "io.containers.autoupdate" | "dev.dozzle.update" | "PODMAN_SYSTEMD_UNIT"
        )
}

/// What an Edit is judged on.
pub struct Judged<'a> {
    pub name: &'a str,
    /// The container as it is.
    pub was: &'a ContainerInspectResponse,
    /// With the changes laid over it, before the image's defaults come out.
    pub will: &'a ContainerInspectResponse,
    /// What it is made from.
    pub body: &'a ContainerCreateBody,
    pub spec: &'a ContainerSpec,
    pub changed: &'a [String],
    pub same_image: bool,
    /// `stack_powers`.
    pub powers: bool,
    /// `console`: hidden values may be read on this machine anyway.
    pub console: bool,
    pub bind_roots: &'a [String],
    /// Why a folder of the machine can't be trusted (a link on the way).
    pub walk: &'a (dyn Fn(&str) -> Option<String> + Sync),
    /// Ghostship's own volumes and data folder.
    pub own: &'a OwnData,
    /// Volumes the containers it borrows folders from have now.
    pub borrowed: &'a BTreeSet<String>,
    /// What its old image sets by itself.
    pub image: &'a ImageSets,
    /// Volumes of protected containers, with the container's name.
    pub guarded: &'a BTreeMap<String, String>,
    /// Whether this value of the container's is one the form never shows.
    pub hidden: &'a dyn Fn(&str, &str) -> bool,
}

impl Judged<'_> {
    fn is_changed(&self, field: &str) -> bool {
        self.changed.iter().any(|changed| changed == field)
    }
}

pub fn check(judged: &Judged<'_>) -> Result<(), String> {
    host_labels(judged)?;
    image_defaults(judged)?;
    volumes(judged)?;
    folders(judged)?;
    powers(judged)?;
    hidden_values(judged)
}

fn labels(inspect: &ContainerInspectResponse) -> BTreeMap<String, String> {
    inspect
        .config
        .as_ref()
        .and_then(|config| config.labels.clone())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

/// The labels the owner sets are as they were.
fn host_labels(judged: &Judged<'_>) -> Result<(), String> {
    let (was, will) = (labels(judged.was), labels(judged.will));
    let names: BTreeSet<&String> = was.keys().chain(will.keys()).collect();
    match names
        .into_iter()
        .find(|name| host_label(name) && was.get(*name) != will.get(*name))
    {
        Some(name) => {
            let name: String = name.chars().take(80).collect();
            Err(format!(
                "the label {name} is for the machine's owner: Edit can't add, change or remove it"
            ))
        }
        None => Ok(()),
    }
}

/// What the image sets by itself comes back when the container is made
/// again, so it can be changed here but not taken away.
fn image_defaults(judged: &Judged<'_>) -> Result<(), String> {
    let will = judged.will.config.clone().unwrap_or_default();
    let name_of = |line: &str| {
        line.split_once('=')
            .map_or(line, |(name, _)| name)
            .to_string()
    };
    let kept: BTreeSet<String> = will
        .env
        .iter()
        .flatten()
        .map(|line| name_of(line))
        .collect();
    let had: BTreeSet<String> = judged
        .was
        .config
        .iter()
        .flat_map(|config| config.env.iter().flatten())
        .map(|line| name_of(line))
        .collect();
    let labels = labels(judged.will);
    let gone = judged
        .image
        .env
        .iter()
        .map(|line| name_of(line))
        .find(|name| judged.is_changed("env") && had.contains(name) && !kept.contains(name))
        .or_else(|| {
            judged
                .image
                .labels
                .keys()
                .find(|name| {
                    judged.is_changed("labels")
                        && self::labels(judged.was).contains_key(*name)
                        && !labels.contains_key(*name)
                })
                .cloned()
        });
    match gone {
        Some(name) => {
            let name: String = name.chars().take(80).collect();
            Err(format!(
                "{name} comes from the image and can't be removed here, only changed"
            ))
        }
        None => Ok(()),
    }
}

/// The volumes the new container has, by name: those it is made with, and
/// with `--volumes-from` the ones it borrowed before.
pub fn finished_volumes(
    body: &ContainerCreateBody,
    was: &ContainerInspectResponse,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Some(host) = body.host_config.as_ref() else {
        return found;
    };
    for line in host.binds.iter().flatten() {
        let source = line.split(':').next().unwrap_or_default();
        if !source.is_empty() && !source.starts_with('/') {
            found.insert(source.to_string());
        }
    }
    for mount in host.mounts.iter().flatten() {
        if mount.typ == Some(MountType::VOLUME)
            && let Some(source) = mount.source.clone().filter(|source| !source.is_empty())
        {
            found.insert(source);
        }
    }
    if host
        .volumes_from
        .as_ref()
        .is_some_and(|from| !from.is_empty())
    {
        found.extend(
            was.mounts
                .iter()
                .flatten()
                .filter_map(|mount| mount.name.clone())
                .filter(|name| !name.is_empty()),
        );
    }
    found
}

/// The folders of the machine the new container has.
pub fn finished_folders(body: &ContainerCreateBody) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Some(host) = body.host_config.as_ref() else {
        return found;
    };
    for line in host.binds.iter().flatten() {
        let source = line.split(':').next().unwrap_or_default();
        if source.starts_with('/') {
            found.insert(source.to_string());
        }
    }
    for mount in host.mounts.iter().flatten() {
        if mount.typ == Some(MountType::BIND)
            && let Some(source) = mount.source.clone().filter(|source| !source.is_empty())
        {
            found.insert(source);
        }
    }
    found
}

fn volumes(judged: &Judged<'_>) -> Result<(), String> {
    let mut finished = finished_volumes(judged.body, judged.was);
    finished.extend(judged.borrowed.iter().cloned());
    if let Some(volume) = finished.iter().find(|v| judged.own.volumes.contains(*v)) {
        return Err(format!(
            "{} has the volume {volume}, which is Ghostship's own: it can't be edited from here",
            judged.name
        ));
    }
    if judged.own.unknown && !finished.is_empty() {
        return Err(format!(
            "Ghostship can't tell which volumes are its own ({}), so {} can't be edited from here: it has a volume",
            judged.own.why_unknown(),
            judged.name
        ));
    }
    if judged.powers {
        return Ok(());
    }
    let Some((volume, owner)) = finished
        .iter()
        .find_map(|volume| judged.guarded.get_key_value(volume))
    else {
        return Ok(());
    };
    let other = other_differences(judged);
    if other.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} has the volume {volume}, which is also {owner}'s, a protected container: without \"{ALLOW_STACK_POWERS}\" only the restart policy, memory, CPU and labels can change here (not {})",
        judged.name,
        other.into_iter().collect::<Vec<_>>().join(", ")
    ))
}

/// Whether a value says nothing.
fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(set) => !set,
        Value::Number(number) => number.as_i64() == Some(0),
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.values().all(empty),
    }
}

/// The settings of `part` that say something, by name.
fn said<T: serde::Serialize>(part: Option<&T>) -> BTreeMap<String, Value> {
    match part.and_then(|part| serde_json::to_value(part).ok()) {
        Some(Value::Object(map)) => map.into_iter().filter(|(_, v)| !empty(v)).collect(),
        _ => BTreeMap::new(),
    }
}

/// A setting's name in plain words.
fn plain(key: &str) -> String {
    match key {
        "Image" => "the image",
        "Cmd" => "the command",
        "Entrypoint" => "the entrypoint",
        "Env" => "variables",
        "Hostname" => "the host name",
        "Binds" | "Mounts" | "Volumes" => "folders and volumes",
        "PortBindings" | "ExposedPorts" => "ports",
        "NetworkMode" => "the network",
        "Privileged" => "privileged",
        "Devices" | "DeviceCgroupRules" | "DeviceRequests" => "devices",
        "CapAdd" => "added capabilities",
        "Sysctls" => "kernel settings (sysctls)",
        "GroupAdd" => "extra groups",
        "PidMode" => "other processes (--pid)",
        "IpcMode" => "shared memory (--ipc)",
        "UTSMode" => "the host's name space (--uts)",
        "UsernsMode" => "the user mapping (--userns)",
        "CgroupnsMode" => "control groups (--cgroupns)",
        "SecurityOpt" => "security options",
        "VolumesFrom" => "another container's folders",
        "Links" => "links to other containers",
        "Runtime" => "the runtime",
        "Cgroup" | "CgroupParent" => "the control group's place",
        "LogConfig" => "the log settings",
        "Annotations" => "annotations",
        "MaskedPaths" | "ReadonlyPaths" => "system paths opened up",
        "OomScoreAdj" | "OomKillDisable" => "protection from running out of memory",
        other => return other.to_string(),
    }
    .to_string()
}

fn network_names(inspect: &ContainerInspectResponse) -> BTreeSet<&String> {
    inspect
        .network_settings
        .as_ref()
        .and_then(|settings| settings.networks.as_ref())
        .into_iter()
        .flatten()
        .map(|(name, _)| name)
        .collect()
}

/// Every mount as (from, to, writable), however it was written.
fn mounts(inspect: &ContainerInspectResponse) -> BTreeSet<(String, String, bool)> {
    let mut found = BTreeSet::new();
    let host = inspect.host_config.as_ref();
    for line in host.and_then(|h| h.binds.as_ref()).into_iter().flatten() {
        let mut parts = line.splitn(3, ':');
        let (Some(source), Some(target)) = (parts.next(), parts.next()) else {
            found.insert((String::new(), line.clone(), true));
            continue;
        };
        let read_only = parts
            .next()
            .is_some_and(|options| options.split(',').any(|option| option == "ro"));
        found.insert((source.to_string(), target.to_string(), !read_only));
    }
    for mount in host.and_then(|h| h.mounts.as_ref()).into_iter().flatten() {
        found.insert((
            mount.source.clone().unwrap_or_default(),
            mount.target.clone().unwrap_or_default(),
            !mount.read_only.unwrap_or(false),
        ));
    }
    for mount in inspect.mounts.iter().flatten() {
        found.insert((
            mount
                .name
                .clone()
                .filter(|name| !name.is_empty())
                .or_else(|| mount.source.clone())
                .unwrap_or_default(),
            mount.destination.clone().unwrap_or_default(),
            mount.rw.unwrap_or(true),
        ));
    }
    found
}

/// Everything that differs besides the restart policy, memory, CPU and
/// labels.
fn other_differences(judged: &Judged<'_>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if !judged.same_image {
        found.insert("the image".to_string());
    }
    let mut differ =
        |was: BTreeMap<String, Value>, will: BTreeMap<String, Value>, skip: &[&str]| {
            for key in was.keys().chain(will.keys()) {
                if !skip.contains(&key.as_str()) && was.get(key) != will.get(key) {
                    found.insert(plain(key));
                }
            }
        };
    differ(
        said(judged.was.config.as_ref()),
        said(judged.will.config.as_ref()),
        &["Labels"],
    );
    differ(
        said(judged.was.host_config.as_ref()),
        said(judged.will.host_config.as_ref()),
        // The folders are compared as mounts, below.
        &[
            "RestartPolicy",
            "Memory",
            "MemorySwap",
            "NanoCpus",
            "CpuQuota",
            "CpuPeriod",
            "Binds",
            "Mounts",
        ],
    );
    if mounts(judged.was) != mounts(judged.will) {
        found.insert("folders and volumes".to_string());
    }
    if network_names(judged.was) != network_names(judged.will) {
        found.insert("the networks".to_string());
    }
    found
}

/// The ports and networks a container is reached through.
fn reached(inspect: &ContainerInspectResponse) -> (Value, bool, BTreeSet<&String>, String) {
    let host = inspect.host_config.clone().unwrap_or_default();
    let ports = host
        .port_bindings
        .and_then(|ports| serde_json::to_value(ports).ok())
        .filter(|ports| !empty(ports))
        .unwrap_or_default();
    (
        ports,
        host.publish_all_ports == Some(true),
        network_names(inspect),
        host.network_mode.unwrap_or_default(),
    )
}

/// Whether the new container runs something else, or can be reached where
/// the old one couldn't.
fn reaches_further(judged: &Judged<'_>) -> bool {
    runs_something_else(judged)
        || judged.is_changed("ports")
        || judged.is_changed("networks")
        || reached(judged.was) != reached(judged.will)
}

/// The machine's folders the new container has. Ghostship's own data is
/// given to none ([`OwnData`]). The rest, a folder above that data too, is
/// judged without `stack_powers`:
/// those outside the bind roots are its own as long as it runs the same and
/// is reached the same way; those inside are walked for a link every time.
fn folders(judged: &Judged<'_>) -> Result<(), String> {
    // A folder above the data folder that it has stays its own while the edit
    // reaches no further, as the others do below.
    let above_too = judged.powers || !reaches_further(judged);
    for folder in finished_folders(judged.body) {
        if let Some(why) = judged.own.refusal(&Reach::Path(folder), above_too) {
            return Err(format!("{}: {why}", judged.name));
        }
    }
    if judged.powers {
        return Ok(());
    }
    let limits = Limits::new(&[], judged.bind_roots);
    for folder in finished_folders(judged.body) {
        if bind_ok(&folder, &limits) {
            if let Some(why) = (judged.walk)(&folder) {
                return Err(why);
            }
        } else if reaches_further(judged) {
            return Err(format!(
                "this needs \"{ALLOW_STACK_POWERS}\" on the machine: the machine's folder {folder}"
            ));
        }
    }
    Ok(())
}

fn texts(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// The settings of a container that give it a hold on the host or on other
/// containers. An allow-list: what isn't known to be harmless counts. Each
/// entry is the setting's name and one value of it, so that a new one is
/// told from one it had.
pub fn holds(host: Option<&HostConfig>) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for (key, value) in said(host) {
        let mut hold = |what: &str| {
            found.insert((key.clone(), what.to_string()));
        };
        let text = value.as_str().unwrap_or_default();
        match key.as_str() {
            "AutoRemove" | "Binds" | "CapDrop" | "ConsoleSize" | "ContainerIDFile" | "CpuCount"
            | "CpuPercent" | "CpuPeriod" | "CpuQuota" | "CpuShares" | "CpusetCpus"
            | "CpusetMems" | "Dns" | "DnsOptions" | "DnsSearch" | "ExtraHosts" | "BlkioWeight"
            | "IOMaximumBandwidth" | "IOMaximumIOps" | "Init" | "Memory" | "MemoryReservation"
            | "MemorySwap" | "MemorySwappiness" | "NanoCpus" | "PidsLimit" | "PortBindings"
            | "PublishAllPorts" | "ReadonlyRootfs" | "RestartPolicy" | "ShmSize" | "Tmpfs"
            | "Ulimits"
            // The engine's own lists (made again, they are its own again);
            // an emptied one is looked for below.
            | "MaskedPaths" | "ReadonlyPaths" => {}
            "IpcMode" if matches!(text, "private" | "shareable" | "none") => {}
            "PidMode" | "UTSMode" | "UsernsMode" if text == "private" => {}
            "CgroupnsMode" if text == "private" => {}
            // A network by its name; `host`, `container:`, `ns:` and options
            // that open the machine's own network are not.
            "NetworkMode" if !text.contains(':') && text != "host" => {}
            "Runtime" if matches!(text, "oci" | "runc" | "crun" | "io.containerd.runc.v2") => {}
            "CgroupParent" if matches!(text, "user.slice" | "system.slice" | "machine.slice") => {}
            "OomScoreAdj" if value.as_i64().is_some_and(|score| score >= 0) => {}
            "LogConfig" => {
                let driver = value["Type"].as_str().unwrap_or_default();
                let plain_driver = matches!(
                    driver,
                    "" | "json-file" | "journald" | "k8s-file" | "local" | "none"
                );
                let plain_options = value["Config"].as_object().is_none_or(|options| {
                    options.keys().all(|option| {
                        matches!(
                            option.as_str(),
                            "max-size"
                                | "max-file"
                                | "tag"
                                | "compress"
                                | "mode"
                                | "max-buffer-size"
                        )
                    })
                });
                if !plain_driver || !plain_options {
                    hold(&value.to_string());
                }
            }
            // The engine's own notes to itself.
            "Annotations" => {
                for (name, value) in value.as_object().into_iter().flatten() {
                    // An image's own annotations say nothing to the engine.
                    if name.starts_with("org.opencontainers.") {
                        continue;
                    }
                    if !matches!(
                        name.as_str(),
                        "io.container.manager"
                            | "org.systemd.property.KillSignal"
                            | "org.systemd.property.TimeoutStopUSec"
                            | "io.podman.annotations.autoremove"
                            | "io.podman.annotations.init"
                            // The process limit, which is free.
                            | "io.podman.annotations.pids-limit"
                            | "io.podman.annotations.publish-all"
                            | "io.podman.annotations.userns"
                    ) {
                        hold(&format!("{name}={value}"));
                    }
                }
            }
            "Mounts" => {
                for mount in value.as_array().into_iter().flatten() {
                    // A volume with a driver's options can be any folder.
                    if !empty(&mount["VolumeOptions"]["DriverConfig"]) {
                        hold(&mount.to_string());
                    }
                }
            }
            "SecurityOpt" => {
                for option in texts(&value) {
                    if !matches!(
                        option,
                        "no-new-privileges" | "no-new-privileges:true" | "no-new-privileges=true"
                    ) {
                        hold(option);
                    }
                }
            }
            _ => match value.as_array() {
                Some(items) => items.iter().for_each(|item| hold(&item.to_string())),
                None => hold(&value.to_string()),
            },
        }
    }
    // Present and empty: the engine's own hidden paths were opened.
    if let Some(host) = host {
        for (key, paths) in [
            ("MaskedPaths", &host.masked_paths),
            ("ReadonlyPaths", &host.readonly_paths),
        ] {
            if paths.as_ref().is_some_and(Vec::is_empty) {
                found.insert((key.to_string(), String::new()));
            }
        }
    }
    found
}

fn names<'a>(holds: impl Iterator<Item = &'a (String, String)>) -> String {
    holds
        .map(|(key, _)| plain(key))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether what runs inside is another: the image, the program, the
/// variables or the folders.
fn runs_something_else(judged: &Judged<'_>) -> bool {
    // Sent counts, whatever it says: a right guess of a hidden value must be
    // answered like a wrong one.
    if ["image", "command", "entrypoint", "env", "binds"]
        .iter()
        .any(|field| judged.is_changed(field))
    {
        return true;
    }
    let program = |inspect: &ContainerInspectResponse| {
        let config = inspect.config.clone().unwrap_or_default();
        let env: BTreeSet<String> = config.env.unwrap_or_default().into_iter().collect();
        (
            config.entrypoint.unwrap_or_default(),
            config.cmd.unwrap_or_default(),
            env,
        )
    };
    !judged.same_image
        || program(judged.was) != program(judged.will)
        || mounts(judged.was) != mounts(judged.will)
}

fn powers(judged: &Judged<'_>) -> Result<(), String> {
    if judged.powers {
        return Ok(());
    }
    let had = holds(judged.was.host_config.as_ref());
    let will = holds(judged.will.host_config.as_ref());
    let new: Vec<_> = will.difference(&had).collect();
    if !new.is_empty() {
        return Err(format!(
            "this needs \"{ALLOW_STACK_POWERS}\" on the machine: {}",
            names(new.into_iter())
        ));
    }
    if !will.is_empty() && reaches_further(judged) {
        return Err(format!(
            "{} has settings that give it a hold on the machine ({}): changing its image, program, variables, folders, ports or networks needs \"{ALLOW_STACK_POWERS}\"",
            judged.name,
            names(will.iter())
        ));
    }
    Ok(())
}

/// A shell's `$NAME` or `${NAME}` of one of the container's `variables`: it
/// names a value and holds none.
fn reference(text: &str, variables: &BTreeSet<&str>) -> bool {
    let Some(name) = text.strip_prefix('$') else {
        return false;
    };
    let name = name
        .strip_prefix('{')
        .and_then(|name| name.strip_suffix('}'))
        .unwrap_or(name);
    // Anything else after a `$` may be a password that begins with one.
    variables.contains(name)
}

/// Whether one word of a command says no more than a `$NAME`: `$X`,
/// `--password=$X`, `-p$X`.
fn only_reference(word: &str, variables: &BTreeSet<&str>) -> bool {
    let word: String = word.chars().filter(|c| !matches!(c, '"' | '\'')).collect();
    let word = word.trim_end_matches([';', ')', '&', '|']);
    let Some(at) = word.find('$') else {
        return false;
    };
    let (before, value) = word.split_at(at);
    let flag = |name: &str| {
        name.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let short = before.len() == 2
        && before.starts_with('-')
        && before.ends_with(|c: char| c.is_ascii_alphabetic());
    reference(value, variables)
        && (before.is_empty() || short || before.strip_suffix('=').is_some_and(flag))
}

/// A word that only says what the next one is: `--password`, `-a`, `Bearer`.
fn introduces(word: &str) -> bool {
    let word = word.trim_start_matches(['"', '\'']);
    let long = word.strip_prefix("--").is_some_and(|name| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    });
    let short = word.len() == 2
        && word.starts_with('-')
        && word.ends_with(|c: char| c.is_ascii_alphabetic());
    long || short || word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("basic")
}

/// The words without those that only name a value kept elsewhere.
fn without_references<'a>(
    words: impl Iterator<Item = &'a str>,
    variables: &BTreeSet<&str>,
) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for word in words {
        if only_reference(word, variables) {
            if kept.last().is_some_and(|before| introduces(before)) {
                kept.pop();
            }
            continue;
        }
        // An address whose password is a `$NAME`.
        let mut word = word.to_string();
        if let Some(at) = word.find(":$")
            && let Some(end) = word[at..].find('@')
            && reference(&word[at + 1..at + end], variables)
        {
            word.replace_range(at..at + end, "");
        }
        kept.push(word);
    }
    kept
}

/// Whether a program's words hold something the pages don't show in full.
fn hides(words: &[String], variables: &BTreeSet<&str>) -> bool {
    if words.iter().any(|word| word.chars().count() >= MAX_VALUE) {
        return true;
    }
    // A shell line is read word by word too.
    let lines = words.iter().map(|word| {
        if word.contains('$') && word.contains(char::is_whitespace) {
            without_references(word.split_whitespace(), variables).join(" ")
        } else {
            word.clone()
        }
    });
    let lines: Vec<String> = lines.collect();
    let words = without_references(lines.iter().map(String::as_str), variables);
    !words_shown_in_full(&words)
        || words
            .iter()
            .any(|word| hide_value("", word).is_none() || hide_log_line(word) != *word)
}

/// Our own mark, which holds an id in the shape of a key: no secret, and
/// nothing a person could type in again.
const ID_LABELS: [&str; 1] = [crate::update::REPLACES];

/// What Compose writes about a container for itself: never a secret, however
/// long or random it reads.
const COMPOSE_LABELS: [&str; 2] = ["com.docker.compose.", "io.podman.compose."];

/// Variables that say nothing to a program about where to send or what to
/// run: adding or changing one of these, with a plain value, asks for no
/// hidden value to be typed again.
pub const FREE_VARIABLES: [&str; 6] = ["TZ", "PUID", "PGID", "UMASK", "LANG", "LC_ALL"];

fn free_variable(name: &str, value: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '.' | '@');
    if !FREE_VARIABLES.contains(&name) || value.is_empty() || value.len() > 64 {
        return false;
    }
    match name {
        "TZ" => {
            !value.starts_with('/')
                && !value.contains("..")
                && value.chars().all(|c| plain(c) || c == '/')
        }
        "PUID" | "PGID" | "UMASK" => value.chars().all(|c| c.is_ascii_digit()),
        _ => value.chars().all(plain),
    }
}

/// What the old image sets by itself: there for anyone who has the image.
#[derive(Default)]
pub struct ImageSets {
    pub env: Vec<String>,
    pub labels: BTreeMap<String, String>,
    /// Its command, entrypoint and health check, each as its words.
    pub words: Vec<Vec<String>>,
}

impl ImageSets {
    pub fn of(config: bollard::models::ImageConfig) -> Self {
        Self {
            env: config.env.unwrap_or_default(),
            labels: config.labels.unwrap_or_default().into_iter().collect(),
            words: [
                config.cmd,
                config.entrypoint,
                config.healthcheck.and_then(|check| check.test),
            ]
            .into_iter()
            .flatten()
            .collect(),
        }
    }
}

/// Where a container keeps a value nobody is shown.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Unseen {
    pub variables: Vec<String>,
    /// A container can't read its own labels.
    pub labels: Vec<String>,
    /// `command`, `entrypoint`, `health check`, `log settings`, `network
    /// settings`.
    pub places: Vec<&'static str>,
}

/// What `will` keeps of `was`'s that nobody was shown. `typed`: whether a
/// person sent this value (`variable` or `label`); `replaced`: whether they
/// sent a command, an entrypoint.
pub fn unseen(
    was: &ContainerInspectResponse,
    will: &ContainerInspectResponse,
    image: &ImageSets,
    hidden: &dyn Fn(&str, &str) -> bool,
    typed: &dyn Fn(&str, &str, &str) -> bool,
    replaced: (bool, bool),
) -> Unseen {
    let mut found = Unseen::default();
    let config = will.config.clone().unwrap_or_default();
    let old = was.config.clone().unwrap_or_default();
    for line in config.env.iter().flatten() {
        let (name, value) = line.split_once('=').unwrap_or((line, ""));
        if !typed("variable", name, value) && !image.env.contains(line) && hidden(name, value) {
            found.variables.push(name.to_string());
        }
    }
    for (name, value) in config.labels.iter().flatten() {
        if !typed("label", name, value)
            && !ID_LABELS.contains(&name.as_str())
            && !COMPOSE_LABELS.iter().any(|start| name.starts_with(start))
            && image.labels.get(name) != Some(value)
            && hidden(name, value)
        {
            found.labels.push(name.clone());
        }
    }
    found.variables.sort();
    found.variables.dedup();
    found.labels.sort();
    let names: BTreeSet<&str> = old
        .env
        .iter()
        .flatten()
        .map(|line| line.split_once('=').map_or(line.as_str(), |(name, _)| name))
        .collect();
    let secretive =
        |words: &[String]| hides(words, &names) && !image.words.iter().any(|own| own == words);
    if !replaced.0 && config.cmd == old.cmd && old.cmd.as_deref().is_some_and(secretive) {
        found.places.push("command");
    }
    if !replaced.1
        && config.entrypoint == old.entrypoint
        && old.entrypoint.as_deref().is_some_and(secretive)
    {
        found.places.push("entrypoint");
    }
    if config
        .healthcheck
        .as_ref()
        .and_then(|check| check.test.as_deref())
        .is_some_and(secretive)
    {
        found.places.push("health check");
    }
    let secret = |(name, value): (&String, &String)| !shown_in_full(name, value);
    if will
        .host_config
        .as_ref()
        .and_then(|host| host.log_config.as_ref())
        .and_then(|log| log.config.as_ref())
        .is_some_and(|options| options.iter().any(secret))
    {
        found.places.push("log settings");
    }
    if will
        .network_settings
        .as_ref()
        .and_then(|settings| settings.networks.as_ref())
        .into_iter()
        .flatten()
        .any(|(_, network)| network.driver_opts.iter().flatten().any(secret))
    {
        found.places.push("network settings");
    }
    found
}

/// Where the new container keeps a value of the old one that nobody was
/// shown. Sent counts only for what was really laid on: named among the
/// changes, and what the container will have.
fn kept_unseen(judged: &Judged<'_>) -> Unseen {
    let typed =
        |kind: &str, name: &str, value: &str| {
            if kind == "variable" {
                judged.is_changed("env")
                    && judged.spec.env.iter().any(|setting| {
                        setting.name == name && setting.value.as_deref() == Some(value)
                    })
            } else {
                judged.is_changed("labels")
                    && judged
                        .spec
                        .labels
                        .iter()
                        .any(|(label, typed)| label == name && typed == value)
            }
        };
    let replaced = (
        judged.is_changed("command"),
        judged.is_changed("entrypoint"),
    );
    unseen(
        judged.was,
        judged.will,
        judged.image,
        judged.hidden,
        &typed,
        replaced,
    )
}

/// The words a label begins with: what one program reads together
/// (`homepage.`, `traefik.`), and two of them where the first only says whose
/// the name is (`com.example.`).
fn family(label: &str) -> &str {
    let mut ends = label.match_indices('.').map(|(at, _)| at);
    let first = ends.next();
    let end = match first.and_then(|at| label.get(..at)) {
        Some("com" | "org" | "io" | "net" | "dev") => ends.next(),
        _ => first,
    };
    end.and_then(|at| label.get(..at)).unwrap_or(label)
}

/// A hidden label is read by some program, which sends it where its other
/// labels say: those stay as they are while it is kept.
fn hidden_labels(judged: &Judged<'_>, hidden: &[String]) -> Result<(), String> {
    let (was, will) = (labels(judged.was), labels(judged.will));
    let sent: BTreeSet<&String> = if judged.is_changed("labels") {
        judged.spec.labels.iter().map(|(name, _)| name).collect()
    } else {
        BTreeSet::new()
    };
    let changed = was
        .keys()
        .chain(will.keys())
        .filter(|name| was.get(*name) != will.get(*name))
        .chain(sent);
    for other in changed {
        if let Some(kept) = hidden
            .iter()
            .find(|kept| family(kept) == family(other) && *kept != other)
        {
            return Err(format!(
                "{} keeps the label {}, which isn't shown, so {} can't change: type the hidden one again too, or allow \"{}\" on this machine",
                judged.name,
                short(kept),
                short(other),
                ghostship_proto::reveal::WORD
            ));
        }
    }
    Ok(())
}

fn short(name: &str) -> String {
    name.chars().take(80).collect()
}

/// A hidden value is never kept for a container that runs something else: it
/// could be read out through a variable, a program or a folder of the
/// asker's choosing.
fn hidden_values(judged: &Judged<'_>) -> Result<(), String> {
    let will = judged.will.config.clone().unwrap_or_default();
    let was = judged.was.config.clone().unwrap_or_default();
    if judged.console {
        return Ok(());
    }
    let unseen = kept_unseen(judged);
    hidden_labels(judged, &unseen.labels)?;
    // What the container itself can read, and so hand on.
    let readable = !unseen.variables.is_empty() || !unseen.places.is_empty();
    if !readable && unseen.labels.is_empty() {
        return Ok(());
    }
    let had: BTreeSet<&String> = was.env.iter().flatten().collect();
    let mut changes = Vec::new();
    if judged.is_changed("image") || !judged.same_image || was.image != will.image {
        changes.push("the image");
    }
    if judged.is_changed("command")
        || was.cmd.clone().unwrap_or_default() != will.cmd.clone().unwrap_or_default()
    {
        changes.push("the command");
    }
    if judged.is_changed("entrypoint")
        || was.entrypoint.clone().unwrap_or_default() != will.entrypoint.clone().unwrap_or_default()
    {
        changes.push("the entrypoint");
    }
    // On another network, another container can answer to the name the
    // value is sent to.
    let mode = |inspect: &ContainerInspectResponse| {
        inspect
            .host_config
            .as_ref()
            .and_then(|host| host.network_mode.clone())
    };
    if judged.is_changed("networks")
        || !network_names(judged.will).is_subset(&network_names(judged.was))
        || mode(judged.was) != mode(judged.will)
    {
        changes.push("the networks");
    }
    if readable {
        // Added, changed, or a shown one taken away (it may have been what
        // kept the hidden one where it belongs).
        let name_of = |line: &str| {
            line.split_once('=')
                .map_or(line, |(name, _)| name)
                .to_string()
        };
        let kept: BTreeSet<String> = will
            .env
            .iter()
            .flatten()
            .map(|line| name_of(line))
            .collect();
        let taken = was.env.iter().flatten().any(|line| {
            let (name, value) = line.split_once('=').unwrap_or((line, ""));
            // The engine's own copy of the host name goes with the host name.
            let host_name = name == "HOSTNAME" && was.hostname.as_deref() == Some(value);
            !kept.contains(name) && !host_name && !(judged.hidden)(name, value)
        });
        let sent = judged.is_changed("env")
            && judged.spec.env.iter().any(|setting| {
                !free_variable(&setting.name, setting.value.as_deref().unwrap_or_default())
            });
        let differs = will.env.iter().flatten().any(|line| {
            let (name, value) = line.split_once('=').unwrap_or((line, ""));
            !had.contains(line) && !free_variable(name, value)
        });
        if taken || sent || differs {
            changes.push("variables");
        }
        if judged.is_changed("binds") || !mounts(judged.will).is_subset(&mounts(judged.was)) {
            changes.push("folders and volumes");
        }
    }
    if changes.is_empty() {
        return Ok(());
    }
    // What to do about it, by name.
    let mut again: Vec<String> = unseen
        .variables
        .iter()
        .chain(&unseen.labels)
        .map(|name| short(name))
        .collect();
    let mut kept = again.clone();
    kept.extend(unseen.places.iter().map(|place| format!("its {place}")));
    let again = if again.is_empty() {
        "Change it where it was made".to_string()
    } else {
        again.truncate(20);
        format!("Type these again: {}", again.join(", "))
    };
    Err(format!(
        "{} keeps values that aren't shown ({}), so this can't change: {}. {again}, or allow \"{}\" on this machine",
        judged.name,
        kept.join(", "),
        changes.join(", "),
        ghostship_proto::reveal::WORD
    ))
}

/// Podman's own inspect of the old container and of the new one, before the
/// new one starts: the Docker-style view leaves some restrictions out, so
/// nothing may be looser here either. `changed`: what a person asked to
/// change (none for an update or Recreate). `given`: the labels the new one
/// was to be made with, those somebody set.
///
/// A newer image must not be refused for what it says of itself: a difference
/// that can come from the image alone is answered as a line for the log.
pub fn still_restricted(
    old: &Value,
    new: &Value,
    changed: &[String],
    given: Option<&HashMap<String, String>>,
) -> Result<Option<String>, String> {
    let asked = |fields: &[&str]| changed.iter().any(|c| fields.contains(&c.as_str()));
    let set = |value: &Value| -> BTreeSet<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .map(|one| {
                one.as_str()
                    .or_else(|| one["PathInContainer"].as_str())
                    .map_or_else(|| one.to_string(), str::to_string)
            })
            .collect()
    };
    let within = |part: fn(&Value) -> &Value| set(part(new)).is_subset(&set(part(old)));
    let mut looser: Vec<String> = Vec::new();

    let labels = |inspect: &Value| -> BTreeMap<String, Value> {
        inspect["Config"]["Labels"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, _)| host_label(name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    };
    let (had, has) = (labels(old), labels(new));
    let mut noted = None;
    let other_image = old["Image"] != new["Image"];
    let lost_label = had.keys().chain(has.keys()).any(|name| {
        // Under another image, only a label somebody set can be told from
        // one the image declares.
        had.get(name) != has.get(name)
            && (!other_image || given.is_some_and(|given| given.contains_key(name)))
    });
    if lost_label {
        looser.push("the owner's labels".to_string());
    } else if had != has {
        noted = Some("the new image declares other labels of the owner's kind".to_string());
    }
    // Podman's own profile carries its version in its name, which an upgrade
    // of Podman changes.
    let profile = |inspect: &Value| {
        let name = inspect["AppArmorProfile"].as_str().unwrap_or_default();
        if name.starts_with("containers-default-") {
            "containers-default".to_string()
        } else {
            name.to_string()
        }
    };
    if profile(old) != profile(new) {
        looser.push("the AppArmor profile".to_string());
    }
    // The SELinux type; the categories after it are each container's own.
    let selinux = |inspect: &Value| {
        let label = inspect["ProcessLabel"].as_str().unwrap_or_default();
        label.split(':').take(3).collect::<Vec<_>>().join(":")
    };
    if selinux(old) != selinux(new) {
        looser.push("the SELinux label".to_string());
    }
    if !set(&old["HostConfig"]["SecurityOpt"]).is_subset(&set(&new["HostConfig"]["SecurityOpt"])) {
        looser.push("security options".to_string());
    }
    let on = |inspect: &Value, name: &str| inspect["HostConfig"][name].as_bool() == Some(true);
    if on(old, "ReadonlyRootfs") && !on(new, "ReadonlyRootfs") {
        looser.push("the read-only file system".to_string());
    }
    if !asked(&["privileged"]) && on(new, "Privileged") && !on(old, "Privileged") {
        looser.push("privileged".to_string());
    }
    if !asked(&["cap_add", "privileged"])
        && !(within(|i| &i["EffectiveCaps"]) && within(|i| &i["BoundingCaps"]))
    {
        looser.push("capabilities".to_string());
    }
    if !asked(&["devices", "privileged"]) && !within(|i| &i["HostConfig"]["Devices"]) {
        looser.push("devices".to_string());
    }
    if !within(|i| &i["HostConfig"]["GroupAdd"]) {
        looser.push("extra groups".to_string());
    }
    for (name, words) in [
        ("PidMode", "other processes"),
        ("IpcMode", "shared memory"),
        ("UTSMode", "the host's name space"),
        ("UsernsMode", "the user mapping"),
        ("CgroupMode", "control groups"),
        ("NetworkMode", "the network"),
    ] {
        if name == "NetworkMode" && asked(&["networks"]) {
            continue;
        }
        if old["HostConfig"][name] != new["HostConfig"][name] {
            looser.push(words.to_string());
        }
    }
    let user = old["Config"]["User"].as_str().unwrap_or_default();
    if !user.is_empty() && new["Config"]["User"].as_str() != Some(user) {
        looser.push("the user it runs as".to_string());
    }
    // Every folder it had is there. Where folders were changed on the form,
    // that covers its binds and volumes, not a tmpfs or an image mount.
    let targets = |inspect: &Value, on_the_form: bool| -> BTreeSet<String> {
        let mounts = inspect["Mounts"].as_array().into_iter().flatten();
        let tmpfs = inspect["HostConfig"]["Tmpfs"]
            .as_object()
            .into_iter()
            .flatten();
        mounts
            .filter(|mount| {
                on_the_form || !matches!(mount["Type"].as_str(), Some("bind" | "volume"))
            })
            .filter_map(|mount| mount["Destination"].as_str().map(str::to_string))
            .chain(tmpfs.map(|(target, _)| target.clone()))
            .collect()
    };
    let had = targets(old, !asked(&["binds"]));
    if let Some(gone) = had.difference(&targets(new, true)).next() {
        let gone: String = gone.chars().take(120).collect();
        return Err(format!("made again, it wouldn't have the folder at {gone}"));
    }
    if !asked(&["binds"]) {
        let new_mounts = new["Mounts"].as_array().cloned().unwrap_or_default();
        let opened = old["Mounts"].as_array().into_iter().flatten().any(|was| {
            was["RW"].as_bool() == Some(false)
                && new_mounts.iter().any(|now| {
                    now["Destination"] == was["Destination"] && now["RW"].as_bool() != Some(false)
                })
        });
        if opened {
            looser.push("a read-only folder".to_string());
        }
    }
    if looser.is_empty() {
        return Ok(noted);
    }
    Err(format!(
        "the new container would be less restricted than the old one ({})",
        looser.join(", ")
    ))
}

#[cfg(test)]
#[path = "edit_rules_tests.rs"]
mod tests;
