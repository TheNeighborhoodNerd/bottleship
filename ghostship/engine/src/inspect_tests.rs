#![allow(clippy::unwrap_used)]
use super::*;

fn target(name: &str, image: &str, labels: &[(&str, &str)]) -> Target {
    Target {
        id: "0123456789abcdef".into(),
        name: name.into(),
        images: vec![image.into()],
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

fn found(labels: serde_json::Value) -> ContainerInspectResponse {
    serde_json::from_value(serde_json::json!({
        "Id": "0123456789abcdef0123",
        "Image": "sha256:aaaabbbbccccdddd",
        "Created": "2026-12-13T22:05:25Z",
        "RestartCount": 1,
        "State": {"Status": "running", "ExitCode": 0, "StartedAt": "2026-12-13T22:05:26Z",
                  "Health": {"Status": "healthy", "FailingStreak": 0,
                             "Log": [{"ExitCode": 0, "Output": format!("ok token={}", ["eyJhbGciOiJIUzI1NiJ9", "eyJzdWIiOiJ4In0", "c2lnbmF0dXJlLWludmVudGVk"].join("."))}]}},
        "Config": {"Image": "docker.io/library/nginx:alpine",
                   "Env": ["DB_PASSWORD=invented-pass", "TZ=Europe/London", "SITE_NAME=Demo",
                           "DATABASE_URL=postgres://app:invented@db:5432/x"],
                   "Cmd": ["nginx", "--token", "abc"],
                   "Labels": labels},
        "HostConfig": {"RestartPolicy": {"Name": "unless-stopped"}, "NetworkMode": "studynet",
                       "Memory": 268435456, "NanoCpus": 500000000, "PidsLimit": 0},
        "Mounts": [{"Type": "bind", "Source": "/srv/web", "Destination": "/usr/share/nginx/html",
                    "Mode": "Z", "RW": true},
                   {"Type": "volume", "Name": "cache-data", "Source": "/var/lib/x", "Destination": "/data",
                    "Mode": "", "RW": false}],
        "NetworkSettings": {"Ports": {"8096/tcp": [{"HostIp": "0.0.0.0", "HostPort": "8096"}], "53/udp": null},
                            "Networks": {"studynet": {"IPAddress": "192.0.2.5", "Aliases": ["web"]}}}
    }))
    .unwrap()
}

fn allowed(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn inspect_needs_its_word_and_respects_deny() {
    let plain = target("web", "nginx", &[]);
    assert_eq!(
        inspect_refusal(&plain, &allowed(&["logs"])).as_deref(),
        Some("this machine doesn't allow \"inspect\"")
    );
    let denied = target("web", "nginx", &[("ghostship.deny", "inspect,stop")]);
    assert!(inspect_refusal(&denied, &allowed(&["inspect"])).is_some());
    assert_eq!(inspect_refusal(&plain, &allowed(&["inspect"])), None);
}

#[test]
fn values_are_hidden_and_counted() {
    let details = details_from(
        &found(serde_json::json!({})),
        &target("web", "nginx", &[]),
        "",
        &[],
        None,
    );
    let value = |name: &str| {
        details
            .env
            .iter()
            .find(|e| e.name == name)
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(value("DB_PASSWORD"), None);
    assert_eq!(value("TZ").as_deref(), Some("Europe/London"));
    assert_eq!(
        value("DATABASE_URL").as_deref(),
        Some("postgres://app:hidden@db:5432/x")
    );
    assert_eq!(details.hidden, 1);
    assert_eq!(details.command, ["nginx", "--token", "hidden"]);
    let output = details.health.clone().unwrap().last_output.unwrap();
    assert_eq!(
        output, "hidden",
        "a health output carrying a token is hidden"
    );
    let json = serde_json::to_string(&details).unwrap();
    assert!(!json.contains("invented-pass") && !json.contains("invented@"));
}

#[test]
fn protected_container_env_is_withheld() {
    let caddy = target("caddy", "caddy:2", &[]);
    let details = details_from(&found(serde_json::json!({"a": "b"})), &caddy, "", &[], None);
    assert!(details.env.is_empty() && details.labels.is_empty());
    let opted_in = target("caddy", "caddy:2", &[("ghostship.allow", "inspect")]);
    let details = details_from(&found(serde_json::json!({})), &opted_in, "", &[], None);
    assert!(!details.env.is_empty());
    assert!(
        details
            .env
            .iter()
            .any(|e| e.name == "DB_PASSWORD" && e.value.is_none())
    );
}

#[test]
fn hide_env_label_hides_more() {
    let labelled = target("web", "nginx", &[("ghostship.hide-env", "SITE_NAME")]);
    let details = details_from(&found(serde_json::json!({})), &labelled, "", &[], None);
    assert!(
        details
            .env
            .iter()
            .any(|e| e.name == "SITE_NAME" && e.value.is_none())
    );
    assert_eq!(details.hidden, 2);
}

#[test]
fn details_carry_ports_mounts_and_restart_policy() {
    let digests = ["docker.io/library/nginx@sha256:1ee6c31b".to_owned()];
    let details = details_from(
        &found(serde_json::json!({"io.containers.autoupdate": "registry"})),
        &target("web", "nginx", &[("io.containers.autoupdate", "registry")]),
        "",
        &digests,
        Some("web.service".into()),
    );
    assert_eq!(details.id, "0123456789ab");
    assert_eq!(details.image_id, "aaaabbbbcccc");
    assert_eq!(details.image_digest.as_deref(), Some("sha256:1ee6c31b"));
    assert_eq!(details.restart_policy, "unless-stopped");
    assert_eq!(details.restart_count, 1);
    assert_eq!(
        (details.memory_limit, details.nano_cpus, details.pids_limit),
        (268_435_456, 500_000_000, None)
    );
    let published = details
        .ports
        .iter()
        .find(|p| p.container_port == 8096)
        .unwrap();
    assert_eq!(
        (published.host_ip.as_str(), published.host_port),
        ("0.0.0.0", Some(8096))
    );
    let unpublished = details
        .ports
        .iter()
        .find(|p| p.container_port == 53)
        .unwrap();
    assert_eq!(
        (unpublished.protocol.as_str(), unpublished.host_port),
        ("udp", None)
    );
    assert_eq!(details.mounts[0].mode, "Z");
    assert_eq!(details.mounts[1].mount.source, "cache-data");
    assert!(details.mounts[1].mount.read_only);
    assert_eq!(
        details.networks[0].network.ipv4.as_deref(),
        Some("192.0.2.5")
    );
    assert_eq!(details.networks[0].aliases, ["web"]);
    assert_eq!(details.quadlet_unit.as_deref(), Some("web.service"));
    assert_eq!(details.auto_update.as_deref(), Some("registry"));
    let local = details_from(
        &found(serde_json::json!({})),
        &target("web", "nginx", &[]),
        "",
        &[],
        None,
    );
    assert_eq!(
        local.image_digest, None,
        "a locally built image has no repo digest"
    );
}

#[test]
fn a_stopped_container_lists_what_it_is_set_to_publish() {
    let listed = |live: serde_json::Value| {
        let found: ContainerInspectResponse = serde_json::from_value(serde_json::json!({
            "HostConfig": {"PortBindings": {"80/tcp": [{"HostIp": "127.0.0.1", "HostPort": "8081"}]}},
            "NetworkSettings": {"Ports": live},
        }))
        .unwrap();
        ports(&found)
            .into_iter()
            .map(|line| format!("{}|{:?}", line.host_ip, line.host_port))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(serde_json::json!({})), ["127.0.0.1|Some(8081)"]);
    // A running one: what it really publishes.
    let live = serde_json::json!({"80/tcp": [{"HostIp": "127.0.0.1", "HostPort": "32768"}]});
    assert_eq!(listed(live), ["127.0.0.1|Some(32768)"]);
}

#[test]
fn a_port_without_a_fixed_number_is_listed_with_0() {
    let listed = |found: serde_json::Value| {
        let found: ContainerInspectResponse = serde_json::from_value(found).unwrap();
        ports(&found)
            .into_iter()
            .map(|line| {
                format!(
                    "{} {}|{:?}",
                    line.container_port, line.host_ip, line.host_port
                )
            })
            .collect::<Vec<_>>()
    };
    // Stopped: a random number and a range are both 0.
    let set = serde_json::json!({
        "HostConfig": {"PortBindings": {
            "80/tcp": [{"HostIp": "127.0.0.1", "HostPort": ""}],
            "81/tcp": [{"HostIp": "", "HostPort": "8000-8010"}],
            "82/tcp": [],
        }},
        "NetworkSettings": {"Ports": {}},
    });
    assert_eq!(
        listed(set),
        ["80 127.0.0.1|Some(0)", "81 |Some(0)", "82 |Some(0)"]
    );
    // Set to publish everything exposed.
    let every = serde_json::json!({
        "Config": {"ExposedPorts": {"80/tcp": {}}},
        "HostConfig": {"PortBindings": {}, "PublishAllPorts": true},
        "NetworkSettings": {"Ports": {}},
    });
    assert_eq!(listed(every), ["80 |Some(0)"]);
    // Exposed and not published stays that way.
    let exposed = serde_json::json!({
        "Config": {"ExposedPorts": {"80/tcp": {}}},
        "HostConfig": {"PortBindings": {}},
        "NetworkSettings": {"Ports": {}},
    });
    assert_eq!(listed(exposed), Vec::<String>::new());
}

#[test]
fn a_container_on_the_hosts_network_publishes_nothing() {
    let found: ContainerInspectResponse = serde_json::from_value(serde_json::json!({
        "Config": {"ExposedPorts": {"80/tcp": {}}},
        "HostConfig": {
            "NetworkMode": "host",
            "PortBindings": {"80/tcp": [{"HostIp": "", "HostPort": "8080"}]},
            "PublishAllPorts": true,
        },
        "NetworkSettings": {"Ports": {}},
    }))
    .unwrap();
    assert!(ports(&found).is_empty());
}

#[test]
fn what_has_to_be_typed_again_is_named() {
    let target = target("web", "nginx", &[]);
    let found = found(serde_json::json!({}));
    let names = retype(&found, &ImageSets::default(), &target, "");
    assert_eq!(names, ["env:DATABASE_URL", "env:DB_PASSWORD", "command"]);
    // What the image sets by itself is nobody's secret.
    let image = ImageSets {
        env: vec!["DB_PASSWORD=invented-pass".into()],
        words: vec![vec!["nginx".into(), "--token".into(), "abc".into()]],
        ..ImageSets::default()
    };
    assert_eq!(retype(&found, &image, &target, ""), ["env:DATABASE_URL"]);
}
