//! Making a container from Bottleship's form (C5 Task 4): Add (a new
//! one), Duplicate (a new one from another's settings) and Edit (made again
//! in its place, put back if the new one fails). Checked again here: the
//! words, the spec, `stack_powers` for more power, the bind roots, and a
//! protected container is never edited nor its kept values copied, nor
//! its volumes given to another. Without `console`, kept values go only
//! into a container that runs what the first one runs.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, EndpointSettings, HostConfig, NetworkingConfig, PortBinding,
    RestartPolicy, RestartPolicyNameEnum,
};
use bollard::query_parameters::{CreateContainerOptionsBuilder, CreateImageOptionsBuilder};
use ghostship_proto::create::{Bind, ContainerSpec, CreateRequest, refusal, shape_refusal};
use ghostship_proto::podman::PodPort;
use ghostship_proto::stacks::reach::Reach;

use crate::containers::{Target, is_protected, is_quadlet};
use crate::own_data::OwnData;
use crate::update::Outcome;

pub(crate) fn policy(name: &str) -> Option<RestartPolicy> {
    let name = match name {
        "always" => RestartPolicyNameEnum::ALWAYS,
        "unless-stopped" => RestartPolicyNameEnum::UNLESS_STOPPED,
        "on-failure" => RestartPolicyNameEnum::ON_FAILURE,
        _ => return None,
    };
    Some(RestartPolicy {
        name: Some(name),
        maximum_retry_count: None,
    })
}

/// Whether a request leaves every port's address unsaid (an older
/// Bottleship) rather than saying each. A mix of the two is refused.
pub(crate) fn addresses_unsaid(ports: &[PodPort]) -> Result<bool, String> {
    let unsaid = ports.iter().filter(|port| port.host_ip.is_none()).count();
    if unsaid != 0 && unsaid != ports.len() {
        return Err("some ports name an address and some don't: nothing is made".to_string());
    }
    Ok(unsaid == ports.len())
}

/// The engine's body for `spec`, with kept environment values from `kept`
/// (a kept name missing there is left out), and the networks joined after
/// it is made (the first is given at once).
pub fn body_for(
    spec: &ContainerSpec,
    kept: &HashMap<String, String>,
) -> (ContainerCreateBody, Vec<(String, EndpointSettings)>) {
    let env: Vec<String> = spec
        .env
        .iter()
        .filter_map(|setting| {
            let value = setting
                .value
                .clone()
                .or_else(|| kept.get(&setting.name).cloned())?;
            Some(format!("{}={value}", setting.name))
        })
        .collect();
    let mut exposed: Vec<String> = Vec::new();
    let mut bindings: HashMap<String, Option<Vec<PortBinding>>> = HashMap::new();
    for port in &spec.ports {
        let key = format!("{}/{}", port.container_port, port.protocol);
        if !exposed.contains(&key) {
            exposed.push(key.clone());
        }
        bindings
            .entry(key)
            .or_insert_with(|| Some(Vec::new()))
            .get_or_insert_with(Vec::new)
            .push(PortBinding {
                host_ip: port.host_ip.clone().filter(|ip| !ip.is_empty()),
                host_port: Some(port.host_port.to_string()),
            });
    }
    let binds: Vec<String> = spec
        .binds
        .iter()
        .map(|bind| {
            let ro = if bind.read_only { ":ro" } else { "" };
            format!("{}:{}{ro}", bind.source, bind.target)
        })
        .collect();
    let mut networks = spec.networks.clone();
    let host_network = networks.iter().any(|network| network == "host");
    let first = if host_network {
        None
    } else {
        (!networks.is_empty()).then(|| networks.remove(0))
    };
    let host = HostConfig {
        binds: (!binds.is_empty()).then_some(binds),
        port_bindings: (!bindings.is_empty()).then_some(bindings),
        restart_policy: policy(&spec.restart_policy),
        memory: i64::try_from(spec.memory).ok().filter(|memory| *memory > 0),
        nano_cpus: i64::try_from(spec.nano_cpus).ok().filter(|cpus| *cpus > 0),
        privileged: spec.privileged.then_some(true),
        cap_add: (!spec.cap_add.is_empty()).then(|| spec.cap_add.clone()),
        devices: (!spec.devices.is_empty()).then(|| {
            spec.devices
                .iter()
                .map(|device| {
                    let mut parts = device.split(':');
                    let on_host = parts.next().unwrap_or_default().to_string();
                    let inside = parts.next().map_or_else(|| on_host.clone(), str::to_string);
                    bollard::models::DeviceMapping {
                        path_on_host: Some(on_host),
                        path_in_container: Some(inside),
                        cgroup_permissions: Some("rwm".to_string()),
                    }
                })
                .collect()
        }),
        network_mode: if host_network {
            Some("host".to_string())
        } else {
            first.clone()
        },
        ..HostConfig::default()
    };
    let body = ContainerCreateBody {
        image: Some(spec.image.clone()),
        cmd: (!spec.command.is_empty()).then(|| spec.command.clone()),
        entrypoint: (!spec.entrypoint.is_empty()).then(|| spec.entrypoint.clone()),
        env: (!env.is_empty()).then_some(env),
        labels: (!spec.labels.is_empty()).then(|| spec.labels.iter().cloned().collect()),
        hostname: (!spec.hostname.is_empty()).then(|| spec.hostname.clone()),
        exposed_ports: (!exposed.is_empty()).then_some(exposed),
        host_config: Some(host),
        networking_config: first.map(|network| NetworkingConfig {
            endpoints_config: Some(HashMap::from([(network, EndpointSettings::default())])),
        }),
        ..ContainerCreateBody::default()
    };
    let later = if host_network {
        Vec::new()
    } else {
        networks
            .into_iter()
            .map(|network| (network, EndpointSettings::default()))
            .collect()
    };
    (body, later)
}

/// The word that lets hidden values be read on this machine
/// ([`ghostship_proto::reveal::WORD`]): only the machine's own
/// `GHOSTSHIP_ALLOW` gives it.
const VALUES_WORD: &str = ghostship_proto::reveal::WORD;

/// What a container runs and the folders it has, to compare a new one with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Runs {
    pub image: String,
    pub entrypoint: Vec<String>,
    pub command: Vec<String>,
    /// Each volume's name or folder, and where it sits in the container.
    pub mounts: Vec<(String, String)>,
}

/// Why `from`'s hidden values aren't copied into `spec` on a machine
/// without `console` (2026-12-24): the new container must run what `from`
/// runs (the same image by name, the same program) with no folder `from`
/// doesn't have. Otherwise whoever asks could read the values out through
/// a program or a folder of their own choosing.
pub fn kept_refusal(spec: &ContainerSpec, from: &str, old: &Runs) -> Option<String> {
    let same_image = match crate::update::reference(&old.image) {
        Some(_) => crate::images::plain_name(&spec.image) == crate::images::plain_name(&old.image),
        None => spec.image.trim() == old.image.trim(),
    };
    let plain = |folder: &str| folder.trim_end_matches('/').to_string();
    let changed = if !same_image {
        "another image"
    } else if !(spec.entrypoint.is_empty() || spec.entrypoint == old.entrypoint)
        || !(spec.command.is_empty() || spec.command == old.command)
    {
        "another program"
    } else if spec.binds.iter().any(|bind| {
        !old.mounts
            .iter()
            .any(|(source, target)| *source == bind.source && plain(target) == plain(&bind.target))
    }) {
        "a folder or volume it doesn't have"
    } else {
        return None;
    };
    Some(format!(
        "{from}'s hidden values aren't copied into a container with {changed} (this machine doesn't allow \"{VALUES_WORD}\"). Write the values out, or keep its image, program and folders as they are"
    ))
}

/// The environment of `target` as name to value, for kept values; refused
/// for a protected container unless it has `ghostship.allow=inspect`, and,
/// unless the machine allows `console`, for a container that doesn't run
/// what `target` runs ([`kept_refusal`]).
async fn kept_values(
    docker: &Docker,
    target: &Target,
    own_id: &str,
    spec: &ContainerSpec,
    values_allowed: bool,
) -> Result<HashMap<String, String>, String> {
    if is_protected(target, own_id)
        && !crate::inspect::label_lists(target, "ghostship.allow", crate::inspect::WORD)
    {
        return Err(format!(
            "{} is protected: its values aren't copied",
            target.name
        ));
    }
    let found = docker
        .inspect_container(
            &target.id,
            None::<bollard::query_parameters::InspectContainerOptions>,
        )
        .await
        .map_err(|error| format!("can't read {}'s settings: {error}", target.name))?;
    let config = found.config.unwrap_or_default();
    if !values_allowed {
        let mut mounts = Vec::new();
        for mount in found.mounts.unwrap_or_default() {
            let target = mount.destination.unwrap_or_default();
            mounts.extend(
                [mount.name, mount.source]
                    .into_iter()
                    .flatten()
                    .filter(|source| !source.is_empty())
                    .map(|source| (source, target.clone())),
            );
        }
        let old = Runs {
            image: config.image.clone().unwrap_or_default(),
            entrypoint: config.entrypoint.clone().unwrap_or_default(),
            command: config.cmd.clone().unwrap_or_default(),
            mounts,
        };
        if let Some(why) = kept_refusal(spec, &target.name, &old) {
            return Err(why);
        }
    }
    Ok(config
        .env
        .unwrap_or_default()
        .into_iter()
        .filter_map(|line| {
            line.split_once('=')
                .map(|(name, value)| (name.to_string(), value.to_string()))
        })
        .collect())
}

/// The volumes protected containers were seen with, by volume name, with
/// the names of those containers: kept in the data folder
/// (`protected-volumes.json`), so a volume stays theirs while they are
/// stopped or being made again (a quadlet's container is removed when its
/// unit stops; 2026-12-24).
pub type KeptVolumes = std::collections::BTreeMap<String, std::collections::BTreeSet<String>>;

/// The most volumes remembered. A full list takes no new one and drops
/// none: an entry goes only when the engine says its volume is gone.
pub const MAX_KEPT_VOLUMES: usize = 300;
/// The most containers remembered for one volume.
pub const MAX_KEPT_OWNERS: usize = 8;

fn kept_path(data: &std::path::Path) -> std::path::PathBuf {
    data.join("protected-volumes.json")
}

/// The remembered volumes. A file that can't be read is an error, never
/// "none protected" ([`crate::files::read_kept`]).
pub fn kept_volumes(data: &std::path::Path) -> Result<KeptVolumes, String> {
    crate::files::read_kept(&kept_path(data))
}

static KEPT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static KEPT_TROUBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The protected containers whose volumes are in the list already, by id:
/// each is inspected once, not at every container list.
static NOTED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

fn kept_lock() -> std::sync::MutexGuard<'static, ()> {
    KEPT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn save_kept(data: &std::path::Path, all: &KeptVolumes) -> bool {
    let saved = serde_json::to_vec(all)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::files::write_private(&kept_path(data), &bytes));
    if let Err(error) = &saved {
        eprintln!("The list of protected volumes couldn't be saved: {error}");
    }
    saved.is_ok()
}

/// `all` with the volumes seen `now`, and whether one found no room.
/// `None`: nothing to save. A volume two protected containers share is
/// remembered for both, so it stays guarded when one of them goes.
pub fn with_volumes(all: &KeptVolumes, now: &KeptVolumes) -> (Option<KeptVolumes>, bool) {
    let mut next = all.clone();
    let mut full = false;
    for (volume, containers) in now {
        if !next.contains_key(volume) && next.len() >= MAX_KEPT_VOLUMES {
            full = true;
            continue;
        }
        let known = next.entry(volume.clone()).or_default();
        for container in containers {
            if known.contains(container) {
                continue;
            }
            if known.len() >= MAX_KEPT_OWNERS {
                full = true;
                continue;
            }
            known.insert(container.clone());
        }
    }
    ((next != *all).then_some(next), full)
}

/// What a container that isn't protected gives up: the volumes remembered
/// for its name that it has now, as (volume, container). One merely named
/// the same, without the volume, frees nothing.
pub fn freed_by(all: &KeptVolumes, name: &str, has: &[String]) -> Vec<(String, String)> {
    has.iter()
        .filter(|volume| {
            all.get(*volume)
                .is_some_and(|containers| containers.contains(name))
        })
        .map(|volume| (volume.clone(), name.to_string()))
        .collect()
}

/// `all` without `freed` (volume, container). A volume goes when no
/// container is left for it, so one that another protected container was
/// seen with stays. `None`: nothing changes.
pub fn without_owners(all: &KeptVolumes, freed: &[(String, String)]) -> Option<KeptVolumes> {
    let mut next = all.clone();
    for (volume, container) in freed {
        let emptied = next
            .get_mut(volume)
            .is_some_and(|containers| containers.remove(container) && containers.is_empty());
        if emptied {
            next.remove(volume);
        }
    }
    (next != *all).then_some(next)
}

/// The named volumes `binds` asks for that the container being edited
/// doesn't have already (`had`: its named volumes, and whether it can
/// write to each). One it has is kept, unless the new mount could write
/// where the old one only read.
pub fn asked_volumes<'a>(binds: &'a [Bind], had: &HashMap<String, bool>) -> Vec<&'a str> {
    binds
        .iter()
        .filter(|bind| !bind.source.starts_with('/'))
        .filter(|bind| {
            !had.get(&bind.source)
                .is_some_and(|writable| *writable || bind.read_only)
        })
        .map(|bind| bind.source.as_str())
        .collect()
}

/// Why a container can't be renamed `to`, or `None` (2026-12-24). A
/// container that has a remembered volume, has the name it is remembered
/// for and isn't protected frees that volume ([`freed_by`]): the label was
/// taken off on the machine. So that such a container can't be arranged
/// through Ghostship, the name isn't given to another container. With
/// `stack_powers`: any name.
pub fn name_refusal(
    data: &std::path::Path,
    to: &str,
    powers: bool,
) -> Result<Option<String>, String> {
    if powers {
        return Ok(None);
    }
    Ok(kept_volumes(data)?
        .iter()
        .find(|(_, containers)| containers.contains(to))
        .map(|(volume, _)| {
            format!(
                "the name {to} is kept: a protected container by that name had the volume {volume} on this machine, and the volume is still guarded. Pick another name"
            )
        }))
}

/// Remembers `now`. `Ok(full)`: whether one found no room. A list that
/// can't be read or saved is an error and is never written over.
pub fn remember_volumes(data: &std::path::Path, now: &KeptVolumes) -> Result<bool, String> {
    let _one = kept_lock();
    let (next, full) = with_volumes(&kept_volumes(data)?, now);
    match next {
        Some(next) if !save_kept(data, &next) => {
            Err("the list of protected volumes couldn't be saved".to_string())
        }
        _ => Ok(full),
    }
}

fn forget_volumes(data: &std::path::Path, gone: &[String]) {
    let _one = kept_lock();
    if let Ok(mut all) = kept_volumes(data) {
        all.retain(|volume, _| !gone.contains(volume));
        save_kept(data, &all);
    }
}

fn release_volumes(data: &std::path::Path, freed: &[(String, String)]) {
    let _one = kept_lock();
    if let Ok(all) = kept_volumes(data)
        && let Some(next) = without_owners(&all, freed)
    {
        save_kept(data, &next);
    }
}

/// The names of a container's named volumes.
fn named_mounts(found: &bollard::models::ContainerInspectResponse) -> Vec<String> {
    found
        .mounts
        .iter()
        .flatten()
        .filter_map(|mount| mount.name.clone())
        .filter(|name| !name.is_empty())
        .collect()
}

/// Whether the engine still has the volume: `Ok(false)` only when it says
/// the volume is gone (404).
async fn volume_exists(docker: &Docker, volume: &str) -> Result<bool, String> {
    match docker.inspect_volume(volume).await {
        Ok(_) => Ok(true),
        Err(bollard::errors::Error::DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(false),
        Err(error) => Err(format!("can't read the volume {volume}: {error}")),
    }
}

/// What a container list says about the remembered volumes (`protected`
/// and `others`: id and name). The protected containers' volumes are
/// remembered ([`note_volumes`]). Then a container that isn't protected,
/// has the name a volume is remembered for and has that volume frees it:
/// the label was taken off on the machine, and the volume is that
/// container's to edit again. Such a container is never one Bottleship
/// arranged: a new container with a remembered volume is refused, Edit
/// keeps the name and only the volumes the old one had, Duplicate is
/// refused, and Rename onto such a name is refused ([`name_refusal`]).
pub async fn note_protected(
    docker: &Docker,
    data: &std::path::Path,
    protected: &[(String, String)],
    others: &[(String, String)],
) {
    // The list is read in the loop that answers Bottleship: what isn't read
    // in time is tried again at a later list.
    let until = tokio::time::Instant::now() + crate::containers::DETAILS_LIMIT;
    note_volumes(docker, data, protected, until).await;
    let Ok(kept) = kept_volumes(data) else {
        return;
    };
    let mut freed = Vec::new();
    for (id, name) in others {
        if !kept.values().any(|containers| containers.contains(name)) {
            continue;
        }
        let Some(found) = crate::containers::details_by(docker, id, until).await else {
            continue;
        };
        freed.extend(freed_by(&kept, name, &named_mounts(&found)));
    }
    if !freed.is_empty() {
        release_volumes(data, &freed);
    }
}

/// Remembers the volumes of the protected containers of a container list.
/// Each container is read once; one that can't be read or remembered is
/// tried again at the next list. When the list is full, the volumes the
/// engine says are gone make room.
async fn note_volumes(
    docker: &Docker,
    data: &std::path::Path,
    protected: &[(String, String)],
    until: tokio::time::Instant,
) {
    let known = |id: &String| {
        NOTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(id)
    };
    let mut now = KeptVolumes::new();
    let mut read = Vec::new();
    for (id, name) in protected.iter().filter(|(id, _)| !known(id)) {
        let Some(found) = crate::containers::details_by(docker, id, until).await else {
            continue;
        };
        for volume in named_mounts(&found) {
            now.entry(volume).or_default().insert(name.clone());
        }
        read.push(id.clone());
    }
    if read.is_empty() {
        return;
    }
    let noted = || {
        NOTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(read.iter().cloned());
    };
    match remember_volumes(data, &now) {
        Ok(false) => noted(),
        Ok(true) => {
            // Full: the volumes the engine says are gone make room, once.
            let mut gone = Vec::new();
            let until = tokio::time::Instant::now() + crate::containers::DETAILS_LIMIT;
            for volume in kept_volumes(data).unwrap_or_default().into_keys() {
                let there = tokio::time::timeout_at(until, volume_exists(docker, &volume)).await;
                if matches!(there, Ok(Ok(false))) {
                    gone.push(volume);
                }
            }
            if !gone.is_empty() {
                forget_volumes(data, &gone);
            }
            if !matches!(remember_volumes(data, &now), Ok(false)) {
                crate::files::say_once(
                    &KEPT_TROUBLE,
                    "The list of protected volumes is full: a newer protected container's volumes are guarded only while that container exists.",
                );
            }
            noted();
        }
        Err(why) => crate::files::say_once(&KEPT_TROUBLE, &why),
    }
}

/// Why `spec` may not have one of its named volumes, or `None`
/// (2026-12-24): a volume of a protected container (Ghostship's own,
/// Bottleship, Caddy, or one labelled `ghostship.protected`) isn't given to
/// another container. Ghostship's own volume holds this machine's key and
/// what it allows: never. The others: only with `stack_powers`. A volume a
/// protected container was seen with ([`KeptVolumes`]) counts while the
/// engine still has it, whether or not that container exists just now.
/// `old`: the container an Edit makes again. A volume it has already is
/// kept ([`asked_volumes`]): a site's files shared with Caddy stay the
/// site's. Duplicate makes another container, so it asks for each volume.
async fn volume_refusal(
    docker: &Docker,
    data: &std::path::Path,
    spec: &ContainerSpec,
    old: Option<&Target>,
    own_id: &str,
    powers: bool,
) -> Result<Option<String>, String> {
    let named: Vec<&str> = spec
        .binds
        .iter()
        .map(|bind| bind.source.as_str())
        .filter(|source| !source.starts_with('/'))
        .collect();
    if named.is_empty() {
        return Ok(None);
    }
    let mut had = HashMap::new();
    if let Some(old) = old {
        let found = docker
            .inspect_container(&old.id, None)
            .await
            .map_err(|error| {
                format!(
                    "can't read {}, so the volumes it has aren't known: {error}",
                    old.name
                )
            })?;
        for mount in found.mounts.iter().flatten() {
            if let Some(name) = mount.name.clone().filter(|name| !name.is_empty()) {
                let writable = mount.rw.unwrap_or(true);
                *had.entry(name).or_insert(false) |= writable;
            }
        }
    }
    let asked = asked_volumes(&spec.binds, &had);
    let containers = docker
        .list_containers(Some(
            bollard::query_parameters::ListContainersOptionsBuilder::default()
                .all(true)
                .build(),
        ))
        .await
        .map_err(|error| format!("can't read this machine's containers: {error}"))?;
    for container in containers {
        let Some(id) = container.id else { continue };
        let found = match docker.inspect_container(&id, None).await {
            Ok(found) => found,
            // Removed meanwhile: it has no volume any more.
            Err(bollard::errors::Error::DockerResponseServerError {
                status_code: 404, ..
            }) => continue,
            // Any other answer: its volumes aren't known, so nothing is
            // given away.
            Err(error) => {
                return Err(format!(
                    "can't read one of this machine's containers, so its volumes aren't known: {error}"
                ));
            }
        };
        let volumes: Vec<String> = found
            .mounts
            .iter()
            .flatten()
            .filter_map(|mount| mount.name.clone())
            .filter(|name| named.contains(&name.as_str()))
            .collect();
        if volumes.is_empty() {
            continue;
        }
        let name = found
            .name
            .clone()
            .unwrap_or_default()
            .trim_start_matches('/')
            .to_string();
        // Ghostship's own were refused before ([`OwnData`]).
        if own_id.len() >= 12 && id.starts_with(own_id) {
            continue;
        }
        // The very container an Edit makes again keeps its own volumes,
        // and so does one that shares a volume with a protected container.
        if name == spec.name {
            continue;
        }
        let Some(volume) = volumes
            .iter()
            .find(|volume| asked.contains(&volume.as_str()))
        else {
            continue;
        };
        let config = found.config.unwrap_or_default();
        let mut images = vec![config.image.unwrap_or_default()];
        if let Some(image) = found.image.as_deref().filter(|image| !image.is_empty()) {
            // Its image's names say whether it is protected: unknown is
            // refused, as above.
            match docker.inspect_image(image).await {
                Ok(inspected) => {
                    images.extend(inspected.repo_tags.unwrap_or_default());
                    images.extend(inspected.repo_digests.unwrap_or_default());
                }
                Err(bollard::errors::Error::DockerResponseServerError {
                    status_code: 404, ..
                }) => {}
                Err(error) => {
                    return Err(format!(
                        "can't read the image of {name}, so it isn't known whether its volumes are protected: {error}"
                    ));
                }
            }
        }
        let target = Target {
            id: id.clone(),
            name: name.clone(),
            images,
            labels: config.labels.unwrap_or_default(),
        };
        if is_protected(&target, own_id) && !powers {
            return Ok(Some(format!(
                "the volume {volume} is {name}'s, which is protected: another container can't have it"
            )));
        }
    }
    if powers {
        return Ok(None);
    }
    // The ones remembered: an unreadable list refuses.
    let kept = kept_volumes(data)?;
    let mut gone = Vec::new();
    for volume in &asked {
        let Some(containers) = kept.get(*volume) else {
            continue;
        };
        if volume_exists(docker, volume).await? {
            let container = containers
                .first()
                .map_or("a protected container", String::as_str);
            return Ok(Some(format!(
                "the volume {volume} is {container}'s, which is protected: another container can't have it"
            )));
        }
        gone.push((*volume).to_string());
    }
    if !gone.is_empty() {
        forget_volumes(data, &gone);
    }
    Ok(None)
}

pub async fn pull(
    docker: &Docker,
    image: &str,
    login: Option<&bollard::auth::DockerCredentials>,
) -> Result<(), String> {
    use futures_util::StreamExt;
    let slow = docker
        .clone()
        .with_timeout(std::time::Duration::from_secs(600));
    let mut pulling = slow.create_image(
        Some(CreateImageOptionsBuilder::new().from_image(image).build()),
        None,
        login.cloned(),
    );
    while let Some(step) = pulling.next().await {
        step.map_err(|error| format!("the image couldn't be downloaded ({error})"))?;
    }
    Ok(())
}

/// The most words of a command typed into an Edit.
const MAX_WORDS: usize = 256;

/// The login for an image's registry, asked for the image really downloaded.
pub type Login<'a> = &'a (dyn Fn(&str) -> Option<bollard::auth::DockerCredentials> + Sync);

/// Does what `asked` says. `bind_roots`: the machine's
/// `GHOSTSHIP_STACK_BIND_ROOTS`. Edit answers the update's outcome words.
// Each is a separate thing the caller knows.
#[allow(clippy::too_many_arguments)]
pub async fn create(
    docker: &Docker,
    asked: &CreateRequest,
    allowed: &[String],
    bind_roots: &[String],
    own_id: &str,
    data: &std::path::Path,
    login: Login<'_>,
    socket: &str,
    walk: &(dyn Fn(&str) -> Option<String> + Sync),
    // Ghostship's own volumes and data folder, given to nothing.
    own: &OwnData,
    // An Edit: called once it has passed every check, before anything is
    // changed.
    under_way: &(dyn Fn() + Sync),
) -> Result<String, String> {
    let spec = &asked.spec;
    // An Edit's powers and folders are judged on the finished container.
    let why = if asked.replace {
        shape_refusal(spec, allowed)
    } else {
        refusal(spec, allowed, bind_roots)
    };
    if let Some(why) = why {
        return Err(why);
    }
    if spec.pod.is_some() {
        return Err(
            "a container joins a pod through Stacks (a .container file with Pod=)".to_string(),
        );
    }
    // A copy would be made from the form alone and lose every other setting.
    if asked.from.is_some() && !asked.replace {
        return Err(
            "Duplicate is off: a copy would lose the settings the form doesn't show".to_string(),
        );
    }
    let changed = match (&asked.changed, asked.replace) {
        (Some(changed), true) => changed.clone(),
        (None, true) => {
            return Err(
                "update Bottleship first: it doesn't say what was changed, so settings could be lost"
                    .to_string(),
            );
        }
        (_, false) => Vec::new(),
    };
    let from = match &asked.from {
        Some(name) => Some(crate::containers::find(docker, name).await?),
        None => None,
    };
    let has = |word: &str| allowed.iter().any(|allowed| allowed == word);
    // A mix of said and unsaid port addresses is refused before anything else.
    addresses_unsaid(&spec.ports)?;
    let old = from.as_ref().filter(|_| asked.replace);
    // An Edit's are judged on the finished container.
    if !asked.replace
        && let Some(why) = spec.binds.iter().find_map(|bind| {
            let source = bind.source.clone();
            let reach = if source.starts_with('/') {
                Reach::Path(source)
            } else {
                Reach::Volume(source)
            };
            own.refusal(&reach, has("stack_powers"))
        })
    {
        return Err(why);
    }
    if let Some(why) = volume_refusal(docker, data, spec, old, own_id, has("stack_powers")).await? {
        return Err(why);
    }
    if let Some(why) = asked.removed.refusal() {
        return Err(why);
    }
    // An Edit sends only what it sets; the rest stays in the container.
    let needs_kept = !asked.replace && spec.env.iter().any(|setting| setting.value.is_none());
    let kept = match (&from, needs_kept) {
        (Some(from), true) => kept_values(docker, from, own_id, spec, has(VALUES_WORD)).await?,
        (None, true) => return Err("a value to keep needs the container it came from".to_string()),
        (_, false) => HashMap::new(),
    };
    if asked.replace {
        let Some(target) = from else {
            return Err("Edit needs the container it changes".to_string());
        };
        if is_protected(&target, own_id) {
            return Err(format!("{} is protected", target.name));
        }
        if is_quadlet(&target) {
            return Err(format!(
                "{} is run by systemd (a quadlet): change its file in Stacks",
                target.name
            ));
        }
        if target.name != spec.name {
            return Err("Edit keeps the name: rename it on its own".to_string());
        }
        let machine = Machine {
            own_id,
            data,
            socket,
            bind_roots,
            walk,
            own,
            powers: has("stack_powers"),
            console: has(VALUES_WORD),
        };
        return edit(docker, asked, &changed, &target, &machine, login, under_way).await;
    }
    // Only now: a request refused above has downloaded nothing.
    if spec.pull {
        pull(docker, &spec.image, login(&spec.image).as_ref()).await?;
    }
    let (body, later) = body_for(spec, &kept);
    let set = crate::unreported::Unreported::set_on(body.host_config.as_ref());
    let made = docker
        .create_container(
            Some(
                CreateContainerOptionsBuilder::new()
                    .name(&spec.name)
                    .build(),
            ),
            body,
        )
        .await
        .map_err(|error| format!("the container couldn't be made ({error})"))?;
    // The container is made either way. Only Podman leaves things unsaid.
    if crate::update::is_podman(docker).await
        && let Err(why) = crate::unreported::remember(docker, data, &made.id, &set).await
    {
        eprintln!("{why}");
    }
    for (network, endpoint) in later {
        docker
            .connect_network(
                &network,
                bollard::models::NetworkConnectRequest {
                    container: made.id.clone(),
                    endpoint_config: Some(endpoint),
                },
            )
            .await
            .map_err(|error| {
                format!(
                    "made {}, but it couldn't join {network} ({error})",
                    spec.name
                )
            })?;
    }
    if asked.start {
        docker
            .start_container(
                &made.id,
                None::<bollard::query_parameters::StartContainerOptions>,
            )
            .await
            .map_err(|error| format!("made {}, but it didn't start ({error})", spec.name))?;
        return Ok(format!("made and started {}", spec.name));
    }
    Ok(format!("made {}", spec.name))
}

/// What this machine says about an Edit.
struct Machine<'a> {
    own_id: &'a str,
    data: &'a std::path::Path,
    socket: &'a str,
    bind_roots: &'a [String],
    walk: &'a (dyn Fn(&str) -> Option<String> + Sync),
    own: &'a OwnData,
    /// `stack_powers`.
    powers: bool,
    /// `console`.
    console: bool,
}

/// The Edit itself, once the request has passed [`create`]'s own checks.
async fn edit(
    docker: &Docker,
    asked: &CreateRequest,
    changed: &[String],
    target: &Target,
    machine: &Machine<'_>,
    login: Login<'_>,
    under_way: &(dyn Fn() + Sync),
) -> Result<String, String> {
    let spec = &asked.spec;
    // An Edit stops the container, removes it and makes another: a label
    // that refuses one of those refuses the Edit.
    let denied = target.labels.get("ghostship.deny").and_then(|words| {
        words.split(',').map(str::trim).find(|denied| {
            ["create", "edit", "update", "remove", "stop"]
                .iter()
                .any(|word| denied.eq_ignore_ascii_case(word))
        })
    });
    if let Some(word) = denied {
        return Err(format!(
            "{}'s label ghostship.deny refuses \"{word}\", which an Edit does",
            target.name
        ));
    }
    let new_image = changed.iter().any(|field| field == "image");
    let found = docker
        .inspect_container(&target.id, None)
        .await
        .map_err(|error| format!("can't read {} ({error})", target.name))?;
    let new_words = changed
        .iter()
        .any(|field| field == "command" || field == "entrypoint");
    if new_words && spec.command.len() + spec.entrypoint.len() > MAX_WORDS {
        return Err("the command has too many words to be typed here".to_string());
    }
    let had = found
        .config
        .and_then(|config| config.image)
        .unwrap_or_default();
    // What the form holds counts only where the image was changed.
    let image = if new_image { &spec.image } else { &had };
    if spec.pull {
        // The same name downloaded again only where the image it runs came
        // from there: one built here would be swapped for a stranger's.
        if crate::images::plain_name(image) == crate::images::plain_name(&had)
            && crate::update::reference(&had).is_some()
            && let Some(why) =
                crate::update::refusal_for(docker, target, login(image).as_ref(), true).await?
        {
            return Err(why);
        }
        pull(docker, image, login(image).as_ref()).await?;
    }
    let held = held_volumes(docker, machine.data, machine.own_id).await?;
    // The volumes the containers it borrows folders from have now.
    let mut borrowed = BTreeSet::new();
    let from = found.host_config.and_then(|host| host.volumes_from);
    for other in from.into_iter().flatten() {
        let other = other.split(':').next().unwrap_or_default();
        let other = docker
            .inspect_container(other, None)
            .await
            .map_err(|error| {
                format!(
                    "can't read a container {} borrows folders from ({error})",
                    target.name
                )
            })?;
        borrowed.extend(named_mounts(&other));
        // The folders it borrows aren't in the finished container's list.
        let theirs = other
            .id
            .iter()
            .map(|id| Reach::Container(id.clone()))
            .chain(
                other
                    .mounts
                    .iter()
                    .flatten()
                    .filter(|mount| mount.typ.as_deref() == Some("bind"))
                    .filter_map(|mount| mount.source.clone())
                    .map(Reach::Path),
            );
        // One above the data folder it borrows already: an edit that reaches
        // further is refused for the borrowing itself ([`crate::edit_rules`]).
        for reach in theirs {
            if let Some(why) = machine.own.refusal(&reach, true) {
                return Err(format!("{}: {why}", target.name));
            }
        }
    }
    let podman = crate::update::is_podman(docker).await;
    // The rules count a value shown only in part as not seen.
    let unseen =
        |name: &str, value: &str| crate::inspect::value_unseen(target, machine.own_id, name, value);
    let outcome = crate::update::edit(
        docker,
        machine.socket,
        target,
        machine.data,
        image,
        changed,
        |old| crate::edit::patch(old, spec, &asked.removed, changed, podman),
        |judge| {
            if !judge.same_image && !new_image && !spec.pull {
                return Err(format!(
                    "{}'s image name now means another image than the one it runs: update it first, or tick download",
                    target.name
                ));
            }
            crate::edit_rules::check(&crate::edit_rules::Judged {
                name: &target.name,
                was: judge.was,
                will: judge.will,
                body: judge.body,
                spec,
                changed,
                same_image: judge.same_image,
                powers: machine.powers,
                console: machine.console,
                bind_roots: machine.bind_roots,
                walk: machine.walk,
                own: machine.own,
                borrowed: &borrowed,
                image: judge.image,
                guarded: &held.guarded,
                hidden: &unseen,
            })
        },
        under_way,
    )
    .await;
    match outcome {
        Outcome::Updated | Outcome::UpToDate => {
            Ok(format!("made {} again with the new settings", spec.name))
        }
        Outcome::UpdatedWith(left) => Ok(format!(
            "made {} again with the new settings; {left}",
            spec.name
        )),
        Outcome::PutBack(why) => Err(format!(
            "the new settings failed ({why}); the old container is back"
        )),
        Outcome::NotUpdated(why) | Outcome::Broken(why) | Outcome::Unsettled(why) => Err(why),
    }
}

/// What [`held_volumes`] found.
#[derive(Default)]
struct Held {
    guarded: BTreeMap<String, String>,
}

/// The volumes of protected containers with the container's name: those there
/// now, and those remembered that still exist. Ghostship's own aren't among
/// them ([`OwnData`] has those). What can't be read refuses.
async fn held_volumes(
    docker: &Docker,
    data: &std::path::Path,
    own_id: &str,
) -> Result<Held, String> {
    let unread = |error: bollard::errors::Error| {
        format!("can't read this machine's containers, so their volumes aren't known: {error}")
    };
    let containers = docker
        .list_containers(Some(
            bollard::query_parameters::ListContainersOptionsBuilder::default()
                .all(true)
                .build(),
        ))
        .await
        .map_err(unread)?;
    let mut held = Held::default();
    for id in containers.into_iter().filter_map(|container| container.id) {
        let found = match docker.inspect_container(&id, None).await {
            Ok(found) => found,
            Err(bollard::errors::Error::DockerResponseServerError {
                status_code: 404, ..
            }) => continue,
            Err(error) => return Err(unread(error)),
        };
        let volumes: Vec<String> = named_mounts(&found);
        if own_id.len() >= 12 && id.starts_with(own_id) {
            continue;
        }
        if volumes.is_empty() {
            continue;
        }
        let name = found
            .name
            .clone()
            .unwrap_or_default()
            .trim_start_matches('/')
            .to_string();
        let config = found.config.unwrap_or_default();
        let mut images = vec![config.image.unwrap_or_default()];
        if let Some(image) = found.image.as_deref().filter(|image| !image.is_empty()) {
            match docker.inspect_image(image).await {
                Ok(inspected) => {
                    images.extend(inspected.repo_tags.unwrap_or_default());
                    images.extend(inspected.repo_digests.unwrap_or_default());
                }
                Err(bollard::errors::Error::DockerResponseServerError {
                    status_code: 404, ..
                }) => {}
                Err(error) => return Err(unread(error)),
            }
        }
        let target = Target {
            id: id.clone(),
            name: name.clone(),
            images,
            labels: config.labels.unwrap_or_default(),
        };
        if is_protected(&target, own_id) {
            for volume in volumes {
                held.guarded.insert(volume, name.clone());
            }
        }
    }
    for (volume, containers) in kept_volumes(data)? {
        if !held.guarded.contains_key(&volume) && volume_exists(docker, &volume).await? {
            let container = containers
                .first()
                .map_or("a protected container", String::as_str);
            held.guarded.insert(volume.clone(), container.to_string());
        }
    }
    Ok(held)
}

#[cfg(test)]
#[path = "create_tests.rs"]
mod tests;
