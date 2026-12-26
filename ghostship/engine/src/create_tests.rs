#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::create::{parse_binds, parse_env, parse_ports, quadlet_text};

fn spec() -> ContainerSpec {
    ContainerSpec {
        name: "web".into(),
        image: "docker.io/library/nginx:1.27".into(),
        ports: parse_ports("8080:80\n5353:53/udp").unwrap(),
        binds: parse_binds("web-data:/data:ro").unwrap(),
        env: parse_env("TZ=UTC\nAPI_TOKEN").unwrap(),
        networks: vec!["front".into(), "back".into()],
        restart_policy: "unless-stopped".into(),
        ..ContainerSpec::default()
    }
}

#[test]
fn the_body_says_what_the_form_said() {
    let kept = HashMap::from([("API_TOKEN".to_string(), "kept-value".to_string())]);
    let (body, later) = body_for(&spec(), &kept);
    let env = body.env.unwrap();
    assert!(env.contains(&"TZ=UTC".to_string()));
    assert!(env.contains(&"API_TOKEN=kept-value".to_string()));
    let host = body.host_config.unwrap();
    assert_eq!(host.binds.unwrap(), ["web-data:/data:ro"]);
    let ports = host.port_bindings.unwrap();
    assert_eq!(
        ports["80/tcp"].as_ref().unwrap()[0].host_port.as_deref(),
        Some("8080")
    );
    assert!(ports.contains_key("53/udp"));
    assert_eq!(
        host.restart_policy.unwrap().name,
        Some(RestartPolicyNameEnum::UNLESS_STOPPED)
    );
    assert_eq!(host.network_mode.as_deref(), Some("front"));
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].0, "back");
}

#[test]
fn a_kept_value_missing_is_left_out() {
    let (body, _) = body_for(&spec(), &HashMap::new());
    let env = body.env.unwrap();
    assert!(!env.iter().any(|line| line.starts_with("API_TOKEN")));
}

#[test]
fn host_network_joins_nothing_else() {
    let mut asked = spec();
    asked.networks = vec!["host".into(), "back".into()];
    let (body, later) = body_for(&asked, &HashMap::new());
    assert_eq!(
        body.host_config.unwrap().network_mode.as_deref(),
        Some("host")
    );
    assert!(body.networking_config.is_none());
    assert!(later.is_empty());
}

fn runs() -> Runs {
    Runs {
        image: "docker.io/library/nginx:1.27".into(),
        entrypoint: vec!["/docker-entrypoint.sh".into()],
        command: vec!["nginx".into(), "-g".into(), "daemon off;".into()],
        mounts: vec![
            ("web-data".into(), "/data".into()),
            ("/var/lib/volumes/web-data/_data".into(), "/data".into()),
        ],
    }
}

#[test]
fn kept_values_go_only_into_a_container_that_runs_the_same() {
    // As it was, and with the image's own program.
    assert_eq!(kept_refusal(&spec(), "web", &runs()), None);
    let mut same = spec();
    same.image = "nginx:1.27".into();
    same.entrypoint = runs().entrypoint;
    same.command = runs().command;
    same.binds = parse_binds("web-data:/data/").unwrap();
    assert_eq!(kept_refusal(&same, "web", &runs()), None);
    // Another image, tag, program or folder: the values could be read out.
    let mut image = spec();
    image.image = "docker.io/library/nginx:evil".into();
    assert!(kept_refusal(&image, "web", &runs()).is_some());
    let mut command = spec();
    command.command = vec!["env".into()];
    assert!(kept_refusal(&command, "web", &runs()).is_some());
    let mut entrypoint = spec();
    entrypoint.entrypoint = vec!["sh".into()];
    assert!(kept_refusal(&entrypoint, "web", &runs()).is_some());
    let mut folder = spec();
    folder.binds = parse_binds("web-data:/data\ntools:/usr/local/bin").unwrap();
    assert!(kept_refusal(&folder, "web", &runs()).is_some());
    let mut moved = spec();
    moved.binds = parse_binds("web-data:/usr/local/bin").unwrap();
    assert!(kept_refusal(&moved, "web", &runs()).is_some());
}

#[test]
fn kept_values_of_a_pinned_image_need_the_very_same_image() {
    let mut old = runs();
    old.image = "sha256:0123".into();
    let mut pinned = spec();
    pinned.image = "sha256:0123".into();
    assert_eq!(kept_refusal(&pinned, "web", &old), None);
    assert!(kept_refusal(&spec(), "web", &old).is_some());
}

fn volumes(pairs: &[(&str, &str)]) -> KeptVolumes {
    let mut all = KeptVolumes::new();
    for (volume, container) in pairs {
        all.entry(volume.to_string())
            .or_default()
            .insert(container.to_string());
    }
    all
}

#[test]
fn a_protected_containers_volumes_are_remembered() {
    let now = volumes(&[("caddy_data", "caddy"), ("caddy_config", "caddy")]);
    let (first, full) = with_volumes(&KeptVolumes::new(), &now);
    let first = first.unwrap();
    assert!(!full);
    assert_eq!(first, now);
    // The same again, or the container gone: nothing to save, none dropped.
    assert_eq!(with_volumes(&first, &now), (None, false));
    assert_eq!(with_volumes(&first, &KeptVolumes::new()), (None, false));
    // A second protected container with the same volume is remembered too.
    let other = volumes(&[("caddy_data", "backup")]);
    let (both, full) = with_volumes(&first, &other);
    assert!(!full);
    assert_eq!(
        both.unwrap(),
        volumes(&[
            ("caddy_data", "caddy"),
            ("caddy_data", "backup"),
            ("caddy_config", "caddy")
        ])
    );
}

#[test]
fn a_full_list_of_volumes_takes_no_new_one_and_drops_none() {
    let mut all = KeptVolumes::new();
    for number in 0..MAX_KEPT_VOLUMES {
        all.entry(format!("data{number}"))
            .or_default()
            .insert("app".to_string());
    }
    let late = volumes(&[("late", "caddy")]);
    assert_eq!(with_volumes(&all, &late), (None, true));
    let known = volumes(&[("data0", "app")]);
    assert_eq!(with_volumes(&all, &known), (None, false));
    // A known volume still takes another container, up to its own limit.
    let (next, full) = with_volumes(&all, &volumes(&[("data0", "backup")]));
    assert!(!full);
    assert_eq!(next.unwrap()["data0"].len(), 2);
    let mut crowded = KeptVolumes::new();
    for number in 0..MAX_KEPT_OWNERS {
        crowded
            .entry("shared".to_string())
            .or_default()
            .insert(format!("app{number}"));
    }
    assert_eq!(
        with_volumes(&crowded, &volumes(&[("shared", "late")])),
        (None, true)
    );
}

#[test]
fn a_container_no_longer_protected_frees_only_its_own_volumes() {
    let all = volumes(&[
        ("db_data", "db"),
        ("shared", "db"),
        ("shared", "backup"),
        ("caddy_data", "caddy"),
    ]);
    let has =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| name.to_string()).collect() };
    // The label was taken off db: it is seen by that name with its volumes.
    let freed = freed_by(
        &all,
        "db",
        &has(&["db_data", "shared", "caddy_data", "new"]),
    );
    assert_eq!(
        freed,
        vec![
            ("db_data".to_string(), "db".to_string()),
            ("shared".to_string(), "db".to_string())
        ]
    );
    // db_data is free; the one backup was seen with stays guarded, and so
    // does a volume remembered for another container.
    assert_eq!(
        without_owners(&all, &freed).unwrap(),
        volumes(&[("shared", "backup"), ("caddy_data", "caddy")])
    );
    // A container merely named db, without the volume, frees nothing.
    assert!(freed_by(&all, "db", &has(&["other"])).is_empty());
    assert!(freed_by(&all, "db", &[]).is_empty());
    // One that has the volume under another name frees nothing either.
    assert!(freed_by(&all, "web", &has(&["db_data", "shared"])).is_empty());
    assert_eq!(without_owners(&all, &[]), None);
    assert_eq!(
        without_owners(&all, &[("db_data".to_string(), "web".to_string())]),
        None
    );
    // The second container counts once the first is free.
    let later = without_owners(&all, &freed).unwrap();
    let freed = freed_by(&later, "backup", &has(&["shared"]));
    assert_eq!(
        without_owners(&later, &freed).unwrap(),
        volumes(&[("caddy_data", "caddy")])
    );
}

#[test]
fn an_edit_keeps_the_volumes_its_container_has() {
    let bind = |source: &str, read_only: bool| Bind {
        source: source.to_string(),
        target: "/data".to_string(),
        read_only,
    };
    let had: HashMap<String, bool> =
        [("site".to_string(), true), ("certs".to_string(), false)].into();
    // Nothing known of the old container (Add container, Duplicate): each
    // named volume is asked for; a folder never is.
    let binds = [
        bind("site", false),
        bind("/srv/media", false),
        bind("certs", true),
    ];
    assert_eq!(
        asked_volumes(&binds, &HashMap::new()),
        vec!["site", "certs"]
    );
    // Edit: what it has is kept as it was, or with less.
    assert!(asked_volumes(&binds, &had).is_empty());
    assert!(asked_volumes(&[bind("site", true)], &had).is_empty());
    // Read-only before, writable now: asked for again.
    assert_eq!(asked_volumes(&[bind("certs", false)], &had), vec!["certs"]);
    // A volume it didn't have: asked for.
    assert_eq!(
        asked_volumes(&[bind("site", false), bind("caddy_data", true)], &had),
        vec!["caddy_data"]
    );
}

#[test]
fn a_remembered_containers_name_is_not_taken_by_rename() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(name_refusal(dir.path(), "db", false), Ok(None));
    remember_volumes(dir.path(), &volumes(&[("db_data", "db")])).unwrap();
    let why = name_refusal(dir.path(), "db", false).unwrap().unwrap();
    assert!(why.contains("db_data"), "{why}");
    assert_eq!(name_refusal(dir.path(), "db2", false), Ok(None));
    assert_eq!(name_refusal(dir.path(), "db_data", false), Ok(None));
    // With stack_powers any name, and the list isn't read.
    assert_eq!(name_refusal(dir.path(), "db", true), Ok(None));
    // A list that can't be read refuses.
    std::fs::write(dir.path().join("protected-volumes.json"), "{").unwrap();
    assert!(name_refusal(dir.path(), "db", false).is_err());
    assert_eq!(name_refusal(dir.path(), "db", true), Ok(None));
}

#[test]
fn remembered_volumes_are_kept_and_a_broken_list_is_never_empty() {
    let dir = tempfile::tempdir().unwrap();
    // No file yet: nothing remembered.
    assert_eq!(kept_volumes(dir.path()).unwrap(), KeptVolumes::new());
    let now = volumes(&[("caddy_data", "caddy")]);
    assert_eq!(remember_volumes(dir.path(), &now), Ok(false));
    assert_eq!(kept_volumes(dir.path()).unwrap(), now);
    // Forgotten only by name (when the engine said it is gone).
    forget_volumes(dir.path(), &["other".to_string()]);
    assert_eq!(kept_volumes(dir.path()).unwrap(), now);
    forget_volumes(dir.path(), &["caddy_data".to_string()]);
    assert!(kept_volumes(dir.path()).unwrap().is_empty());
    // A file that isn't what Ghostship wrote: an error, never "none
    // protected", and it is left as it is.
    let path = dir.path().join("protected-volumes.json");
    std::fs::write(&path, "[\"not\", \"a list of volumes\"").unwrap();
    let why = kept_volumes(dir.path()).unwrap_err();
    assert!(why.contains("protected-volumes.json"), "{why}");
    assert!(remember_volumes(dir.path(), &now).is_err());
    forget_volumes(dir.path(), &["caddy_data".to_string()]);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[\"not\", \"a list of volumes\""
    );
    // The right shape with the wrong kind of thing in it is broken too.
    std::fs::write(&path, "[1, 2]").unwrap();
    assert!(kept_volumes(dir.path()).is_err());
}

#[test]
fn a_port_is_published_on_the_address_asked() {
    let asked = ContainerSpec {
        ports: parse_ports("127.0.0.1:8080:80\n[::1]:8080:80\n9090:80").unwrap(),
        ..spec()
    };
    let (body, _) = body_for(&asked, &HashMap::new());
    let bindings = body.host_config.unwrap().port_bindings.unwrap();
    let said: Vec<_> = bindings["80/tcp"]
        .as_ref()
        .unwrap()
        .iter()
        .map(|one| (one.host_ip.as_deref(), one.host_port.as_deref()))
        .collect();
    assert_eq!(
        said,
        [
            (Some("127.0.0.1"), Some("8080")),
            (Some("::1"), Some("8080")),
            (None, Some("9090"))
        ]
    );
    let text = quadlet_text(&asked);
    assert!(
        text.contains("PublishPort=127.0.0.1:8080:80/tcp\n"),
        "{text}"
    );
    assert!(text.contains("PublishPort=[::1]:8080:80/tcp\n"), "{text}");
    assert!(text.contains("PublishPort=9090:80/tcp\n"), "{text}");
}

#[test]
fn what_an_older_bottleship_asks_keeps_the_old_addresses() {
    // Ports as (container port and protocol, address, host port).
    let bindings = |list: &[(&str, &str, &str)]| {
        let mut map: HashMap<String, Option<Vec<PortBinding>>> = HashMap::new();
        for (key, ip, port) in list {
            map.entry((*key).to_string())
                .or_insert_with(|| Some(Vec::new()))
                .get_or_insert_default()
                .push(PortBinding {
                    host_ip: (!ip.is_empty()).then(|| (*ip).to_string()),
                    host_port: Some((*port).to_string()),
                });
        }
        HostConfig {
            port_bindings: Some(map),
            ..HostConfig::default()
        }
    };
    let kept = |asked: &[(&str, &str)], old: &[(&str, &str, &str)], podman: bool| {
        let asked: Vec<_> = asked.iter().map(|(key, port)| (*key, "", *port)).collect();
        let mut host = bindings(&asked);
        keep_addresses(&mut host, &bindings(old), podman)?;
        let mut said = Vec::new();
        for (key, list) in host.port_bindings.unwrap() {
            for one in list.unwrap() {
                said.push(format!(
                    "{key} {}|{}",
                    one.host_ip.unwrap_or_default(),
                    one.host_port.unwrap_or_default()
                ));
            }
        }
        said.sort();
        Ok::<_, String>(said)
    };
    let after = |asked: &[(&str, &str)], old: &[(&str, &str, &str)]| kept(asked, old, false);
    let refused = |asked: &[(&str, &str)], old: &[(&str, &str, &str)]| {
        after(asked, old)
            .unwrap_err()
            .starts_with("update Bottleship first")
    };
    let local = [("80/tcp", "127.0.0.1", "8080"), ("80/tcp", "::1", "8080")];
    assert_eq!(
        after(&[("80/tcp", "8080"), ("80/tcp", "8080")], &local).unwrap(),
        ["80/tcp 127.0.0.1|8080", "80/tcp ::1|8080"]
    );
    let one = [("80/tcp", "127.0.0.1", "8080")];
    assert_eq!(
        after(&[("80/tcp", "8080")], &one).unwrap(),
        ["80/tcp 127.0.0.1|8080"]
    );
    // Another container port, protocol or host port: it can't be placed.
    assert!(refused(&[("81/tcp", "8080")], &one));
    assert!(refused(&[("80/udp", "8080")], &one));
    assert!(refused(&[("80/tcp", "9090")], &one));
    let mixed = [("80/tcp", "127.0.0.1", "8080"), ("80/tcp", "", "9090")];
    assert!(refused(&[("80/tcp", "7070"), ("80/tcp", "9090")], &mixed));
    let swapped = [("80/tcp", "127.0.0.1", "8080"), ("81/tcp", "", "9090")];
    assert!(refused(&[("80/tcp", "9090"), ("81/tcp", "8080")], &swapped));
    let both = [("80/tcp", "::1", "8080"), ("81/tcp", "0.0.0.0", "8080")];
    assert!(refused(&[("82/tcp", "8080")], &both));
    // Every port open before: saved as asked.
    let open = [("80/tcp", "", "8080")];
    assert_eq!(
        after(&[("80/tcp", "9090")], &open).unwrap(),
        ["80/tcp |9090"]
    );
    assert_eq!(
        after(&[("81/udp", "8080")], &open).unwrap(),
        ["81/udp |8080"]
    );
    assert_eq!(after(&[("80/tcp", "8080")], &[]).unwrap(), ["80/tcp |8080"]);
    // Podman gives 0.0.0.0 for every address; on Docker it is one.
    let four = [("80/tcp", "0.0.0.0", "8080")];
    assert_eq!(
        kept(&[("80/tcp", "9090")], &four, true).unwrap(),
        ["80/tcp |9090"]
    );
    assert!(refused(&[("80/tcp", "9090")], &four));
}

#[test]
fn a_request_names_every_ports_address_or_none() {
    let ports = |text: &str| parse_ports(text).unwrap();
    assert_eq!(addresses_unsaid(&ports("8080:80\n9090:90")), Ok(true));
    assert_eq!(
        addresses_unsaid(&ports("127.0.0.1:8080:80\n[::1]:9090:90")),
        Ok(false)
    );
    assert!(addresses_unsaid(&ports("127.0.0.1:8080:80\n9090:90")).is_err());
}

#[test]
fn a_number_the_engine_picked_is_not_asked_for_again() {
    let one = |ip: &str, port: &str| PortBinding {
        host_ip: (!ip.is_empty()).then(|| ip.to_string()),
        host_port: Some(port.to_string()),
    };
    let map = |list: Vec<(&str, Vec<PortBinding>)>| {
        list.into_iter()
            .map(|(key, bindings)| (key.to_string(), Some(bindings)))
            .collect::<HashMap<_, _>>()
    };
    let set = |list| HostConfig {
        port_bindings: Some(map(list)),
        ..HostConfig::default()
    };
    // One picked on one address, one range, one fixed.
    let old = set(vec![
        ("80/tcp", vec![one("127.0.0.1", "")]),
        ("81/tcp", vec![one("", "9000-9010")]),
        ("82/tcp", vec![one("", "8082")]),
    ]);
    let live = map(vec![
        ("80/tcp", vec![one("127.0.0.1", "32768")]),
        ("81/tcp", vec![one("0.0.0.0", "9003"), one("::", "9003")]),
        ("82/tcp", vec![one("0.0.0.0", "8082")]),
    ]);
    let mut host = set(vec![
        ("80/tcp", vec![one("127.0.0.1", "32768")]),
        ("81/tcp", vec![one("", "9003")]),
        ("82/tcp", vec![one("", "8082")]),
    ]);
    keep_unfixed(&mut host, &old, &live);
    assert_eq!(host.port_bindings, old.port_bindings);
    // A number typed over it is meant.
    let mut host = set(vec![("80/tcp", vec![one("127.0.0.1", "8080")])]);
    keep_unfixed(&mut host, &old, &live);
    assert_eq!(
        host.port_bindings,
        Some(map(vec![("80/tcp", vec![one("127.0.0.1", "8080")])]))
    );
    // An older Bottleship names no address: the setting is found all the same,
    // and then keeps its address.
    let mut host = set(vec![("80/tcp", vec![one("", "32768")])]);
    keep_unfixed(&mut host, &old, &live);
    keep_addresses(&mut host, &old, false).unwrap();
    assert_eq!(
        host.port_bindings,
        Some(map(vec![("80/tcp", vec![one("127.0.0.1", "")])]))
    );
    // Every exposed port published: there is no setting, and none is made.
    let all = HostConfig {
        publish_all_ports: Some(true),
        ..HostConfig::default()
    };
    let mut host = set(vec![("80/tcp", vec![one("", "32768")])]);
    keep_unfixed(&mut host, &all, &live);
    let picked = PortBinding {
        host_ip: None,
        host_port: None,
    };
    assert_eq!(
        host.port_bindings,
        Some(map(vec![("80/tcp", vec![picked])]))
    );
}
