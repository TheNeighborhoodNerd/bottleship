//! Edit: the container as it is, with only what the person changed laid over
//! it, then made again as Recreate makes it ([`crate::update::edit`]). A
//! setting the form doesn't show is never touched here.

use std::collections::HashMap;
use std::path::Path;

use bollard::models::{ContainerConfig, ContainerInspectResponse, HostConfig, PortBinding};
use ghostship_proto::create::{ContainerSpec, Removed};
use ghostship_proto::inspect::{HIDDEN, MAX_VALUE, hide_args, redact};
use ghostship_proto::podman::PodPort;
use serde_json::Value;

/// The form's settings a change can name, by the form's own words.
pub const FIELDS: [&str; 15] = [
    "image",
    "command",
    "entrypoint",
    "ports",
    "binds",
    "env",
    "labels",
    "restart_policy",
    "networks",
    "hostname",
    "memory",
    "cpus",
    "devices",
    "cap_add",
    "privileged",
];

/// Lays the `changed` settings of `spec` over `old`. `kept` holds the values
/// of variables the form sent by name alone; `hidden` says whether a label's
/// value is one the form never showed.
pub fn patch(
    old: &mut ContainerInspectResponse,
    spec: &ContainerSpec,
    removed: &Removed,
    changed: &[String],
    podman: bool,
) -> Result<(), String> {
    if let Some(unknown) = changed
        .iter()
        .find(|field| !FIELDS.contains(&field.as_str()))
    {
        let unknown: String = unknown.chars().take(40).collect();
        return Err(format!(
            "this Ghostship can't change \"{unknown}\": update it, or change the container where it was made"
        ));
    }
    let is = |field: &str| changed.iter().any(|changed| changed == field);
    // What the form's values are in the engine's words.
    let (built, _) = crate::create::body_for(spec, &HashMap::new());
    let built_host = built.host_config.unwrap_or_default();
    let before = old.host_config.clone().unwrap_or_default();
    let mut config = old.config.take().unwrap_or_default();
    let mut host = before.clone();

    if is("image") {
        config.image = Some(spec.image.clone());
    }
    // The words are exactly those typed: nothing of the old ones comes back.
    let old_words = [
        config.cmd.clone().unwrap_or_default(),
        config.entrypoint.clone().unwrap_or_default(),
    ];
    for (field, words) in [("command", &built.cmd), ("entrypoint", &built.entrypoint)] {
        if is(field) {
            typed_words(words.as_deref().unwrap_or_default(), &old_words, field)?;
        }
    }
    if is("command") {
        config.cmd = built.cmd;
    }
    if is("entrypoint") {
        config.entrypoint = built.entrypoint;
    }
    if is("env") {
        variables(&mut config, spec, removed)?;
    }
    if is("labels") {
        labels(&mut config, spec, removed)?;
    }
    if is("hostname") {
        // Podman wrote the old name into the variables too.
        if let (Some(had), Some(env)) = (&config.hostname, &mut config.env) {
            let line = format!("HOSTNAME={had}");
            env.retain(|one| *one != line);
        }
        config.hostname = built.hostname;
    }
    if is("restart_policy") {
        host.restart_policy = built_host.restart_policy;
    }
    if is("ports") {
        ports(&mut config, &mut host, spec, removed, podman)?;
    }
    if is("binds") {
        folders(old, &mut config, &mut host, spec, removed)?;
    }
    if is("networks") {
        let host_network = spec.networks.iter().any(|network| network == "host");
        host.network_mode = if host_network {
            Some("host".to_string())
        } else {
            spec.networks.first().cloned()
        };
        if let Some(settings) = old.network_settings.as_mut() {
            let mut had = settings.networks.take().unwrap_or_default();
            settings.networks = Some(
                spec.networks
                    .iter()
                    .filter(|_| !host_network)
                    .map(|name| (name.clone(), had.remove(name).unwrap_or_default()))
                    .collect(),
            );
        }
    }
    if is("memory") {
        let memory = built_host.memory.unwrap_or(0);
        host.memory_swap = swap_for(&before, memory)?;
        host.memory = Some(memory);
    }
    if is("cpus") {
        host.nano_cpus = Some(built_host.nano_cpus.unwrap_or(0));
        host.cpu_quota = None;
        host.cpu_period = None;
    }
    if is("devices") {
        // The form never shows the ones it has, so typed ones are added.
        let typed = built_host.devices.unwrap_or_default();
        let mut devices = host.devices.take().unwrap_or_default();
        devices.retain(|have| {
            !typed
                .iter()
                .any(|new| new.path_in_container == have.path_in_container)
        });
        devices.extend(typed);
        host.devices = Some(devices);
    }
    if is("cap_add") {
        host.cap_add = Some(built_host.cap_add.unwrap_or_default());
    }
    if is("privileged") {
        host.privileged = Some(spec.privileged);
    }
    old.config = Some(config);
    old.host_config = Some(host);
    Ok(())
}

/// Whether a new word is how a page showed one of the old ones, which
/// reads otherwise: the masked or cut word must not take its place.
fn typed_words(new: &[String], old: &[Vec<String>], field: &str) -> Result<(), String> {
    let cut = |word: &str| word.chars().take(MAX_VALUE).collect::<String>();
    let mut masked = std::collections::HashSet::new();
    for words in old {
        for (word, shown) in words.iter().zip(hide_args(words)) {
            let plain: String = shown.chars().filter(|c| !c.is_control()).collect();
            for form in [
                cut(&shown),
                cut(&plain),
                cut(&redact(&plain)),
                redact(&cut(&plain)),
                shown,
            ] {
                if form != *word {
                    masked.insert(form);
                }
            }
        }
    }
    let as_it_is = |word: &String| old.iter().flatten().any(|had| had == word);
    if new
        .iter()
        .any(|word| masked.contains(word) && !as_it_is(word))
    {
        return Err(format!(
            "the {field} has a word as the page showed it, not as it is: type that part in"
        ));
    }
    placeholder(new.iter().map(String::as_str), field)
}

/// Each name once.
fn once<'a>(names: impl Iterator<Item = &'a str>, what: &str) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for name in names {
        if !seen.insert(name) {
            let name: String = name.chars().take(80).collect();
            return Err(format!("the {what} {name} is written twice"));
        }
    }
    Ok(())
}

/// The word a page shows for a hidden part must not become a value.
fn placeholder<'a>(values: impl IntoIterator<Item = &'a str>, what: &str) -> Result<(), String> {
    let mark = format!(":{HIDDEN}@");
    // And how a secret in a web address is shown.
    if values
        .into_iter()
        .any(|value| value.contains(&mark) || value.contains("=…"))
    {
        return Err(format!(
            "{what} still has \"{HIDDEN}\" where a value isn't shown: type that value in"
        ));
    }
    Ok(())
}

fn not_there(what: &str, name: &str) -> String {
    let name: String = name.chars().take(80).collect();
    format!("the {what} {name} can't be found as the form had it: change it where it was made")
}

/// The variables: those taken away go, those sent are set, the rest stay.
fn variables(
    config: &mut ContainerConfig,
    spec: &ContainerSpec,
    removed: &Removed,
) -> Result<(), String> {
    once(
        spec.env.iter().map(|setting| setting.name.as_str()),
        "variable",
    )?;
    let mut env = config.env.take().unwrap_or_default();
    let is = |line: &str, name: &str| line.split_once('=').map_or(line, |(n, _)| n) == name;
    for name in &removed.env {
        let had = env.len();
        env.retain(|line| !is(line, name));
        if env.len() == had {
            return Err(not_there("variable", name));
        }
    }
    for setting in &spec.env {
        let Some(value) = setting.value.as_deref() else {
            return Err(format!("{} was sent without a value", setting.name));
        };
        placeholder([value], &setting.name)?;
        let line = format!("{}={value}", setting.name);
        match env.iter().position(|had| is(had, &setting.name)) {
            Some(at) => {
                // There can be two, and the engine reads the last: one stays.
                let mut index = 0;
                env.retain(|had| {
                    index += 1;
                    index <= at + 1 || !is(had, &setting.name)
                });
                env[at] = line;
            }
            None => env.push(line),
        }
    }
    config.env = Some(env);
    Ok(())
}

/// The labels, the same way.
fn labels(
    config: &mut ContainerConfig,
    spec: &ContainerSpec,
    removed: &Removed,
) -> Result<(), String> {
    once(spec.labels.iter().map(|(name, _)| name.as_str()), "label")?;
    let mut labels = config.labels.take().unwrap_or_default();
    for name in &removed.labels {
        if labels.remove(name).is_none() {
            return Err(not_there("label", name));
        }
    }
    for (name, value) in &spec.labels {
        placeholder([value.as_str()], name)?;
        labels.insert(name.clone(), value.clone());
    }
    config.labels = Some(labels);
    Ok(())
}

/// Whether `binding` is the one a form's line names.
fn names(binding: &PortBinding, port: &PodPort, podman: bool) -> bool {
    let has = binding.host_ip.as_deref().unwrap_or_default();
    let open = |ip: &str| ip.is_empty() || ip == "::" || ip == "0.0.0.0";
    let address = match port.host_ip.as_deref() {
        None | Some("") => {
            has.is_empty() || (podman && has == "0.0.0.0") || has == "::" || has == "0.0.0.0"
        }
        Some(ip) => has == ip || (open(ip) && has.is_empty()),
    };
    // A number the engine chose is shown, and isn't the one set.
    let number = binding.host_port.as_deref().unwrap_or_default();
    let unfixed = number.is_empty() || number == "0" || number.contains('-');
    address && (unfixed || number == port.host_port.to_string())
}

/// The published ports: those taken away go, those added are published.
fn ports(
    config: &mut ContainerConfig,
    host: &mut HostConfig,
    spec: &ContainerSpec,
    removed: &Removed,
    podman: bool,
) -> Result<(), String> {
    let mut bindings = host.port_bindings.take().unwrap_or_default();
    let mut exposed = config.exposed_ports.take().unwrap_or_default();
    for port in &removed.ports {
        let key = format!("{}/{}", port.container_port, port.protocol);
        let list = bindings.get_mut(&key).and_then(Option::as_mut);
        // The one with this very number before one that has none of its own.
        let number = port.host_port.to_string();
        let at = list.as_ref().and_then(|list| {
            list.iter()
                .position(|binding| {
                    names(binding, port, podman) && binding.host_port.as_ref() == Some(&number)
                })
                .or_else(|| list.iter().position(|binding| names(binding, port, podman)))
        });
        let (Some(list), Some(at)) = (list, at) else {
            return Err(not_there("port", &key));
        };
        let gone = list.remove(at);
        // Docker lists a port on every address once for each kind.
        if port.host_ip.as_deref().unwrap_or_default().is_empty() {
            list.retain(|binding| {
                !names(binding, port, podman) || binding.host_port != gone.host_port
            });
        }
        if list.is_empty() {
            bindings.remove(&key);
            exposed.retain(|had| *had != key);
        }
    }
    for port in &spec.ports {
        let key = format!("{}/{}", port.container_port, port.protocol);
        bindings
            .entry(key.clone())
            .or_default()
            .get_or_insert_default()
            .push(PortBinding {
                host_ip: port.host_ip.clone().filter(|ip| !ip.is_empty()),
                host_port: Some(port.host_port.to_string()),
            });
        if !exposed.contains(&key) {
            exposed.push(key);
        }
    }
    config.exposed_ports = Some(exposed);
    host.port_bindings = Some(bindings);
    Ok(())
}

/// The folders and volumes: those taken away go, those added are mounted,
/// the rest keep the engine's own words for them (`:z`, `rshared`, a
/// `--mount`).
fn folders(
    old: &mut ContainerInspectResponse,
    config: &mut ContainerConfig,
    host: &mut HostConfig,
    spec: &ContainerSpec,
    removed: &Removed,
) -> Result<(), String> {
    let mut binds = host.binds.take().unwrap_or_default();
    let mut mounts = host.mounts.take().unwrap_or_default();
    let is_folder = |mount: &bollard::models::Mount| {
        matches!(
            mount.typ,
            Some(bollard::models::MountType::BIND | bollard::models::MountType::VOLUME)
        )
    };
    let target_of = |line: &str| line.split(':').nth(1).unwrap_or(line).to_string();
    // The same folder at the same place, only read-only or not: its other
    // options, which no page shows, stay.
    let mut turned: Vec<(&str, &str)> = Vec::new();
    for bind in &spec.binds {
        let gone = removed
            .binds
            .iter()
            .any(|gone| gone.source == bind.source && gone.target == bind.target);
        if gone && turn(&mut binds, &mut mounts, old, bind) {
            turned.push((bind.source.as_str(), bind.target.as_str()));
        }
    }
    for bind in &removed.binds {
        let target = bind.target.as_str();
        if turned.contains(&(bind.source.as_str(), target)) {
            continue;
        }
        let listed = old.mounts.iter().flatten().any(|mount| {
            matches!(mount.typ.as_deref(), Some("bind" | "volume"))
                && mount.destination.as_deref() == Some(target)
        });
        let had = (binds.len(), mounts.len());
        binds.retain(|line| target_of(line) != target);
        mounts.retain(|mount| !is_folder(mount) || mount.target.as_deref() != Some(target));
        if !listed && had == (binds.len(), mounts.len()) {
            return Err(not_there("folder at", target));
        }
        if let Some(listed) = old.mounts.as_mut() {
            listed.retain(|mount| mount.destination.as_deref() != Some(target));
        }
        if let Some(volumes) = config.volumes.as_mut() {
            volumes.retain(|had| had != target);
        }
    }
    for bind in &spec.binds {
        if turned.contains(&(bind.source.as_str(), bind.target.as_str())) {
            continue;
        }
        let taken = binds.iter().any(|line| target_of(line) == bind.target)
            || mounts
                .iter()
                .any(|mount| mount.target.as_deref() == Some(bind.target.as_str()))
            || old
                .mounts
                .iter()
                .flatten()
                .any(|mount| mount.destination.as_deref() == Some(bind.target.as_str()));
        if taken {
            let target: String = bind.target.chars().take(120).collect();
            return Err(format!("there is already a folder at {target}"));
        }
        let ro = if bind.read_only { ":ro" } else { "" };
        binds.push(format!("{}:{}{ro}", bind.source, bind.target));
    }
    host.binds = Some(binds);
    host.mounts = (!mounts.is_empty()).then_some(mounts);
    Ok(())
}

/// Makes the folder `bind` names read-only or writable where it is. `false`
/// if it isn't there as named.
fn turn(
    binds: &mut [String],
    mounts: &mut [bollard::models::Mount],
    old: &mut ContainerInspectResponse,
    bind: &ghostship_proto::create::Bind,
) -> bool {
    let mut found = false;
    for line in binds.iter_mut() {
        let mut parts = line.splitn(3, ':');
        let (source, target) = (parts.next(), parts.next());
        if source != Some(bind.source.as_str()) || target != Some(bind.target.as_str()) {
            continue;
        }
        let mut options: Vec<&str> = parts
            .next()
            .into_iter()
            .flat_map(|options| options.split(','))
            .filter(|option| !matches!(*option, "ro" | "rw"))
            .collect();
        if bind.read_only {
            options.insert(0, "ro");
        }
        let options = options.join(",");
        let colon = if options.is_empty() { "" } else { ":" };
        *line = format!("{}:{}{colon}{options}", bind.source, bind.target);
        found = true;
    }
    for mount in mounts.iter_mut() {
        if mount.source.as_deref() == Some(bind.source.as_str())
            && mount.target.as_deref() == Some(bind.target.as_str())
        {
            mount.read_only = Some(bind.read_only);
            found = true;
        }
    }
    if found {
        for listed in old.mounts.iter_mut().flatten() {
            if listed.destination.as_deref() == Some(bind.target.as_str()) {
                listed.rw = Some(!bind.read_only);
            }
        }
    }
    found
}

/// The swap limit that goes with a new memory limit: none set where the
/// engine's own (twice the memory) was there.
fn swap_for(before: &HostConfig, memory: i64) -> Result<Option<i64>, String> {
    let had = before.memory.unwrap_or(0);
    match before.memory_swap.unwrap_or(0) {
        0 => Ok(None),
        -1 => Ok(Some(-1)),
        swap if had > 0 && swap == had.saturating_mul(2) => Ok(None),
        swap if memory > 0 && swap >= memory => Ok(Some(swap)),
        _ => Err(
            "its swap limit can't stay with that memory limit: change both where it was made"
                .to_string(),
        ),
    }
}

/// Whether a value of the engine's inspect says nothing.
pub(crate) fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(set) => !set,
        Value::Number(number) => number.as_i64() == Some(0),
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.values().all(empty),
    }
}

/// The names under `part` of an inspect answer that `T` doesn't read, and so
/// a container made from it would not get.
fn unread<T: serde::de::DeserializeOwned + serde::Serialize>(
    inspect: &Value,
    part: &str,
) -> Result<Vec<String>, String> {
    let Some(raw) = inspect.get(part).and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let read: T = serde_json::from_value(Value::Object(raw.clone()))
        .map_err(|error| format!("the container's settings couldn't be read ({error})"))?;
    let known = serde_json::to_value(read).map_err(|error| error.to_string())?;
    Ok(raw
        .iter()
        .filter(|(name, value)| !empty(value) && known.get(name.as_str()).is_none())
        .map(|(name, _)| name.clone())
        .collect())
}

/// Settings only Podman has, which the way a container is made again can't
/// ask for, from its own inspect.
pub fn podman_only(inspect: &Value) -> Vec<&'static str> {
    let config = &inspect["Config"];
    let set = |name: &str| !empty(&config[name]);
    let other = |name: &str, usual: &[&str]| {
        config[name]
            .as_str()
            .is_some_and(|value| !value.is_empty() && !usual.contains(&value))
    };
    [
        (set("Secrets"), "secrets"),
        (set("Timezone"), "a time zone"),
        (other("Umask", &["0022", "0000"]), "a umask"),
        (
            other("HealthcheckOnFailureAction", &["none"]),
            "an action for a failing health check",
        ),
        (set("StartupHealthCheck"), "a start-up health check"),
        (
            !empty(&inspect["HostConfig"]["CgroupConf"]),
            "control group settings",
        ),
    ]
    .into_iter()
    .filter_map(|(has, what)| has.then_some(what))
    .collect()
}

/// The container's own MAC address, as its settings say it, where an engine
/// of API 1.44 or later takes one along with a network.
fn own_mac<'a>(inspect: &'a Value, api: &str) -> Option<&'a str> {
    inspect["Config"]["MacAddress"]
        .as_str()
        .filter(|own| !own.is_empty() && crate::update::at_least(api, 1, 44))
}

/// The network the container was made for, where it lists no MAC address:
/// Docker 25 to 28 keep the container's own in its settings and empty the
/// network's once it has stopped. With that address, to be put on it.
pub fn mac_for_network(inspect: &Value, api: &str) -> Option<(String, String)> {
    let own = own_mac(inspect, api)?;
    let mode = match inspect["HostConfig"]["NetworkMode"].as_str()? {
        "default" => "bridge",
        mode => mode,
    };
    let network = inspect["NetworkSettings"]["Networks"].get(mode)?;
    let none = network["MacAddress"].as_str().is_none_or(str::is_empty);
    none.then(|| (mode.to_string(), own.to_string()))
}

/// Whether that address goes along: a network lists it, or it is put on one.
pub fn mac_goes_along(inspect: &Value, api: &str) -> bool {
    let Some(own) = own_mac(inspect, api) else {
        return false;
    };
    let listed = inspect["NetworkSettings"]["Networks"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(_, network)| {
            network["MacAddress"]
                .as_str()
                .is_some_and(|mac| mac.eq_ignore_ascii_case(own))
        });
    listed || mac_for_network(inspect, api).is_some()
}

/// Whether the container has a MAC address of its own that a container made
/// again wouldn't get.
fn mac_would_be_lost(inspect: &Value, api: &str) -> bool {
    inspect["Config"]["MacAddress"]
        .as_str()
        .is_some_and(|own| !own.is_empty())
        && !mac_goes_along(inspect, api)
}

/// The engine's API version.
async fn api_version(socket: &Path) -> Result<String, String> {
    let answer = crate::libpod::fetch(socket, "/version").await?;
    let version: Value = serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
    Ok(version["ApiVersion"]
        .as_str()
        .unwrap_or_default()
        .to_string())
}

/// Docker's inspect of the container `id` as its interface 1.44 words it, and
/// the interface's version. From 1.52 on a stopped container's own MAC address
/// is no longer said. An engine that refuses that version is asked plainly.
async fn said_with_mac(socket: &Path, id: &str) -> Result<(Value, String), String> {
    let api = api_version(socket).await?;
    let path = ["/containers/", id, "/json"].concat();
    let older = if crate::update::at_least(&api, 1, 44) {
        let answer = crate::libpod::fetch(socket, &["/v1.44", &path].concat()).await;
        answer
            .ok()
            .and_then(|answer| serde_json::from_slice(&answer).ok())
    } else {
        None
    };
    let inspect = match older {
        Some(inspect) => inspect,
        None => {
            let answer = crate::libpod::fetch(socket, &path).await?;
            serde_json::from_slice(&answer).map_err(|error| error.to_string())?
        }
    };
    Ok((inspect, api))
}

/// [`mac_for_network`] of the Docker container `id`.
pub async fn stopped_mac(socket: &str, id: &str) -> Result<Option<(String, String)>, String> {
    let (inspect, api) = said_with_mac(Path::new(socket), id).await?;
    Ok(mac_for_network(&inspect, &api))
}

/// [`mac_would_be_lost`] of the Docker container `id`.
pub async fn mac_lost(socket: &str, id: &str) -> Result<bool, String> {
    let (inspect, api) = said_with_mac(Path::new(socket), id).await?;
    Ok(mac_would_be_lost(&inspect, &api))
}

/// Every setting of the container `id` that making it again would lose,
/// by name. Fails where the engine can't be asked: then nothing is edited.
pub async fn not_carried(socket: &str, id: &str, podman: bool) -> Result<Vec<String>, String> {
    let socket = Path::new(socket);
    let path = ["/containers/", id, "/json"].concat();
    let answer = crate::libpod::fetch(socket, &path).await?;
    let inspect: Value = serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
    let mut lost = unread::<ContainerConfig>(&inspect, "Config")?;
    lost.extend(unread::<HostConfig>(&inspect, "HostConfig")?);
    // Docker 25 to 28 say a container's own MAC address twice over, one of
    // the two in a field the way it is made again doesn't have. It goes along
    // with the network it is on.
    if !podman
        && lost.iter().any(|name| name == "MacAddress")
        && mac_goes_along(&inspect, &api_version(socket).await?)
    {
        lost.retain(|name| name != "MacAddress");
    }
    if podman {
        let answer = crate::libpod::get(socket, path.trim_start_matches('/')).await?;
        let inspect: Value = serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
        lost.extend(podman_only(&inspect).into_iter().map(str::to_string));
    }
    Ok(lost)
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
