//! What this machine runs, in detail, for Bottleship's container map (step
//! 51): containers' groups, networks and mounts from the container list
//! (never `inspect`, so never an environment), images, networks, and the
//! quadlet files in the folders the host names (`GHOSTSHIP_QUADLETS`).
//!
//! Only labels in [`LABELS`] and quadlet keys in [`QUADLET_KEYS`] leave this
//! machine; a file is sent as a keyed hash, never its contents.

use std::collections::HashMap;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::path::Path;

use bollard::Docker;
use bollard::models::ContainerSummary;
use bollard::query_parameters::{
    ListContainersOptionsBuilder, ListImagesOptionsBuilder, ListNetworksOptions,
};
use ghostship_proto::inventory::{
    ContainerDetail, ContainerNetwork, ImageDetail, InventoryPart, MAX_CONTAINER_NETWORKS,
    MAX_CONTAINERS, MAX_DIGESTS, MAX_IMAGES, MAX_KEY_VALUES, MAX_MOUNTS, MAX_NETWORKS,
    MAX_QUADLETS, MAX_SUBNETS, MAX_TAGS, MAX_TEXT, Mount, NetworkDetail, QUADLET_KEYS,
    QUADLET_KINDS, QuadletFile, VerifiedUnit, depends_on, text,
};
use hmac::{KeyInit, Mac};
use rustix::fs::{Mode, OFlags};

/// The largest quadlet file read.
pub const MAX_QUADLET_BYTES: u64 = 64 * 1024;
/// How long systemd gets to say which unit runs each quadlet container.
const UNITS_SECONDS: u64 = 20;

type HmacSha256 = hmac::Hmac<sha2::Sha256>;

fn t(s: &str) -> String {
    text(s, MAX_TEXT)
}

/// Paths a container socket is mounted from or to.
fn is_socket(path: &str) -> bool {
    path.ends_with("/docker.sock")
        || path.ends_with("/podman.sock")
        || path.ends_with("/containerd.sock")
        || is_socket_folder(path)
}

/// The folders Podman keeps its socket in (`/run/podman`, a user's
/// `/run/user/<id>/podman`): a container given the folder, or one it is in, has the socket too.
/// Ghostship's own setup mounts the folder, so a restarted socket is found.
fn is_socket_folder(path: &str) -> bool {
    let path = path.trim_end_matches('/');
    matches!(
        path,
        "/run/podman" | "/var/run/podman" | "/var/run" | "/run/user"
    ) || path
        .strip_prefix("/run/user/")
        .map(|rest| rest.split_once('/').unwrap_or((rest, "podman")))
        .is_some_and(|(id, folder)| {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && folder == "podman"
        })
}

/// One container, from the list only.
pub fn detail(summary: &ContainerSummary) -> ContainerDetail {
    let labels = summary.labels.clone().unwrap_or_default();
    // Only keys in `LABELS` are read (a test checks every one used here).
    let label = |key: &str| labels.get(key).map(|value| t(value));
    let mut networks: Vec<ContainerNetwork> = summary
        .network_settings
        .as_ref()
        .and_then(|settings| settings.networks.as_ref())
        .map(|networks| {
            networks
                .iter()
                .map(|(name, endpoint)| ContainerNetwork {
                    name: t(name),
                    ipv4: endpoint
                        .ip_address
                        .as_deref()
                        .filter(|ip| !ip.is_empty())
                        .map(|ip| text(ip, 45)),
                    ipv6: endpoint
                        .global_ipv6_address
                        .as_deref()
                        .filter(|ip| !ip.is_empty())
                        .map(|ip| text(ip, 45)),
                })
                .collect()
        })
        .unwrap_or_default();
    networks.sort_by(|a, b| a.name.cmp(&b.name));
    networks.truncate(MAX_CONTAINER_NETWORKS);
    let mounts: Vec<Mount> = summary
        .mounts
        .as_deref()
        .unwrap_or_default()
        .iter()
        .take(MAX_MOUNTS)
        .map(|mount| {
            let kind = mount.typ.clone().unwrap_or_default();
            // A volume by its name, anything else by the host folder.
            let source = match (&mount.name, &mount.source) {
                (Some(name), _) if kind == "volume" && !name.is_empty() => name.clone(),
                (_, Some(source)) => source.clone(),
                _ => String::new(),
            };
            let target = mount.destination.clone().unwrap_or_default();
            Mount {
                socket: is_socket(&source) || is_socket(&target),
                kind: text(&kind, 20),
                source: t(&source),
                target: t(&target),
                read_only: mount.rw == Some(false),
            }
        })
        .collect();
    ContainerDetail {
        name: summary
            .names
            .as_ref()
            .and_then(|names| names.first())
            .map(|name| text(name.trim_start_matches('/'), 100))
            .unwrap_or_default(),
        id: summary
            .id
            .as_deref()
            .unwrap_or_default()
            .chars()
            .take(12)
            .collect(),
        image: t(summary.image.as_deref().unwrap_or_default()),
        image_id: text(summary.image_id.as_deref().unwrap_or_default(), 80),
        created: summary.created.unwrap_or_default(),
        project: label("com.docker.compose.project"),
        service: label("com.docker.compose.service"),
        depends_on: labels
            .get("com.docker.compose.depends_on")
            .map(|value| depends_on(value))
            .unwrap_or_default(),
        unit_claimed: label("PODMAN_SYSTEMD_UNIT"),
        unit_verified: None,
        auto_update: labels
            .get("io.containers.autoupdate")
            .map(|value| text(value, 20)),
        network_mode: summary
            .host_config
            .as_ref()
            .and_then(|config| config.network_mode.as_deref())
            .map(t)
            .unwrap_or_default(),
        networks,
        mounts,
    }
}

async fn containers(
    docker: &Docker,
) -> Result<(Vec<ContainerDetail>, Vec<ContainerSummary>), String> {
    let options = ListContainersOptionsBuilder::default().all(true).build();
    let mut found = ghostship_engine::trouble::within(
        "the container list",
        ghostship_engine::trouble::READ_LIMIT,
        docker.list_containers(Some(options)),
    )
    .await?;
    found.truncate(MAX_CONTAINERS);
    let mut details: Vec<ContainerDetail> = found.iter().map(detail).collect();
    details.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((details, found))
}

async fn images(docker: &Docker) -> Result<Vec<ImageDetail>, String> {
    let options = ListImagesOptionsBuilder::default().all(false).build();
    let found = ghostship_engine::trouble::within(
        "the image list",
        ghostship_engine::trouble::READ_LIMIT,
        docker.list_images(Some(options)),
    )
    .await?;
    Ok(found
        .into_iter()
        .take(MAX_IMAGES)
        .map(|image| ImageDetail {
            id: text(&image.id, 80),
            tags: image
                .repo_tags
                .iter()
                .filter(|tag| tag.as_str() != "<none>:<none>")
                .take(MAX_TAGS)
                .map(|tag| t(tag))
                .collect(),
            digests: image
                .repo_digests
                .iter()
                .filter(|digest| !digest.starts_with("<none>"))
                .take(MAX_DIGESTS)
                .map(|digest| t(digest))
                .collect(),
            size: u64::try_from(image.size).unwrap_or(0),
            created: image.created,
            newer: image
                .repo_tags
                .iter()
                .filter_map(|tag| crate::registry::newer(tag))
                .reduce(|a, b| a || b),
        })
        .collect())
}

async fn networks(docker: &Docker) -> Result<Vec<NetworkDetail>, String> {
    let found = ghostship_engine::trouble::within(
        "the network list",
        ghostship_engine::trouble::READ_LIMIT,
        docker.list_networks(None::<ListNetworksOptions>),
    )
    .await?;
    let mut out: Vec<NetworkDetail> = found
        .into_iter()
        .take(MAX_NETWORKS)
        .map(|network| NetworkDetail {
            name: t(network.name.as_deref().unwrap_or_default()),
            driver: text(network.driver.as_deref().unwrap_or_default(), 40),
            subnets: network
                .ipam
                .and_then(|ipam| ipam.config)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|config| config.subnet)
                .take(MAX_SUBNETS)
                .map(|subnet| text(&subnet, 50))
                .collect(),
            internal: network.internal.unwrap_or(false),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

// ------------------------------------------------------------ quadlet files

/// The key the file hashes are made with: 32 random bytes in `/data`,
/// readable by Ghostship only, made once. Never made again silently: a key
/// file that can't be read, is the wrong size or is readable by others is
/// an error (a new key would make every file look changed).
pub fn hash_key(data: &Path) -> Result<Vec<u8>, String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let path = data.join("inventory.key");
    let read = |path: &Path| -> Result<Option<Vec<u8>>, String> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(format!(
                    "the file key in {} can't be read: {error}",
                    data.display()
                ));
            }
        };
        let mode = file.metadata().map_err(|error| error.to_string())?.mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "the file key in {} is readable by others; remove it",
                data.display()
            ));
        }
        let mut key = Vec::new();
        file.take(33)
            .read_to_end(&mut key)
            .map_err(|error| error.to_string())?;
        if key.len() != 32 {
            return Err(format!(
                "the file key in {} is damaged; remove it",
                data.display()
            ));
        }
        Ok(Some(key))
    };
    if let Some(key) = read(&path)? {
        return Ok(key);
    }
    let mut key = vec![0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut key))
        .map_err(|error| format!("no random bytes for the file key: {error}"))?;
    // Written whole to a file of its own, then linked into place only if no
    // key is there yet: two at once can't each keep a different key.
    let mut suffix = [0u8; 8];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut suffix))
        .map_err(|error| error.to_string())?;
    let temporary = data.join(format!(
        "inventory.key.{}",
        suffix
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| {
            std::io::Write::write_all(&mut file, &key)?;
            file.sync_all()
        });
    let linked = written.and_then(|()| std::fs::hard_link(&temporary, &path));
    let _ = std::fs::remove_file(&temporary);
    match linked {
        Ok(()) => Ok(key),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            read(&path)?.ok_or_else(|| "the file key went away while it was made".to_string())
        }
        Err(error) => Err(format!(
            "the file key couldn't be kept in {}: {error}",
            data.display()
        )),
    }
}

/// A file's keyed hash, hex.
pub fn keyed_hash(key: &[u8], contents: &[u8]) -> String {
    let Ok(mut mac) = HmacSha256::new_from_slice(key) else {
        return String::new();
    };
    mac.update(contents);
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The allowed keys of a quadlet file, in order. Comments, sections and
/// every other key are dropped. A line ending in `\` goes on, as systemd
/// reads it: comment lines inside a continued value are skipped, not joined
/// in. A value holding `=` is dropped whole (none of the allowed keys needs
/// one, and it would mean another key's text was swept into it).
pub fn quadlet_keys(contents: &str) -> Vec<(String, String)> {
    let is_comment = |line: &str| {
        let line = line.trim_start();
        line.starts_with('#') || line.starts_with(';')
    };
    let mut lines: Vec<String> = Vec::new();
    let mut joined: Option<String> = None;
    for line in contents.lines() {
        if let Some(open) = joined.as_mut() {
            if is_comment(line) {
                continue;
            }
            match line.strip_suffix('\\') {
                Some(more) => {
                    open.push(' ');
                    open.push_str(more);
                }
                None => {
                    open.push(' ');
                    open.push_str(line);
                    lines.extend(joined.take());
                }
            }
            continue;
        }
        if is_comment(line) {
            continue;
        }
        match line.strip_suffix('\\') {
            Some(start) => joined = Some(start.to_string()),
            None => lines.push(line.to_string()),
        }
    }
    lines.extend(joined);
    let mut counts: HashMap<&str, usize> = HashMap::new();
    lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .filter(|(_, value)| !value.contains('='))
        .filter_map(|(key, value)| {
            let key = QUADLET_KEYS.iter().find(|known| **known == key.trim())?;
            let count = counts.entry(key).or_insert(0);
            *count += 1;
            (*count <= MAX_KEY_VALUES).then(|| ((*key).to_string(), t(value.trim())))
        })
        .collect()
}

fn kind_of(name: &str) -> Option<&'static str> {
    let (stem, ending) = name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    QUADLET_KINDS.iter().copied().find(|kind| *kind == ending)
}

// Opening files safely lives in the engine crate (C3), shared with stacks.
pub(crate) use ghostship_engine::files::{names_in, open_in, read_at_most};

fn read_file(fd: OwnedFd) -> Option<Vec<u8>> {
    read_at_most(fd, MAX_QUADLET_BYTES)
}

/// Calls `found` with each quadlet file in the host's folders (and one
/// folder down): its folder's index, the name as shown, its kind and its
/// contents. Links, FIFOs, devices, drop-in folders and files over
/// [`MAX_QUADLET_BYTES`] are skipped; at most [`MAX_QUADLETS`] files.
fn each_quadlet(folders: &[std::path::PathBuf], mut found: impl FnMut(u8, String, &str, Vec<u8>)) {
    let mut count = 0usize;
    let top = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    for (index, folder) in folders.iter().enumerate().take(4) {
        let Ok(dir) = rustix::fs::open(folder, top, Mode::empty()) else {
            continue;
        };
        let folder_index = u8::try_from(index).unwrap_or(3);
        let mut take = |dir: &OwnedFd, name: &std::ffi::CStr, shown: String| {
            let Some(kind) = kind_of(&shown) else { return };
            if count >= MAX_QUADLETS {
                return;
            }
            let Some(contents) = open_in(dir, name, false).and_then(read_file) else {
                return;
            };
            count += 1;
            found(folder_index, shown, kind, contents);
        };
        for name in names_in(&dir) {
            let shown = name.to_string_lossy().to_string();
            if let Some(sub) = open_in(&dir, &name, true) {
                // Drop-in folders (`x.container.d`) aren't read.
                if shown.ends_with(".d") {
                    continue;
                }
                for inner in names_in(&sub) {
                    let inner_shown = format!("{shown}/{}", inner.to_string_lossy());
                    take(&sub, &inner, inner_shown);
                }
            } else {
                take(&dir, &name, shown);
            }
        }
    }
}

/// The quadlet files in the host's folders (and one folder down), at most
/// [`MAX_QUADLETS`], as they leave the machine: allowed keys and a keyed
/// hash only.
pub fn quadlets(folders: &[std::path::PathBuf], key: &[u8]) -> Vec<QuadletFile> {
    let mut out: Vec<QuadletFile> = Vec::new();
    each_quadlet(folders, |folder, shown, kind, contents| {
        out.push(QuadletFile {
            hmac: keyed_hash(key, &contents),
            keys: quadlet_keys(&String::from_utf8_lossy(&contents)),
            name: t(&shown),
            folder,
            kind: kind.to_string(),
        });
    });
    out
}

/// Each quadlet file's name (without its folder) and whole contents, for
/// working out on this machine which volumes, networks and images quadlets
/// name (C1 storage). The contents never leave the machine.
pub fn quadlet_contents(folders: &[std::path::PathBuf]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    each_quadlet(folders, |_, shown, _, contents| {
        let name = shown.rsplit('/').next().unwrap_or(&shown).to_string();
        out.push((name, String::from_utf8_lossy(&contents).into_owned()));
    });
    out
}

// ----------------------------------------------------------------- the lot

/// Fills in each quadlet container's unit, checked with systemd as for
/// actions; left out when systemd can't be reached or doesn't confirm it.
async fn verify_units(
    details: &mut [ContainerDetail],
    summaries: &[ContainerSummary],
    systemd: Option<&str>,
) {
    let Some(address) = systemd else { return };
    if !details.iter().any(|d| d.unit_claimed.is_some()) {
        return;
    }
    let Ok(bus) = crate::systemd::connect(address).await else {
        return;
    };
    let work = async {
        for detail in details.iter_mut().filter(|d| d.unit_claimed.is_some()) {
            let Some(labels) = summaries
                .iter()
                .find(|s| {
                    s.names
                        .as_ref()
                        .and_then(|n| n.first())
                        .is_some_and(|n| n.trim_start_matches('/') == detail.name)
                })
                .and_then(|s| s.labels.as_ref())
            else {
                continue;
            };
            if let Ok(quadlet) = crate::systemd::unit_for(&bus, &detail.name, labels).await {
                detail.unit_verified = Some(VerifiedUnit {
                    unit: t(&quadlet.unit),
                    source_path: t(&quadlet.source_path),
                });
            }
        }
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(UNITS_SECONDS), work).await;
}

/// Every part of the answer, and whether a list was cut to its limit. A
/// part that can't be read is sent empty (and said on the console).
pub async fn gather(
    docker: &Docker,
    settings: &crate::config::Settings,
) -> (Vec<InventoryPart>, bool) {
    let (mut details, summaries) = containers(docker).await.unwrap_or_else(|why| {
        eprintln!("{}", ghostship_engine::trouble::for_log(&why));
        (Vec::new(), Vec::new())
    });
    verify_units(&mut details, &summaries, settings.systemd.as_deref()).await;
    let images = images(docker).await.unwrap_or_else(|why| {
        eprintln!("{}", ghostship_engine::trouble::for_log(&why));
        Vec::new()
    });
    let networks = networks(docker).await.unwrap_or_else(|why| {
        eprintln!("{}", ghostship_engine::trouble::for_log(&why));
        Vec::new()
    });
    let cut = summaries.len() >= MAX_CONTAINERS
        || images.len() >= MAX_IMAGES
        || networks.len() >= MAX_NETWORKS;
    let quadlets = if settings.quadlets.is_empty() {
        Vec::new()
    } else {
        match hash_key(&settings.data) {
            Ok(key) => {
                let folders = settings.quadlets.clone();
                tokio::task::spawn_blocking(move || quadlets(&folders, &key))
                    .await
                    .unwrap_or_default()
            }
            Err(why) => {
                eprintln!("{why}");
                Vec::new()
            }
        }
    };
    let cut = cut || quadlets.len() >= MAX_QUADLETS;
    (
        vec![
            InventoryPart::Containers(details),
            InventoryPart::Images(images),
            InventoryPart::Networks(networks),
            InventoryPart::Quadlets(quadlets),
        ],
        cut,
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use bollard::models::{
        ContainerSummaryHostConfig, ContainerSummaryNetworkSettings, EndpointSettings, MountPoint,
    };

    #[test]
    fn a_folder_with_podmans_socket_counts_as_the_socket() {
        for path in [
            "/run/podman",
            "/run/podman/",
            "/var/run/podman",
            "/var/run",
            "/run/user/1000",
            "/run/user/1000/podman",
            "/run/user/1000/podman/podman.sock",
            "/var/run/docker.sock",
        ] {
            assert!(is_socket(path), "{path}");
        }
        for path in [
            "/run/podman-other",
            "/run/user/x/podman",
            "/run/user//podman",
            "/run/user/1000/podman/extra",
            "/run",
            "/srv/podman",
        ] {
            assert!(!is_socket(path), "{path}");
        }
    }

    fn summary() -> ContainerSummary {
        let labels: HashMap<String, String> = [
            ("com.docker.compose.project", "media"),
            ("com.docker.compose.service", "jellyfin"),
            ("com.docker.compose.depends_on", "db:service_started:false"),
            (
                "traefik.http.middlewares.auth.basicauth.users",
                "admin:$apr1$secret",
            ),
            ("PODMAN_SYSTEMD_UNIT", "jellyfin.service"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        ContainerSummary {
            id: Some("0123456789abcdef0123".into()),
            names: Some(vec!["/jellyfin".into()]),
            image: Some("jellyfin/jellyfin:10.11".into()),
            image_id: Some("sha256:abc".into()),
            command: Some("run --password=hunter2".into()),
            labels: Some(labels),
            host_config: Some(ContainerSummaryHostConfig {
                network_mode: Some("media_default".into()),
                annotations: Some(
                    [("secret".to_string(), "x".to_string())]
                        .into_iter()
                        .collect(),
                ),
            }),
            network_settings: Some(ContainerSummaryNetworkSettings {
                networks: Some(
                    [(
                        "media_default".to_string(),
                        EndpointSettings {
                            ip_address: Some("172.18.0.2".into()),
                            global_ipv6_address: Some(String::new()),
                            ..EndpointSettings::default()
                        },
                    )]
                    .into_iter()
                    .collect(),
                ),
            }),
            mounts: Some(vec![
                MountPoint {
                    typ: Some("bind".into()),
                    source: Some("/var/run/docker.sock".into()),
                    destination: Some("/var/run/docker.sock".into()),
                    rw: Some(false),
                    ..MountPoint::default()
                },
                MountPoint {
                    typ: Some("volume".into()),
                    name: Some("jellyfin-config".into()),
                    source: Some("/var/lib/docker/volumes/jellyfin-config/_data".into()),
                    destination: Some("/config".into()),
                    rw: Some(true),
                    ..MountPoint::default()
                },
            ]),
            ..ContainerSummary::default()
        }
    }

    #[test]
    fn only_allowed_labels_and_no_command_leave() {
        let detail = detail(&summary());
        let json = serde_json::to_string(&detail).unwrap();
        assert!(!json.contains("apr1"), "{json}");
        assert!(!json.contains("hunter2"), "{json}");
        assert!(
            !json.contains("annotations") && !json.contains("\"x\""),
            "{json}"
        );
        assert_eq!(detail.name, "jellyfin");
        assert_eq!(detail.id, "0123456789ab");
        assert_eq!(detail.project.as_deref(), Some("media"));
        assert_eq!(detail.depends_on, vec!["db".to_string()]);
        assert_eq!(detail.unit_claimed.as_deref(), Some("jellyfin.service"));
        assert!(detail.unit_verified.is_none());
        assert_eq!(detail.networks[0].ipv4.as_deref(), Some("172.18.0.2"));
        assert!(detail.networks[0].ipv6.is_none());
    }

    #[test]
    fn mounts_say_volume_names_and_the_socket() {
        let detail = detail(&summary());
        assert!(detail.mounts[0].socket && detail.mounts[0].read_only);
        assert_eq!(detail.mounts[1].source, "jellyfin-config");
        assert_eq!(detail.mounts[1].kind, "volume");
        assert!(!detail.mounts[1].socket && !detail.mounts[1].read_only);
    }

    #[test]
    fn a_podman_summary_without_settings_still_reads() {
        let podman = ContainerSummary {
            names: Some(vec!["/s51-a".into()]),
            ..ContainerSummary::default()
        };
        let detail = detail(&podman);
        assert_eq!(detail.name, "s51-a");
        assert!(detail.networks.is_empty() && detail.mounts.is_empty());
        assert_eq!(detail.network_mode, "");
    }

    #[test]
    fn quadlet_keys_keep_only_the_allowed_ones() {
        let file = "# a comment\n[Container]\nImage=docker.io/jellyfin/jellyfin:10.11\n\
                    Environment=PASSWORD=hunter2\nSecret=db-pass\nPod=media.pod\n\
                    PodmanArgs=--env X=y\nPublishPort=127.0.0.1:8096:8096\n\
                    Exec=sh -c 'secret'\nNetwork=media.network \\\n  more\n";
        let keys = quadlet_keys(file);
        let all = format!("{keys:?}");
        assert!(!all.contains("hunter2") && !all.contains("db-pass") && !all.contains("secret"));
        assert_eq!(
            keys.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            vec!["Image", "Pod", "PublishPort", "Network"]
        );
        assert_eq!(keys[3].1, "media.network    more");
    }

    #[test]
    fn a_comment_inside_a_continued_value_is_never_sent() {
        let file = "Network=media.network \\\n# Environment=PASSWORD=hunter2\n; Secret=x\n  more\n\
                    Image=a \\\nEnvironment=TOKEN=abc\nPod=media.pod\n";
        let keys = quadlet_keys(file);
        let all = format!("{keys:?}");
        assert!(
            !all.contains("hunter2") && !all.contains("Secret") && !all.contains("abc"),
            "{all}"
        );
        assert_eq!(
            keys[0],
            ("Network".to_string(), "media.network    more".to_string())
        );
        // The Image value swept up another key's text: dropped whole.
        assert_eq!(
            keys.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            vec!["Network", "Pod"]
        );
    }

    #[test]
    fn many_values_of_one_key_are_cut() {
        let file = "PublishPort=1\n".repeat(50);
        assert_eq!(quadlet_keys(&file).len(), MAX_KEY_VALUES);
    }

    #[test]
    fn kinds_come_from_the_ending() {
        assert_eq!(kind_of("a.container"), Some("container"));
        assert_eq!(kind_of("media.pod"), Some("pod"));
        assert_eq!(kind_of("x.service"), None);
        assert_eq!(kind_of(".container"), None);
        assert_eq!(kind_of("container"), None);
    }

    #[test]
    fn the_keyed_hash_changes_with_the_file_and_isnt_a_plain_hash() {
        use sha2::Digest;
        let key = [7u8; 32];
        let a = keyed_hash(&key, b"Image=x");
        assert_eq!(a.len(), 64);
        assert_ne!(a, keyed_hash(&key, b"Image=y"));
        assert_ne!(a, keyed_hash(&[8u8; 32], b"Image=x"));
        let plain: String = sha2::Sha256::digest(b"Image=x")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_ne!(a, plain);
    }

    #[test]
    fn the_folder_reader_skips_links_fifos_and_big_files() {
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let p = folder.path();
        std::fs::write(p.join("jellyfin.container"), "Image=a\nEnvironment=X=1\n").unwrap();
        std::fs::write(p.join("notes.txt"), "Image=b\n").unwrap();
        std::fs::write(outside.path().join("secret.container"), "Image=c\n").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.container"),
            p.join("link.container"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), p.join("away")).unwrap();
        rustix::fs::mknodat(
            rustix::fs::CWD,
            p.join("fifo.container"),
            rustix::fs::FileType::Fifo,
            Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        std::fs::write(
            p.join("big.container"),
            vec![b'#'; usize::try_from(MAX_QUADLET_BYTES).unwrap() + 1],
        )
        .unwrap();
        std::fs::create_dir(p.join("media")).unwrap();
        std::fs::write(p.join("media/media.pod"), "PodName=media\n").unwrap();
        std::fs::create_dir(p.join("jellyfin.container.d")).unwrap();
        std::fs::write(p.join("jellyfin.container.d/x.container"), "Image=d\n").unwrap();

        let found = quadlets(&[p.to_path_buf()], &[1u8; 32]);
        let names: Vec<&str> = found.iter().map(|q| q.name.as_str()).collect();
        assert_eq!(names, vec!["jellyfin.container", "media/media.pod"]);
        assert_eq!(found[0].keys, vec![("Image".to_string(), "a".to_string())]);
        assert_eq!(found[1].kind, "pod");
    }

    #[test]
    fn every_label_read_is_an_allowed_one() {
        use ghostship_proto::inventory::LABELS;
        for used in [
            "com.docker.compose.project",
            "com.docker.compose.service",
            "com.docker.compose.depends_on",
            "PODMAN_SYSTEMD_UNIT",
            "io.containers.autoupdate",
        ] {
            assert!(LABELS.contains(&used), "{used}");
        }
    }

    #[test]
    fn a_damaged_or_open_hash_key_is_an_error_not_a_new_key() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join("inventory.key");
        std::fs::write(&path, b"short").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(hash_key(data.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"short");
        std::fs::write(&path, [1u8; 32]).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(hash_key(data.path()).is_err());
    }

    #[test]
    fn two_at_once_keep_one_key() {
        let data = tempfile::tempdir().unwrap();
        let folder = data.path().to_path_buf();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let folder = folder.clone();
                std::thread::spawn(move || hash_key(&folder).unwrap())
            })
            .collect();
        let keys: Vec<Vec<u8>> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert!(keys.windows(2).all(|pair| pair[0] == pair[1]));
        // No temporary files left.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn the_hash_key_is_kept_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir().unwrap();
        let first = hash_key(data.path()).unwrap();
        assert_eq!(first, hash_key(data.path()).unwrap());
        let mode = std::fs::metadata(data.path().join("inventory.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
