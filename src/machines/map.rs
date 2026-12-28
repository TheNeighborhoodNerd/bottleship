//! The container map (step 51, f147 and f148): what each machine runs,
//! grouped into pods and compose projects, with the way in from the
//! internet for each container an app reaches. Built from what Ghostship
//! last reported (the container list and the inventory); nothing is asked
//! here.
//!
//! Pods come from quadlet files (`Pod=`), as Podman's Docker-compatible
//! connection doesn't report them; a container is linked to its quadlet only
//! when systemd confirmed the unit runs it (`unit_verified`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use ghostship_proto::Container;
use ghostship_proto::inventory::{ContainerDetail, ImageDetail, NetworkDetail, QuadletFile};

use super::conditions::{self, Condition};
use super::inventory::Inventory;

/// How containers are grouped.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// A Podman pod, by name.
    Pod(String),
    /// A compose project, by name.
    Project(String),
    /// In no pod or project, but labelled `dev.dozzle.group` / `ghostship.group` (C6 Task 9).
    Label(String),
    /// In no pod or project.
    Alone,
}

/// One app that reaches a container: its address, who may see it, and
/// where Caddy sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathIn {
    pub app: String,
    pub address: String,
    /// Open to everyone (no gate).
    pub open: bool,
    pub upstream: String,
}

/// An app, as the map needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapApp {
    pub name: String,
    pub address: String,
    pub upstream: String,
    pub open: bool,
}

/// One container on the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub name: String,
    pub state: String,
    pub health: Option<String>,
    pub image: String,
    pub ports: Vec<String>,
    /// From the inventory (empty until one came).
    pub detail: Option<ContainerDetail>,
    /// The quadlet file that makes it, when systemd confirmed it.
    pub quadlet: Option<String>,
    pub paths_in: Vec<PathIn>,
    /// The watchdog's (and later host watch's) findings for it.
    pub warnings: Vec<String>,
    /// Its Dozzle-style labels (C6 Task 9; see [`ghostship_proto::labels`]).
    pub labels: Vec<(String, String)>,
    /// The kept selfh.st icon its `icon` label names, if any ([`with_icons`]).
    pub icon: Option<String>,
}

/// One image and the containers using it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRow {
    pub image: ImageDetail,
    pub used_by: Vec<String>,
}

impl ImageRow {
    pub fn dangling(&self) -> bool {
        self.image.tags.is_empty()
    }
    pub fn unused(&self) -> bool {
        self.used_by.is_empty()
    }
    /// `sha256:0123456789ab…` → `0123456789ab`.
    pub fn short_id(&self) -> String {
        let id = self.image.id.rsplit(':').next().unwrap_or(&self.image.id);
        id.chars().take(12).collect()
    }
}

/// One network and the containers on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkRow {
    pub network: NetworkDetail,
    pub containers: Vec<String>,
}

/// One machine's map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineMap {
    pub groups: BTreeMap<Group, Vec<Placed>>,
    pub images: Vec<ImageRow>,
    pub networks: Vec<NetworkRow>,
    pub quadlets: Vec<QuadletFile>,
    /// When the inventory came, if one did.
    pub inventory_at: Option<i64>,
    pub truncated: bool,
}

/// A quadlet file's name from a unit's source path
/// (`/etc/containers/systemd/media/jellyfin.container` → `media/jellyfin.container`
/// when the inventory lists it so, or `jellyfin.container`).
fn quadlet_for<'a>(source_path: &str, quadlets: &'a [QuadletFile]) -> Option<&'a QuadletFile> {
    quadlets
        .iter()
        .filter(|file| source_path.ends_with(&format!("/{}", file.name)))
        .max_by_key(|file| file.name.len())
}

fn key<'a>(file: &'a QuadletFile, name: &str) -> Option<&'a str> {
    file.keys
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// The pod a quadlet container is in: its `Pod=` file's `PodName=`, or that
/// file's name without `.pod`.
fn pod_of(file: &QuadletFile, quadlets: &[QuadletFile]) -> Option<String> {
    let pod_file = key(file, "Pod")?;
    let named = quadlets
        .iter()
        .find(|q| {
            q.kind == "pod" && (q.name == pod_file || q.name.ends_with(&format!("/{pod_file}")))
        })
        .and_then(|q| key(q, "PodName"))
        .map(str::to_string);
    Some(named.unwrap_or_else(|| pod_file.trim_end_matches(".pod").to_string()))
}

/// Whether an app's upstream (`host:port`) reaches `container` on a machine
/// called `hostname`: by the container's name (a Docker network), by one of
/// its addresses, or by a port it publishes on this machine (as the
/// watchdog matches).
pub fn reaches(
    upstream: &str,
    hostname: &str,
    runs_bottleship: bool,
    container: &Container,
    detail: Option<&ContainerDetail>,
) -> bool {
    let Some((host, port)) = upstream
        .rsplit_once(':')
        .and_then(|(host, port)| Some((host.to_ascii_lowercase(), port.parse::<u16>().ok()?)))
    else {
        return false;
    };
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    if container.name.eq_ignore_ascii_case(&host) {
        return true;
    }
    if detail.is_some_and(|detail| {
        detail.networks.iter().any(|network| {
            network.ipv4.as_deref() == Some(host.as_str())
                || network.ipv6.as_deref() == Some(host.as_str())
        })
    }) {
        return true;
    }
    let short = |name: &str| name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    let this_machine =
        short(&host) == short(hostname) || (runs_bottleship && conditions::localhost_like(&host));
    this_machine
        && container
            .ports
            .iter()
            .filter_map(|p| conditions::published(p))
            .any(|(_, outside, _)| outside == port)
}

/// One machine's map from its last reports.
pub fn build(
    containers: &[Container],
    inventory: Option<&Inventory>,
    apps: &[MapApp],
    hostname: &str,
    found: &[Condition],
) -> MachineMap {
    let empty = Inventory::default();
    let inventory_or_empty = inventory.unwrap_or(&empty);
    let runs_bottleship = containers
        .iter()
        .any(|c| conditions::image_name(&c.image).contains("bottleship"));
    let mut groups: BTreeMap<Group, Vec<Placed>> = BTreeMap::new();
    for container in containers {
        let detail = inventory_or_empty
            .containers
            .iter()
            .find(|d| d.name == container.name);
        let quadlet = detail
            .and_then(|d| d.unit_verified.as_ref())
            .and_then(|unit| quadlet_for(&unit.source_path, &inventory_or_empty.quadlets));
        let group = match (
            quadlet.and_then(|q| pod_of(q, &inventory_or_empty.quadlets)),
            detail.and_then(|d| d.project.clone()),
        ) {
            (Some(pod), _) => Group::Pod(pod),
            (None, Some(project)) => Group::Project(project),
            (None, None) => match container.label("group") {
                Some(group) => Group::Label(group.to_owned()),
                None => Group::Alone,
            },
        };
        let paths_in: Vec<PathIn> = apps
            .iter()
            .filter(|app| !app.upstream.is_empty())
            .filter(|app| reaches(&app.upstream, hostname, runs_bottleship, container, detail))
            .map(|app| PathIn {
                app: app.name.clone(),
                address: app.address.clone(),
                open: app.open,
                upstream: app.upstream.clone(),
            })
            .collect();
        // Findings about this container: its own trouble, the watchdog's
        // about it by name, or the watchdog's about an app that reaches it.
        let warnings = found
            .iter()
            .filter(|c| match c.subject.strip_prefix(conditions::WATCHDOG) {
                Some(about) => {
                    about == container.name || paths_in.iter().any(|path| path.address == about)
                }
                None => c.subject == container.name,
            })
            .map(|c| c.detail.clone())
            .collect();
        groups.entry(group).or_default().push(Placed {
            name: container.name.clone(),
            state: container.state.clone(),
            health: container.health.clone(),
            image: container.image.clone(),
            ports: container.ports.clone(),
            detail: detail.cloned(),
            quadlet: quadlet.map(|q| q.name.clone()),
            paths_in,
            warnings,
            labels: container.labels.clone(),
            icon: None,
        });
    }
    let images = inventory_or_empty
        .images
        .iter()
        .map(|image| ImageRow {
            used_by: inventory_or_empty
                .containers
                .iter()
                .filter(|d| !d.image_id.is_empty() && d.image_id == image.id)
                .map(|d| d.name.clone())
                .collect(),
            image: image.clone(),
        })
        .collect();
    let networks = inventory_or_empty
        .networks
        .iter()
        .map(|network| NetworkRow {
            containers: inventory_or_empty
                .containers
                .iter()
                .filter(|d| d.networks.iter().any(|n| n.name == network.name))
                .map(|d| d.name.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            network: network.clone(),
        })
        .collect();
    MachineMap {
        groups,
        images,
        networks,
        quadlets: inventory_or_empty.quadlets.clone(),
        inventory_at: inventory.map(|i| i.at),
        truncated: inventory.is_some_and(|i| i.truncated),
    }
}

/// A group with more containers than this is folded on the map…
pub const FOLD_OVER: usize = 12;
/// …showing this many, then "N more".
pub const FOLDED_SHOWS: usize = 8;

/// A row of the drawing: how deep, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row<'a> {
    Machine(&'a str),
    Group(&'a Group, usize),
    Container(&'a Placed),
    Path(&'a PathIn),
    /// The rest of a big group, opened with `key` in `?open=`.
    Folded {
        count: usize,
        key: String,
    },
}

/// A group's key for `?open=`: the machine's id and the group's place.
/// Gives each container the icon its `icon` label names, when that selfh.st icon is kept.
/// Dozzle also takes a picture's web address there; Bottleship draws only its own kept
/// pictures, so an address (or an icon not kept) leaves the plain row.
pub fn with_icons(map: &mut MachineMap, kept: &HashSet<String>) {
    for placed in map.groups.iter_mut().flat_map(|(_, list)| list.iter_mut()) {
        placed.icon = ghostship_proto::labels::get(&placed.labels, "icon")
            .map(|name| name.trim().to_ascii_lowercase())
            .map(|name| {
                name.strip_suffix(".webp")
                    .map_or(name.clone(), str::to_owned)
            })
            .filter(|name| kept.contains(name));
    }
}

pub fn group_key(machine: &str, index: usize) -> String {
    format!("{machine}:{index}")
}

/// One machine on the map: its id, name and map.
pub struct OnMap<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub map: &'a MachineMap,
}

/// The drawing's rows, top to bottom, each with its depth. Groups bigger
/// than [`FOLD_OVER`] are folded unless `open` names them.
pub fn rows<'a>(machines: &[OnMap<'a>], open: &HashSet<String>) -> Vec<(usize, Row<'a>)> {
    let mut out = Vec::new();
    for machine in machines {
        out.push((0, Row::Machine(machine.name)));
        for (index, (group, placed)) in machine.map.groups.iter().enumerate() {
            out.push((1, Row::Group(group, placed.len())));
            let key = group_key(machine.id, index);
            let folded = placed.len() > FOLD_OVER && !open.contains(&key);
            let shown = if folded { FOLDED_SHOWS } else { placed.len() };
            for container in placed.iter().take(shown) {
                out.push((2, Row::Container(container)));
                for path in &container.paths_in {
                    out.push((3, Row::Path(path)));
                }
            }
            if folded {
                out.push((
                    2,
                    Row::Folded {
                        count: placed.len() - shown,
                        key,
                    },
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use ghostship_proto::inventory::{ContainerNetwork, VerifiedUnit};

    fn container(name: &str, image: &str, ports: &[&str]) -> Container {
        Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: name.into(),
            image: image.into(),
            state: "running".into(),
            status: "Up".into(),
            health: None,
            ports: ports.iter().map(|p| (*p).to_string()).collect(),
        }
    }

    fn quadlet(name: &str, kind: &str, keys: &[(&str, &str)]) -> QuadletFile {
        QuadletFile {
            name: name.into(),
            folder: 0,
            kind: kind.into(),
            hmac: String::new(),
            keys: keys
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        }
    }

    fn app(name: &str, upstream: &str, open: bool) -> MapApp {
        MapApp {
            name: name.into(),
            address: format!("{name}.example.com"),
            upstream: upstream.into(),
            open,
        }
    }

    fn inventory() -> Inventory {
        Inventory {
            at: 10,
            containers: vec![
                ContainerDetail {
                    name: "jellyfin".into(),
                    image_id: "sha256:aaa".into(),
                    unit_claimed: Some("jellyfin.service".into()),
                    unit_verified: Some(VerifiedUnit {
                        unit: "jellyfin.service".into(),
                        source_path: "/etc/containers/systemd/media/jellyfin.container".into(),
                    }),
                    ..ContainerDetail::default()
                },
                ContainerDetail {
                    name: "sonarr".into(),
                    image_id: "sha256:bbb".into(),
                    project: Some("arr".into()),
                    networks: vec![ContainerNetwork {
                        name: "arr_default".into(),
                        ipv4: Some("172.18.0.5".into()),
                        ipv6: None,
                    }],
                    ..ContainerDetail::default()
                },
                ContainerDetail {
                    // Claims a unit, but systemd didn't confirm it.
                    name: "liar".into(),
                    unit_claimed: Some("sshd.service".into()),
                    ..ContainerDetail::default()
                },
            ],
            images: vec![
                ImageDetail {
                    id: "sha256:aaa".into(),
                    tags: vec!["jellyfin/jellyfin:10.11".into()],
                    ..ImageDetail::default()
                },
                ImageDetail {
                    id: "sha256:ccc".into(),
                    ..ImageDetail::default()
                },
            ],
            networks: vec![NetworkDetail {
                name: "arr_default".into(),
                ..NetworkDetail::default()
            }],
            quadlets: vec![
                quadlet(
                    "media/jellyfin.container",
                    "container",
                    &[("Pod", "media.pod")],
                ),
                quadlet("media/media.pod", "pod", &[("PodName", "media-pod")]),
            ],
            truncated: false,
        }
    }

    #[test]
    fn containers_are_grouped_by_pod_project_or_alone() {
        let containers = vec![
            container("jellyfin", "jellyfin/jellyfin:10.11", &[]),
            container("sonarr", "lscr.io/linuxserver/sonarr", &[]),
            container("liar", "x", &[]),
        ];
        let map = build(&containers, Some(&inventory()), &[], "box", &[]);
        let pod = &map.groups[&Group::Pod("media-pod".into())];
        assert_eq!(pod[0].name, "jellyfin");
        assert_eq!(pod[0].quadlet.as_deref(), Some("media/jellyfin.container"));
        assert_eq!(map.groups[&Group::Project("arr".into())][0].name, "sonarr");
        let alone = &map.groups[&Group::Alone];
        assert_eq!(alone[0].name, "liar");
        assert!(alone[0].quadlet.is_none());
    }

    #[test]
    fn without_an_inventory_everything_stands_alone() {
        let containers = vec![container("jellyfin", "j", &[])];
        let map = build(&containers, None, &[], "box", &[]);
        assert_eq!(map.groups.len(), 1);
        assert!(map.inventory_at.is_none() && map.images.is_empty());
    }

    #[test]
    fn images_say_who_uses_them() {
        let map = build(&[], Some(&inventory()), &[], "box", &[]);
        assert_eq!(map.images[0].used_by, vec!["jellyfin".to_string()]);
        assert!(map.images[1].unused() && map.images[1].dangling());
        assert_eq!(map.images[1].short_id(), "ccc");
        assert_eq!(map.networks[0].containers, vec!["sonarr".to_string()]);
    }

    #[test]
    fn the_path_in_matches_by_name_address_or_published_port() {
        let jelly = container("jellyfin", "j", &["0.0.0.0:8096->8096/tcp"]);
        let sonarr = container("sonarr", "s", &[]);
        let inv = inventory();
        let detail = inv.containers.iter().find(|d| d.name == "sonarr");
        // By the machine's name and a published port.
        assert!(reaches("box.lan:8096", "box", false, &jelly, None));
        assert!(!reaches("box.lan:9999", "box", false, &jelly, None));
        // localhost only counts where Bottleship runs.
        assert!(!reaches("localhost:8096", "box", false, &jelly, None));
        assert!(reaches("localhost:8096", "box", true, &jelly, None));
        // By name over a Docker network, and by address.
        assert!(reaches("SONARR:8989", "box", false, &sonarr, None));
        assert!(reaches("172.18.0.5:8989", "box", false, &sonarr, detail));
        assert!(!reaches("172.18.0.6:8989", "box", false, &sonarr, detail));
        assert!(!reaches("nonsense", "box", false, &sonarr, detail));
    }

    fn condition(subject: &str, detail: &str) -> Condition {
        Condition {
            kind: "container".into(),
            subject: subject.into(),
            level: ghostship_proto::conditions::Level::Warning,
            detail: detail.into(),
            first_seen: 1,
        }
    }

    #[test]
    fn warnings_sit_on_the_container_they_are_about() {
        let containers = vec![container("sonarr", "s", &[]), container("radarr", "r", &[])];
        let apps = vec![app("sonarr", "sonarr:8989", false)];
        let found = vec![
            condition("radarr", "radarr keeps restarting"),
            condition(
                "watchdog: sonarr.example.com",
                "sonarr can be opened around the gate",
            ),
            condition("watchdog: other.example.com", "not about these"),
        ];
        let map = build(&containers, None, &apps, "box", &found);
        let alone = &map.groups[&Group::Alone];
        let by = |name: &str| {
            alone
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .warnings
                .clone()
        };
        assert_eq!(
            by("sonarr"),
            vec!["sonarr can be opened around the gate".to_string()]
        );
        assert_eq!(by("radarr"), vec!["radarr keeps restarting".to_string()]);
    }

    #[test]
    fn rows_go_machine_group_container_path() {
        let containers = vec![container("sonarr", "s", &[])];
        let apps = vec![app("sonarr", "sonarr:8989", false)];
        let map = build(&containers, Some(&inventory()), &apps, "box", &[]);
        let machines = [OnMap {
            id: "m1",
            name: "Box",
            map: &map,
        }];
        let depths: Vec<usize> = rows(&machines, &HashSet::new())
            .iter()
            .map(|(d, _)| *d)
            .collect();
        assert_eq!(depths, vec![0, 1, 2, 3]);
    }

    #[test]
    fn a_big_group_folds_until_opened() {
        let containers: Vec<Container> = (0..20)
            .map(|n| container(&format!("c{n:02}"), "x", &[]))
            .collect();
        let map = build(&containers, None, &[], "box", &[]);
        let machines = [OnMap {
            id: "m1",
            name: "Box",
            map: &map,
        }];
        let folded = rows(&machines, &HashSet::new());
        // Machine, group, 8 containers, "12 more".
        assert_eq!(folded.len(), 2 + FOLDED_SHOWS + 1);
        assert_eq!(
            folded.last().map(|(_, row)| row.clone()),
            Some(Row::Folded {
                count: 12,
                key: "m1:0".into()
            })
        );
        let open: HashSet<String> = ["m1:0".to_string()].into_iter().collect();
        assert_eq!(rows(&machines, &open).len(), 22);
    }

    #[test]
    fn an_icon_label_shows_only_a_kept_icon() {
        let mut web = container("web", "nginx", &[]);
        web.labels = vec![("icon".into(), "Nginx.webp".into())];
        let mut db = container("db", "postgres", &[]);
        db.labels = vec![("icon".into(), "https://example.com/db.png".into())];
        let mut cache = container("cache", "redis", &[]);
        cache.labels = vec![("icon".into(), "redis".into())];
        let mut map = build(&[web, db, cache], None, &[], "host", &[]);
        with_icons(&mut map, &HashSet::from(["nginx".to_owned()]));
        let icons: Vec<(String, Option<String>)> = map
            .groups
            .values()
            .flatten()
            .map(|placed| (placed.name.clone(), placed.icon.clone()))
            .collect();
        assert!(
            icons.contains(&("web".into(), Some("nginx".into()))),
            "{icons:?}"
        );
        assert!(
            icons.contains(&("db".into(), None)),
            "an address is never drawn"
        );
        assert!(
            icons.contains(&("cache".into(), None)),
            "not kept: not drawn"
        );
    }
}
