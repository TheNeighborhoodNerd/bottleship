#![allow(clippy::unwrap_used)]
use super::*;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn labels(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(f, c)| ((*f).to_owned(), (*c).to_owned()))
        .collect()
}

fn volume<'a>(name: &'a str, labels: &'a HashMap<String, String>) -> Item<'a> {
    Item::Volume { name, labels }
}

fn network<'a>(name: &'a str, labels: &'a HashMap<String, String>) -> Item<'a> {
    Item::Network { name, labels }
}

fn known() -> QuadletNames {
    QuadletNames {
        folders_known: true,
        ..QuadletNames::default()
    }
}

#[test]
fn stopped_quadlet_volume_is_kept() {
    // A stopped quadlet has no container (it runs with --rm): only the
    // quadlet files say the volume is its data.
    let names = quadlet_names(&files(&[
        ("jellyfin-config.volume", "[Volume]\n"),
        (
            "jellyfin.container",
            "[Container]\nImage=docker.io/jellyfin/jellyfin:latest\nVolume=jellyfin-config.volume:/config\n",
        ),
    ]));
    let none = HashMap::new();
    let item = volume("systemd-jellyfin-config", &none);
    assert_eq!(
        kept_reason(&item, &Uses::default(), &names, true, &HashSet::new()),
        Some("named in a quadlet file".to_owned())
    );
}

#[test]
fn podman_without_quadlet_folders_keeps_every_volume() {
    let none = HashMap::new();
    let item = volume("data", &none);
    let unknown = QuadletNames::default();
    let why = kept_reason(&item, &Uses::default(), &unknown, true, &HashSet::new()).unwrap();
    assert!(why.contains("GHOSTSHIP_QUADLETS"), "{why}");
    assert_eq!(
        kept_reason(&item, &Uses::default(), &unknown, false, &HashSet::new()),
        None
    );
    assert_eq!(
        kept_reason(&item, &Uses::default(), &known(), true, &HashSet::new()),
        None
    );
}

#[test]
fn compose_volume_is_kept() {
    let compose = labels(&[("com.docker.compose.project", "media")]);
    assert_eq!(
        kept_reason(
            &volume("media_data", &compose),
            &Uses::default(),
            &known(),
            false,
            &HashSet::new()
        ),
        Some("belongs to stack media".to_owned())
    );
}

#[test]
fn built_in_networks_and_protected_images_are_kept() {
    let none = HashMap::new();
    for name in ["bridge", "podman", "host", "none"] {
        assert_eq!(
            kept_reason(
                &network(name, &none),
                &Uses::default(),
                &known(),
                true,
                &HashSet::new()
            ),
            Some("a built-in network".to_owned()),
            "{name}"
        );
    }
    let caddy: ContainerSummary = serde_json::from_str(
        r#"{"Id": "aaaaaaaaaaaaaaaa", "Image": "docker.io/library/caddy:2", "ImageID": "sha256:caddyimage", "State": "exited"}"#,
    )
    .unwrap();
    let (uses, protected) = uses_of(&[caddy], "bbbbbbbbbbbbbbbb");
    assert!(protected.contains("sha256:caddyimage"));
    let tags = vec!["docker.io/library/caddy:2".to_owned()];
    let item = Item::Image {
        id: "sha256:caddyimage",
        tags: &tags,
        labels: &none,
    };
    assert_eq!(
        kept_reason(&item, &uses, &known(), true, &protected),
        Some("the image of a protected container".to_owned())
    );
}

#[test]
fn protected_image_without_a_container_is_kept() {
    let none = HashMap::new();
    for tag in [
        "registry.example.com/x/bottleship:0.0.4",
        "ghcr.io/example/ghostship:latest",
        "docker.io/library/caddy:2",
    ] {
        let tags = vec![tag.to_owned()];
        let item = Item::Image {
            id: "sha256:idle",
            tags: &tags,
            labels: &none,
        };
        assert_eq!(
            kept_reason(&item, &Uses::default(), &known(), false, &HashSet::new()),
            Some("the image of a protected container".to_owned()),
            "{tag}"
        );
    }
}

#[test]
fn deny_prune_label_keeps_it() {
    let denied = labels(&[("ghostship.deny", "stop, prune")]);
    assert!(
        kept_reason(
            &network("web", &denied),
            &Uses::default(),
            &known(),
            false,
            &HashSet::new()
        )
        .unwrap()
        .contains("ghostship.deny")
    );
    let other = labels(&[("ghostship.deny", "stop")]);
    assert_eq!(
        kept_reason(
            &network("web", &other),
            &Uses::default(),
            &known(),
            false,
            &HashSet::new()
        ),
        None
    );
}

#[test]
fn volumes_need_prune_volumes() {
    let only_prune = vec!["prune".to_owned()];
    assert_eq!(
        prune_refusal(&PruneWhat::UnusedVolumes, &only_prune),
        Some("this machine doesn't allow \"prune_volumes\"".to_owned())
    );
    assert_eq!(prune_refusal(&PruneWhat::UnusedNetworks, &only_prune), None);
    assert_eq!(
        prune_refusal(
            &PruneWhat::UnusedImages {
                untagged_only: false
            },
            &[]
        ),
        Some("this machine doesn't allow \"prune\"".to_owned())
    );
}

#[test]
fn used_image_is_never_removed() {
    let mut uses = Uses::default();
    uses.images.insert("sha256:inuse".to_owned(), 1);
    let none = HashMap::new();
    let item = Item::Image {
        id: "sha256:inuse",
        tags: &[],
        labels: &none,
    };
    assert_eq!(
        kept_reason(&item, &uses, &known(), false, &HashSet::new()),
        Some("used by a container".to_owned())
    );
}

#[test]
fn volume_name_from_generated_unit() {
    let from_file = quadlet_names(&files(&[(
        "data.volume",
        "[Volume]\nVolumeName=demo_data\n",
    )]));
    assert!(from_file.volumes.contains("demo_data"));
    assert!(!from_file.volumes.contains("systemd-data"));
    // Lines generated by Podman's quadlet generator in the 2026-12-13 study
    // (host paths swapped for /srv ones).
    let run = names_from_exec_start(&words(
        "/usr/bin/podman run --name demo-web --cidfile=%t/%N.cid --replace --rm --cgroups=split \
         --sdnotify=conmon -d -v demo_data:/usr/share/nginx/html -v /srv/demo/site:/site:ro,Z \
         --label io.containers.autoupdate=registry --env-file /srv/demo/web.env \
         --pod-id-file %t/demo-pod.pod-id docker.io/library/nginx:alpine",
    ));
    assert_eq!(run.volumes, HashSet::from(["demo_data".to_owned()]));
    assert_eq!(run.images, HashSet::from(["nginx:alpine".to_owned()]));
    let joined = names_from_exec_start(&words(
        "/usr/bin/podman run --name systemd-%N --cidfile=%t/%N.cid --replace --rm --cgroups=split \
         --network demo_default --sdnotify=conmon -d --pod-id-file %t/demo-pod.pod-id \
         docker.io/library/redis:alpine",
    ));
    assert_eq!(joined.networks, HashSet::from(["demo_default".to_owned()]));
    assert!(joined.images.contains("redis:alpine"));
    let made = names_from_exec_start(&words("/usr/bin/podman volume create --ignore demo_data"));
    assert!(made.volumes.contains("demo_data"));
    let net = names_from_exec_start(&words(
        "/usr/bin/podman network create --ignore demo_default",
    ));
    assert!(net.networks.contains("demo_default"));
}

#[test]
fn modes_and_paths_are_not_names() {
    let names = names_from_exec_start(&words(
        "/usr/bin/podman run -v /data -v ./here:/x --network=host --network container:other \
         --mount type=volume,source=kept,destination=/k --mount type=bind,source=/etc,destination=/e \
         img:1 sh -c true",
    ));
    assert_eq!(names.volumes, HashSet::from(["kept".to_owned()]));
    assert!(names.networks.is_empty());
    assert_eq!(names.images, HashSet::from(["img:1".to_owned()]));
}

#[test]
fn systemd_and_file_names_are_joined() {
    let from_units =
        names_from_exec_start(&words("/usr/bin/podman volume create --ignore only_unit"));
    let from_files = quadlet_names(&files(&[("only_file.volume", "[Volume]\n")]));
    let both = from_units.join(from_files);
    let none = HashMap::new();
    for name in ["only_unit", "systemd-only_file"] {
        assert!(
            kept_reason(
                &volume(name, &none),
                &Uses::default(),
                &both,
                true,
                &HashSet::new()
            )
            .is_some(),
            "{name}"
        );
    }
}

#[test]
fn quadlet_image_matches_however_written() {
    let names = quadlet_names(&files(&[("web.container", "[Container]\nImage=nginx\n")]));
    let tags = vec!["docker.io/library/nginx:latest".to_owned()];
    let none = HashMap::new();
    let item = Item::Image {
        id: "sha256:x",
        tags: &tags,
        labels: &none,
    };
    assert_eq!(
        kept_reason(&item, &Uses::default(), &names, true, &HashSet::new()),
        Some("named in a quadlet file".to_owned())
    );
}

#[test]
fn disk_facts_skip_unmeasured_volumes() {
    let facts = parse_disk_facts(
        br#"{"LayersSize": 1000, "Images": [{"Size": 600, "SharedSize": 100, "Containers": 0}, {"Size": 400, "Containers": 1}],
            "Containers": [{"SizeRw": 7}], "Volumes": [{"Name": "a", "UsageData": {"Size": 50, "RefCount": 0}},
            {"Name": "b", "UsageData": {"Size": -1, "RefCount": 1}}], "BuildCache": [{"Size": 9}]}"#,
    )
    .unwrap();
    assert_eq!(facts.totals.images, 1000);
    assert_eq!(facts.totals.reclaimable_images, 500);
    assert_eq!(facts.totals.containers, 7);
    assert_eq!(
        (facts.totals.volumes, facts.totals.reclaimable_volumes),
        (50, 50)
    );
    assert_eq!(facts.totals.build_cache, 9);
    assert_eq!(facts.volume_sizes.get("a"), Some(&50));
    assert_eq!(facts.volume_sizes.get("b"), None);
}

#[test]
fn disk_facts_keep_each_containers_writable_layer() {
    let facts = parse_disk_facts(
        br#"{"Containers": [{"Names": ["/shop-db"], "SizeRw": 7340032}, {"SizeRw": 5}, {"Names": ["/web"]}]}"#,
    )
    .unwrap();
    assert_eq!(
        facts.container_sizes,
        vec![
            ghostship_proto::storage::ContainerSpace {
                name: "shop-db".into(),
                size_rw: 7_340_032
            },
            ghostship_proto::storage::ContainerSpace {
                name: "web".into(),
                size_rw: 0
            },
        ]
    );
}

/// Against the user's systemd with a quadlet made for the test:
/// `GHOSTSHIP_REAL_BUS=unix:path=$XDG_RUNTIME_DIR/bus LIVE_VOLUME=name cargo test -p ghostship-engine -- --ignored systemd_lists`.
#[tokio::test]
#[ignore = "needs a real systemd with a quadlet"]
async fn systemd_lists_quadlet_names() {
    let bus = crate::systemd::connect(&std::env::var("GHOSTSHIP_REAL_BUS").unwrap())
        .await
        .unwrap();
    let names = quadlet_names_from_systemd(&bus).await.unwrap();
    println!("{names:?}");
    assert!(
        names
            .volumes
            .contains(&std::env::var("LIVE_VOLUME").unwrap())
    );
}

/// Against a throwaway engine holding only made-up items (never a real
/// machine's: this removes things):
/// `LIVE_STORAGE_SOCKET=/path/podman.sock cargo test -p ghostship-engine -- --ignored storage_live`.
#[tokio::test]
#[ignore = "needs a throwaway engine; removes its unused items"]
async fn storage_live_report_and_prune() {
    use ghostship_proto::storage::StoragePart;
    let socket = std::path::PathBuf::from(std::env::var("LIVE_STORAGE_SOCKET").unwrap());
    let docker = crate::containers::connect(socket.to_str().unwrap()).unwrap();
    let allowed = vec!["prune".to_owned(), "prune_volumes".to_owned()];
    // No quadlet folders on Podman: nothing is removed from volumes.
    let blind = prune(
        &docker,
        &socket,
        &QuadletNames::default(),
        true,
        "",
        &allowed,
        &PruneWhat::UnusedVolumes,
    )
    .await
    .unwrap();
    println!("blind {blind:?}");
    assert!(blind.removed.is_empty());

    let names = known();
    let pages = report(&docker, &socket, &names, true, "", 1, 2, true)
        .await
        .unwrap();
    let mut volumes = Vec::new();
    let mut networks = Vec::new();
    for page in pages {
        match page.part {
            StoragePart::Volumes(found) => volumes.extend(found),
            StoragePart::Networks(found) => networks.extend(found),
            StoragePart::Totals(totals) => println!("totals {totals:?}"),
            StoragePart::Containers(found) => println!("containers {found:?}"),
            StoragePart::Images(found) => {
                for image in found {
                    println!("image {:?} {} {:?}", image.tags, image.size, image.kept);
                }
            }
        }
    }
    let why = |name: &str| {
        volumes
            .iter()
            .find(|v| v.name == name)
            .unwrap()
            .kept
            .clone()
    };
    for volume in &volumes {
        println!("volume {} {:?} {:?}", volume.name, volume.size, volume.kept);
    }
    assert_eq!(why("loose_data"), None);
    assert_eq!(why("used_data").as_deref(), Some("used by a container"));
    assert_eq!(why("demo_db").as_deref(), Some("belongs to stack demo"));
    assert_eq!(
        why("keep_me").as_deref(),
        Some("labelled ghostship.protected")
    );
    let net = |name: &str| {
        networks
            .iter()
            .find(|n| n.name == name)
            .unwrap()
            .kept
            .clone()
    };
    assert_eq!(net("loose_net"), None);
    // Podman's compat API names its default network "bridge".
    assert_eq!(net("bridge").as_deref(), Some("a built-in network"));
    assert_eq!(net("used_net").as_deref(), Some("used by a container"));

    let gone = prune(
        &docker,
        &socket,
        &names,
        true,
        "",
        &allowed,
        &PruneWhat::UnusedVolumes,
    )
    .await
    .unwrap();
    println!("volumes {gone:?}");
    assert_eq!(gone.removed, vec!["loose_data".to_owned()]);
    let gone = prune(
        &docker,
        &socket,
        &names,
        true,
        "",
        &allowed,
        &PruneWhat::UnusedNetworks,
    )
    .await
    .unwrap();
    println!("networks {gone:?}");
    assert_eq!(gone.removed, vec!["loose_net".to_owned()]);
    let gone = prune(
        &docker,
        &socket,
        &names,
        true,
        "",
        &allowed,
        &PruneWhat::UnusedImages {
            untagged_only: false,
        },
    )
    .await
    .unwrap();
    println!("images {gone:?}");
    assert_eq!(gone.removed.len(), 1, "busybox, under both its tags");
    assert!(gone.freed > 0);
    assert!(
        gone.kept
            .iter()
            .any(|(_, why)| why == "used by a container")
    );
}
