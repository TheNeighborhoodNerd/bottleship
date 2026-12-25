//! Images, volumes and networks with their disk use, and removing the unused
//! ones (C1 task 3, spec 3.4). Removal goes one item at a time through
//! Ghostship's own rules ([`kept_reason`]), never through the engine's prune
//! calls: Portainer on Podman marks a stopped quadlet's volume "Unused" and
//! lets it go, which these rules prevent.
//!
//! Quadlet names come from two places, joined (a name either one gives is
//! kept): the quadlet files Ghostship is shown ([`quadlet_names`]) and the
//! units systemd generated from them ([`names_from_exec_start`]). The caller
//! reads both; this module only works them out.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use bollard::Docker;
use bollard::models::{ContainerSummary, ImageSummary, Network, Volume};
use bollard::query_parameters::{
    ListContainersOptionsBuilder, ListImagesOptionsBuilder, ListNetworksOptions,
    ListVolumesOptions, RemoveImageOptionsBuilder, RemoveVolumeOptionsBuilder,
};
use ghostship_proto::storage::{
    DiskTotals, ImageUse, MAX_ITEMS, MAX_PRUNE_NAMES, NetworkUse, PruneWhat, Pruned, StoragePage,
    StoragePart, VolumeUse,
};
use serde_json::Value;

/// Networks every engine makes for itself.
pub const BUILT_IN_NETWORKS: [&str; 5] = [
    "bridge",
    "host",
    "none",
    "podman",
    "podman-default-kube-network",
];

/// The reason given on Podman when Ghostship can't see the quadlets.
pub const NO_QUADLET_FOLDERS: &str =
    "set GHOSTSHIP_QUADLETS so Ghostship can see which volumes quadlets use";

/// What containers use, running or stopped: image ids, volume names,
/// network names, each with how many containers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Uses {
    pub images: HashMap<String, u32>,
    pub volumes: HashMap<String, u32>,
    pub networks: HashMap<String, u32>,
}

/// Names quadlets give to images, volumes and networks.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct QuadletNames {
    pub images: HashSet<String>,
    pub volumes: HashSet<String>,
    pub networks: HashSet<String>,
    /// Whether Ghostship could look at all (quadlet folders given, or
    /// systemd asked). Without it, on Podman, every volume is kept.
    pub folders_known: bool,
}

impl QuadletNames {
    /// Both sources together: a name either one gives is kept.
    pub fn join(mut self, other: Self) -> Self {
        self.images.extend(other.images);
        self.volumes.extend(other.volumes);
        self.networks.extend(other.networks);
        self.folders_known |= other.folders_known;
        self
    }
}

/// One image, volume or network, as [`kept_reason`] judges it.
#[derive(Debug, Clone, Copy)]
pub enum Item<'a> {
    Image {
        id: &'a str,
        tags: &'a [String],
        labels: &'a HashMap<String, String>,
    },
    Volume {
        name: &'a str,
        labels: &'a HashMap<String, String>,
    },
    Network {
        name: &'a str,
        labels: &'a HashMap<String, String>,
    },
}

/// `nginx`, `docker.io/library/nginx:latest` and `nginx:latest` are one
/// image: the reference with its tag and without Docker Hub's prefixes.
pub fn same_image(reference: &str) -> String {
    let full = crate::update::reference(reference).unwrap_or_else(|| reference.trim().to_owned());
    for prefix in [
        "docker.io/library/",
        "index.docker.io/library/",
        "docker.io/",
        "library/",
    ] {
        if let Some(rest) = full.strip_prefix(prefix) {
            return rest.to_owned();
        }
    }
    full
}

/// Why Ghostship won't remove `item`, or `None` if it may. `podman`: the
/// engine is Podman (quadlets may exist). `protected_images`: the image ids
/// of protected containers (Ghostship, Bottleship, Caddy, labelled ones).
pub fn kept_reason(
    item: &Item<'_>,
    uses: &Uses,
    quadlets: &QuadletNames,
    podman: bool,
    protected_images: &HashSet<String>,
) -> Option<String> {
    let labels = match item {
        Item::Image { labels, .. } | Item::Volume { labels, .. } | Item::Network { labels, .. } => {
            labels
        }
    };
    if labels
        .get("ghostship.protected")
        .is_some_and(|value| !value.trim().eq_ignore_ascii_case("false"))
    {
        return Some("labelled ghostship.protected".to_owned());
    }
    if labels
        .get("ghostship.deny")
        .is_some_and(|value| value.split(',').any(|word| word.trim() == "prune"))
    {
        return Some("its ghostship.deny label lists prune".to_owned());
    }
    match item {
        Item::Image { id, tags, .. } => {
            if protected_images.contains(*id) {
                return Some("the image of a protected container".to_owned());
            }
            // Ghostship's, Bottleship's or Caddy's own image, even with no
            // container right now (between a compose down and up).
            if tags
                .iter()
                .any(|tag| crate::containers::is_protected_image(tag))
            {
                return Some("the image of a protected container".to_owned());
            }
            if uses.images.contains_key(*id) {
                return Some("used by a container".to_owned());
            }
            if tags
                .iter()
                .any(|tag| quadlets.images.contains(&same_image(tag)))
            {
                return Some("named in a quadlet file".to_owned());
            }
            if podman && !quadlets.folders_known && tags.iter().any(|tag| tag.contains("systemd-"))
            {
                return Some(NO_QUADLET_FOLDERS.to_owned());
            }
        }
        Item::Volume { name, .. } => {
            if uses.volumes.contains_key(*name) {
                return Some("used by a container".to_owned());
            }
            if let Some(project) = labels.get("com.docker.compose.project") {
                return Some(format!("belongs to stack {project}"));
            }
            if quadlets.volumes.contains(*name) {
                return Some("named in a quadlet file".to_owned());
            }
            if podman && !quadlets.folders_known {
                return Some(NO_QUADLET_FOLDERS.to_owned());
            }
        }
        Item::Network { name, .. } => {
            if BUILT_IN_NETWORKS.contains(name) {
                return Some("a built-in network".to_owned());
            }
            if uses.networks.contains_key(*name) {
                return Some("used by a container".to_owned());
            }
            if let Some(project) = labels.get("com.docker.compose.project") {
                return Some(format!("belongs to stack {project}"));
            }
            if quadlets.networks.contains(*name) {
                return Some("named in a quadlet file".to_owned());
            }
            if podman && !quadlets.folders_known && name.starts_with("systemd-") {
                return Some(NO_QUADLET_FOLDERS.to_owned());
            }
        }
    }
    None
}

/// Why this machine refuses `what`, or `None` if its allow words permit it.
pub fn prune_refusal(what: &PruneWhat, allowed: &[String]) -> Option<String> {
    let word = what.word();
    (!allowed.iter().any(|given| given == word))
        .then(|| format!("this machine doesn't allow \"{word}\""))
}

// ------------------------------------------------------------ quadlet names

/// A volume source that names a volume: not a path, not empty.
fn named_volume(source: &str) -> Option<&str> {
    let source = source.trim();
    (!source.is_empty()
        && !source.starts_with('/')
        && !source.starts_with('.')
        && !source.starts_with('%'))
    .then_some(source)
}

/// A network value that names a network: not a mode such as `host`.
fn named_network(value: &str) -> Option<&str> {
    let name = value.split(':').next().unwrap_or(value).trim();
    let mode = name.is_empty()
        || ["host", "none", "private", "bridge", "pasta", "slirp4netns"].contains(&name)
        || value.starts_with("container:")
        || value.starts_with("ns:");
    (!mode).then_some(name)
}

/// `type=volume,source=data,destination=/d` → `data`.
fn mount_volume(value: &str) -> Option<&str> {
    let mut is_volume = false;
    let mut source = None;
    for part in value.split(',') {
        let (key, given) = part.split_once('=').unwrap_or((part, ""));
        match key.trim() {
            "type" => is_volume = given.trim() == "volume",
            "source" | "src" => source = Some(given),
            _ => {}
        }
    }
    if is_volume {
        source.and_then(named_volume)
    } else {
        None
    }
}

/// Options of `podman run`, `create` and `pod create` that stand alone (no
/// value after them). Every other `--option` without `=` takes the next
/// word as its value.
const NO_VALUE: [&str; 18] = [
    "-d",
    "--detach",
    "--rm",
    "--replace",
    "--init",
    "--privileged",
    "--read-only",
    "-t",
    "--tty",
    "-i",
    "--interactive",
    "--no-hosts",
    "--no-healthcheck",
    "--ignore",
    "--quiet",
    "-q",
    "--publish-all",
    "-P",
];

/// The names one generated unit's `ExecStart` gives (its arguments, the
/// program first). `podman run` and `create`: `-v`/`--volume` and `--mount`
/// volumes, `--network`, and the image (the first word that is not an
/// option). `pod create`: volumes and networks. `volume create`,
/// `network create`: the last word. `image pull`: the image. `build`:
/// `--tag`.
pub fn names_from_exec_start(argv: &[String]) -> QuadletNames {
    let mut names = QuadletNames {
        folders_known: true,
        ..QuadletNames::default()
    };
    let words: Vec<&str> = argv.iter().map(String::as_str).skip(1).collect();
    // The subcommand: the first words that are not options (global options
    // such as `--log-level=debug` may come first).
    let command: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| !word.starts_with('-'))
        .take(2)
        .collect();
    let last = words.last().copied().unwrap_or("");
    match command.as_slice() {
        ["volume", "create", ..] => {
            names.volumes.extend(named_volume(last).map(str::to_owned));
            return names;
        }
        ["network", "create", ..] => {
            names
                .networks
                .extend(named_network(last).map(str::to_owned));
            return names;
        }
        ["image", "pull", ..] | ["pull", ..] => {
            if !last.starts_with('-') {
                names.images.insert(same_image(last));
            }
            return names;
        }
        _ => {}
    }
    let (start, wants_image) = match command.as_slice() {
        ["run" | "create", ..] => (1, true),
        ["pod", "create", ..] | ["build", ..] => (2, false),
        _ => return names,
    };
    let Some(at) = words.iter().position(|word| *word == command[0]) else {
        return names;
    };
    let mut rest = words.iter().copied().skip(at + start);
    while let Some(word) = rest.next() {
        if !word.starts_with('-') {
            if wants_image {
                names.images.insert(same_image(word));
            }
            break;
        }
        let (option, value) = match word.split_once('=') {
            Some((option, value)) => (option, Some(value)),
            None if NO_VALUE.contains(&word) => (word, None),
            None => (word, rest.next()),
        };
        let Some(value) = value else { continue };
        match option {
            "-v" | "--volume" => {
                let source = value.split(':').next().unwrap_or(value);
                // `-v /data` alone is an anonymous volume, not a source.
                if value.contains(':') {
                    names
                        .volumes
                        .extend(named_volume(source).map(str::to_owned));
                }
            }
            "--mount" => names.volumes.extend(mount_volume(value).map(str::to_owned)),
            "--network" | "--net" => {
                for one in value.split(',') {
                    names.networks.extend(named_network(one).map(str::to_owned));
                }
            }
            "-t" | "--tag" if !wants_image => {
                names.images.insert(same_image(value));
            }
            _ => {}
        }
    }
    names
}

/// How long systemd gets to list the generated quadlet units.
pub const SYSTEMD_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The names systemd's generated quadlet units give (the final names, after
/// `VolumeName=`, drop-ins and templates; stopped quadlets too), or `None`
/// when systemd can't be asked in time: the caller then uses the files only.
pub async fn quadlet_names_from_systemd(bus: &zbus::Connection) -> Option<QuadletNames> {
    let commands = tokio::time::timeout(
        SYSTEMD_LIMIT,
        crate::systemd::generated_quadlet_commands(bus),
    )
    .await
    .ok()?
    .ok()?;
    Some(
        commands
            .iter()
            .map(|argv| names_from_exec_start(argv))
            .fold(
                QuadletNames {
                    folders_known: true,
                    ..QuadletNames::default()
                },
                QuadletNames::join,
            ),
    )
}

/// One quadlet file's `Key=value` lines (sections and comments skipped).
fn keys(contents: &str) -> impl Iterator<Item = (&str, &str)> {
    contents.lines().filter_map(|line| {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        Some((key.trim(), value.trim()))
    })
}

/// The names quadlet files give, from (file name, contents) pairs: the
/// fallback when systemd can't be asked. A `.volume` file makes
/// `systemd-<stem>` unless it sets `VolumeName=`; a `.network` file
/// `systemd-<stem>` unless `NetworkName=`; `Volume=x.volume` and
/// `Network=x.network` refer to those.
pub fn quadlet_names(files: &[(String, String)]) -> QuadletNames {
    let mut names = QuadletNames {
        folders_known: true,
        ..QuadletNames::default()
    };
    // What each `.volume` and `.network` file is called on the engine.
    let mut made: HashMap<&str, String> = HashMap::new();
    for (file, contents) in files {
        let (stem, kind) = file.rsplit_once('.').unwrap_or((file, ""));
        let own_key = match kind {
            "volume" => "VolumeName",
            "network" => "NetworkName",
            _ => continue,
        };
        let name = keys(contents)
            .filter(|(key, _)| *key == own_key)
            .last()
            .map_or_else(|| format!("systemd-{stem}"), |(_, value)| value.to_owned());
        made.insert(file.as_str(), name.clone());
        if kind == "volume" {
            names.volumes.insert(name);
        } else {
            names.networks.insert(name);
        }
    }
    let refer = |value: &str| made.get(value).cloned().unwrap_or_else(|| value.to_owned());
    for (file, contents) in files {
        let kind = file.rsplit_once('.').map_or("", |(_, kind)| kind);
        for (key, value) in keys(contents) {
            match (kind, key) {
                ("container" | "image", "Image") | ("image" | "build", "ImageTag") => {
                    if !value.ends_with(".image") && !value.ends_with(".build") {
                        names.images.insert(same_image(value));
                    }
                }
                ("container" | "pod", "Volume") => {
                    if value.contains(':') {
                        let source = value.split(':').next().unwrap_or(value);
                        if let Some(source) = named_volume(source) {
                            names.volumes.insert(refer(source));
                        }
                    }
                }
                ("container" | "pod", "Mount") => {
                    if let Some(source) = mount_volume(value) {
                        names.volumes.insert(refer(source));
                    }
                }
                ("container" | "pod" | "kube", "Network") => {
                    let first = value.split(':').next().unwrap_or(value);
                    let name = refer(first);
                    if made.contains_key(first) {
                        names.networks.insert(name);
                    } else if let Some(name) = named_network(value) {
                        names.networks.insert(name.to_owned());
                    }
                }
                _ => {}
            }
        }
    }
    names
}

// ------------------------------------------------------------ disk use

/// Sizes from the engine's disk-use answer (`/v1.43/system/df`, the format
/// Docker and Podman's compat API both give at that version).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DiskFacts {
    pub totals: DiskTotals,
    /// Volume name → bytes, for volumes the engine measured.
    pub volume_sizes: HashMap<String, u64>,
    /// Each container's writable layer (C6 Task 10), by name.
    pub container_sizes: Vec<ghostship_proto::storage::ContainerSpace>,
}

fn bytes_of(value: &Value, key: &str) -> u64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or(0)
}

pub fn parse_disk_facts(bytes: &[u8]) -> Result<DiskFacts, String> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| format!("the engine's disk use was not understood: {error}"))?;
    let list = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let images = list("Images");
    let mut facts = DiskFacts::default();
    let image_total: u64 = images.iter().map(|image| bytes_of(image, "Size")).sum();
    facts.totals.images = match bytes_of(&value, "LayersSize") {
        0 => image_total,
        layers => layers,
    };
    facts.totals.reclaimable_images = images
        .iter()
        .filter(|image| image.get("Containers").and_then(Value::as_i64) == Some(0))
        .map(|image| bytes_of(image, "Size").saturating_sub(bytes_of(image, "SharedSize")))
        .sum();
    let containers = list("Containers");
    facts.totals.containers = containers.iter().map(|c| bytes_of(c, "SizeRw")).sum();
    facts.container_sizes = containers
        .iter()
        .filter_map(|c| {
            let name = c.get("Names")?.as_array()?.first()?.as_str()?;
            Some(ghostship_proto::storage::ContainerSpace {
                name: name.trim_start_matches('/').chars().take(200).collect(),
                size_rw: bytes_of(c, "SizeRw"),
            })
        })
        .take(MAX_ITEMS)
        .collect();
    for volume in list("Volumes") {
        let usage = volume.get("UsageData").unwrap_or(&Value::Null);
        let Some(size) = usage.get("Size").and_then(Value::as_i64) else {
            continue;
        };
        // -1: the engine did not measure it.
        let Ok(size) = u64::try_from(size) else {
            continue;
        };
        let name = volume.get("Name").and_then(Value::as_str).unwrap_or("");
        facts.totals.volumes = facts.totals.volumes.saturating_add(size);
        if usage.get("RefCount").and_then(Value::as_i64) == Some(0) {
            facts.totals.reclaimable_volumes =
                facts.totals.reclaimable_volumes.saturating_add(size);
        }
        facts.volume_sizes.insert(name.to_owned(), size);
    }
    facts.totals.build_cache = list("BuildCache").iter().map(|b| bytes_of(b, "Size")).sum();
    Ok(facts)
}

// ------------------------------------------------------------ the engine

/// Everything the report and removal need, read once.
struct Seen {
    containers: Vec<ContainerSummary>,
    images: Vec<ImageSummary>,
    volumes: Vec<Volume>,
    networks: Vec<Network>,
    facts: Option<DiskFacts>,
}

async fn look(docker: &Docker, socket: &Path) -> Result<Seen, String> {
    let containers = docker
        .list_containers(Some(
            ListContainersOptionsBuilder::default().all(true).build(),
        ))
        .await
        .map_err(|error| format!("can't list containers: {error}"))?;
    let images = docker
        .list_images(Some(ListImagesOptionsBuilder::default().all(false).build()))
        .await
        .map_err(|error| format!("can't list images: {error}"))?;
    let volumes = docker
        .list_volumes(None::<ListVolumesOptions>)
        .await
        .map_err(|error| format!("can't list volumes: {error}"))?
        .volumes
        .unwrap_or_default();
    let networks = docker
        .list_networks(None::<ListNetworksOptions>)
        .await
        .map_err(|error| format!("can't list networks: {error}"))?;
    // Sizes are extra: without them the lists still answer.
    let facts = match crate::libpod::fetch(socket, "/v1.43/system/df").await {
        Ok(bytes) => parse_disk_facts(&bytes).ok(),
        Err(_) => None,
    };
    Ok(Seen {
        containers,
        images,
        volumes,
        networks,
        facts,
    })
}

/// What containers use, and the images of protected containers.
fn uses_of(containers: &[ContainerSummary], own_id: &str) -> (Uses, HashSet<String>) {
    let mut uses = Uses::default();
    let mut protected = HashSet::new();
    for container in containers {
        let image_id = container.image_id.clone().unwrap_or_default();
        if !image_id.is_empty() {
            *uses.images.entry(image_id.clone()).or_default() += 1;
        }
        for mount in container.mounts.iter().flatten() {
            if mount.typ.as_deref() == Some("volume")
                && let Some(name) = &mount.name
            {
                *uses.volumes.entry(name.clone()).or_default() += 1;
            }
        }
        let networks = container
            .network_settings
            .as_ref()
            .and_then(|settings| settings.networks.as_ref());
        for name in networks.into_iter().flat_map(HashMap::keys) {
            *uses.networks.entry(name.clone()).or_default() += 1;
        }
        let id = container.id.as_deref().unwrap_or("");
        let own = own_id.len() >= 12 && id.starts_with(own_id);
        let by_image = container
            .image
            .as_deref()
            .is_some_and(crate::containers::is_protected_image);
        let labelled = container
            .labels
            .as_ref()
            .and_then(|labels| labels.get("ghostship.protected"))
            .is_some_and(|value| !value.trim().eq_ignore_ascii_case("false"));
        if (own || by_image || labelled) && !image_id.is_empty() {
            protected.insert(image_id);
        }
    }
    (uses, protected)
}

fn seconds_of(date: Option<&impl ToString>) -> i64 {
    date.and_then(|date| date.to_string().parse::<jiff::Timestamp>().ok())
        .map_or(0, jiff::Timestamp::as_second)
}

fn untagged(tags: &[String]) -> bool {
    tags.iter()
        .all(|tag| tag == "<none>:<none>" || tag.is_empty())
}

fn real_tags(tags: &[String]) -> Vec<String> {
    tags.iter()
        .filter(|tag| *tag != "<none>:<none>" && !tag.is_empty())
        .cloned()
        .collect()
}

/// The three lists and totals as rows, each list at most [`MAX_ITEMS`];
/// `bool`: something was left out.
fn rows(
    seen: &Seen,
    quadlets: &QuadletNames,
    podman: bool,
    own_id: &str,
) -> (
    Vec<ImageUse>,
    Vec<VolumeUse>,
    Vec<NetworkUse>,
    DiskTotals,
    bool,
) {
    let (uses, protected) = uses_of(&seen.containers, own_id);
    let none = HashMap::new();
    let images: Vec<ImageUse> = seen
        .images
        .iter()
        .map(|image| {
            let item = Item::Image {
                id: &image.id,
                tags: &image.repo_tags,
                labels: &image.labels,
            };
            ImageUse {
                id: image.id.clone(),
                tags: real_tags(&image.repo_tags),
                size: u64::try_from(image.size).unwrap_or(0),
                shared_size: u64::try_from(image.shared_size).ok(),
                created: image.created,
                containers: uses.images.get(&image.id).copied().unwrap_or(0),
                kept: kept_reason(&item, &uses, quadlets, podman, &protected),
            }
        })
        .collect();
    let volumes: Vec<VolumeUse> = seen
        .volumes
        .iter()
        .map(|volume| {
            let item = Item::Volume {
                name: &volume.name,
                labels: &volume.labels,
            };
            VolumeUse {
                name: volume.name.clone(),
                driver: volume.driver.clone(),
                mountpoint: volume.mountpoint.clone(),
                size: seen
                    .facts
                    .as_ref()
                    .and_then(|facts| facts.volume_sizes.get(&volume.name).copied()),
                created: seconds_of(volume.created_at.as_ref()),
                containers: uses.volumes.get(&volume.name).copied().unwrap_or(0),
                project: volume.labels.get("com.docker.compose.project").cloned(),
                kept: kept_reason(&item, &uses, quadlets, podman, &protected),
            }
        })
        .collect();
    let networks: Vec<NetworkUse> = seen
        .networks
        .iter()
        .map(|network| {
            let name = network.name.clone().unwrap_or_default();
            let labels = network.labels.as_ref().unwrap_or(&none);
            let item = Item::Network {
                name: &name,
                labels,
            };
            let (subnets, gateways): (Vec<String>, Vec<String>) = network
                .ipam
                .as_ref()
                .and_then(|ipam| ipam.config.as_ref())
                .into_iter()
                .flatten()
                .filter_map(|config| {
                    let subnet = config.subnet.clone()?;
                    Some((subnet, config.gateway.clone().unwrap_or_default()))
                })
                .unzip();
            // Only said when some subnet has a gateway, so the page can tell
            // "none" from "not reported".
            let gateways = if gateways.iter().any(|gateway| !gateway.is_empty()) {
                gateways
            } else {
                Vec::new()
            };
            NetworkUse {
                containers: uses.networks.get(&name).copied().unwrap_or(0),
                kept: kept_reason(&item, &uses, quadlets, podman, &protected),
                driver: network.driver.clone().unwrap_or_default(),
                scope: network.scope.clone().unwrap_or_default(),
                subnets,
                gateways,
                attachable: network.attachable,
                ipam_driver: network
                    .ipam
                    .as_ref()
                    .and_then(|ipam| ipam.driver.clone())
                    .unwrap_or_default(),
                name,
            }
        })
        .collect();
    let totals = seen.facts.as_ref().map_or_else(
        || DiskTotals {
            images: images.iter().map(|image| image.size).sum(),
            ..DiskTotals::default()
        },
        |facts| facts.totals.clone(),
    );
    let cut = images.len() > MAX_ITEMS || volumes.len() > MAX_ITEMS || networks.len() > MAX_ITEMS;
    (
        images.into_iter().take(MAX_ITEMS).collect(),
        volumes.into_iter().take(MAX_ITEMS).collect(),
        networks.into_iter().take(MAX_ITEMS).collect(),
        totals,
        cut,
    )
}

/// The machine's images, volumes and networks with sizes and why each is
/// kept, as pages. `socket`: the engine's socket (for the disk-use answer);
/// `quadlets`: what the caller found in quadlet files and systemd; `podman`:
/// the engine is Podman.
#[allow(clippy::too_many_arguments)]
pub async fn report(
    docker: &Docker,
    socket: &Path,
    quadlets: &QuadletNames,
    podman: bool,
    own_id: &str,
    id: u64,
    at: i64,
    container_sizes: bool,
) -> Result<Vec<StoragePage>, String> {
    let seen = look(docker, socket).await?;
    let (images, volumes, networks, totals, cut) = rows(&seen, quadlets, podman, own_id);
    let mut parts = vec![
        StoragePart::Totals(totals),
        StoragePart::Images(images),
        StoragePart::Volumes(volumes),
        StoragePart::Networks(networks),
    ];
    if container_sizes {
        let sizes = seen
            .facts
            .as_ref()
            .map(|facts| facts.container_sizes.clone())
            .unwrap_or_default();
        parts.push(StoragePart::Containers(sizes));
    }
    Ok(ghostship_proto::storage::pages(id, at, parts, cut))
}

fn note(list: &mut Vec<String>, name: String) {
    if list.len() < MAX_PRUNE_NAMES {
        list.push(name);
    }
}

fn note_kept(list: &mut Vec<(String, String)>, name: String, why: String) {
    if list.len() < MAX_PRUNE_NAMES {
        list.push((name, why));
    }
}

/// Removes what `what` names, one by one, keeping whatever
/// [`kept_reason`] keeps. Nothing is forced: an engine refusal is a kept
/// line with the engine's words.
pub async fn prune(
    docker: &Docker,
    socket: &Path,
    quadlets: &QuadletNames,
    podman: bool,
    own_id: &str,
    allowed: &[String],
    what: &PruneWhat,
) -> Result<Pruned, String> {
    if let Some(refused) = prune_refusal(what, allowed) {
        return Err(refused);
    }
    let seen = look(docker, socket).await?;
    let (images, volumes, networks, _, _) = rows(&seen, quadlets, podman, own_id);
    let mut done = Pruned::default();
    match what {
        PruneWhat::UnusedImages { untagged_only } => {
            for image in images
                .iter()
                .filter(|image| !*untagged_only || untagged(&image.tags))
            {
                remove_image(docker, image, &mut done).await;
            }
        }
        PruneWhat::Image { id } => {
            let wanted = id.trim();
            let image = images
                .iter()
                .find(|image| {
                    image.id == wanted
                        || (wanted.len() >= 12
                            && image
                                .id
                                .trim_start_matches("sha256:")
                                .starts_with(wanted.trim_start_matches("sha256:")))
                        || image
                            .tags
                            .iter()
                            .any(|tag| same_image(tag) == same_image(wanted))
                })
                .ok_or_else(|| format!("there is no image {wanted}"))?;
            remove_image(docker, image, &mut done).await;
        }
        PruneWhat::UnusedVolumes => {
            for volume in &volumes {
                remove_volume(docker, volume, &mut done).await;
            }
        }
        PruneWhat::Volume { name } => {
            let volume = volumes
                .iter()
                .find(|volume| &volume.name == name)
                .ok_or_else(|| format!("there is no volume {name}"))?;
            remove_volume(docker, volume, &mut done).await;
        }
        PruneWhat::UnusedNetworks => {
            for network in &networks {
                remove_network(docker, network, &mut done).await;
            }
        }
        PruneWhat::Network { name } => {
            let network = networks
                .iter()
                .find(|network| &network.name == name)
                .ok_or_else(|| format!("there is no network {name}"))?;
            remove_network(docker, network, &mut done).await;
        }
    }
    Ok(done)
}

/// An image with several tags goes tag by tag (removing by id would need
/// force); the last tag takes the image with it.
async fn remove_image(docker: &Docker, image: &ImageUse, done: &mut Pruned) {
    let shown = image
        .tags
        .first()
        .cloned()
        .unwrap_or_else(|| image.id.clone());
    if let Some(why) = &image.kept {
        note_kept(&mut done.kept, shown, why.clone());
        return;
    }
    let names = if image.tags.is_empty() {
        vec![image.id.clone()]
    } else {
        image.tags.clone()
    };
    let options = RemoveImageOptionsBuilder::default()
        .force(false)
        .noprune(false)
        .build();
    for name in names {
        if let Err(error) = docker
            .remove_image(&name, Some(options.clone()), None)
            .await
        {
            note_kept(&mut done.kept, name, format!("the engine refused: {error}"));
            return;
        }
    }
    done.freed = done
        .freed
        .saturating_add(image.size.saturating_sub(image.shared_size.unwrap_or(0)));
    note(&mut done.removed, shown);
}

async fn remove_volume(docker: &Docker, volume: &VolumeUse, done: &mut Pruned) {
    if let Some(why) = &volume.kept {
        note_kept(&mut done.kept, volume.name.clone(), why.clone());
        return;
    }
    let options = RemoveVolumeOptionsBuilder::default().force(false).build();
    match docker.remove_volume(&volume.name, Some(options)).await {
        Ok(()) => {
            done.freed = done.freed.saturating_add(volume.size.unwrap_or(0));
            note(&mut done.removed, volume.name.clone());
        }
        Err(error) => note_kept(
            &mut done.kept,
            volume.name.clone(),
            format!("the engine refused: {error}"),
        ),
    }
}

async fn remove_network(docker: &Docker, network: &NetworkUse, done: &mut Pruned) {
    if let Some(why) = &network.kept {
        note_kept(&mut done.kept, network.name.clone(), why.clone());
        return;
    }
    match docker.remove_network(&network.name).await {
        Ok(()) => note(&mut done.removed, network.name.clone()),
        Err(error) => note_kept(
            &mut done.kept,
            network.name.clone(),
            format!("the engine refused: {error}"),
        ),
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
