#![allow(clippy::unwrap_used)]
use super::*;
use ghostship_proto::create::{Bind, ContainerSpec, EnvSetting, Removed};
use ghostship_proto::podman::PodPort;
use serde_json::json;

fn old() -> ContainerInspectResponse {
    serde_json::from_value(json!({
        "Config": {
            "Image": "example.com/app:1",
            "Cmd": ["serve"],
            "Env": ["A=1", "TOKEN=abc", "B=2 "],
            "Labels": {"keep": "me", "other": "too"},
            "Hostname": "web",
            "ExposedPorts": {"80/tcp": {}, "81/tcp": {}}
        },
        "HostConfig": {
            "Binds": ["/srv/a:/a:ro,z"],
            "Memory": 64,
            "MemorySwap": 128,
            "PidsLimit": 50,
            "Sysctls": {"net.core.somaxconn": "128"},
            "CapDrop": ["ALL"],
            "PortBindings": {
                "80/tcp": [{"HostIp": "127.0.0.1", "HostPort": "8080"}],
                "81/tcp": [{"HostIp": "", "HostPort": ""}]
            }
        },
        "Mounts": [
            {"Type": "bind", "Source": "/srv/a", "Destination": "/a"},
            {"Type": "volume", "Name": "data", "Destination": "/data"}
        ]
    }))
    .unwrap()
}

fn laid(
    spec: &ContainerSpec,
    removed: &Removed,
    changed: &[&str],
) -> Result<ContainerInspectResponse, String> {
    let mut old = old();
    let changed: Vec<String> = changed.iter().map(|c| (*c).to_string()).collect();
    patch(&mut old, spec, removed, &changed, false)?;
    Ok(old)
}

fn set(name: &str, value: &str) -> EnvSetting {
    EnvSetting {
        name: name.into(),
        value: Some(value.into()),
    }
}

fn port(ip: &str, host: u16, container: u16) -> PodPort {
    PodPort {
        host_ip: Some(ip.into()),
        host_port: host,
        container_port: container,
        protocol: "tcp".into(),
    }
}

fn folder(source: &str, target: &str) -> Bind {
    Bind {
        source: source.into(),
        target: target.into(),
        read_only: false,
    }
}

#[test]
fn only_what_is_named_as_changed_is_laid_over() {
    let spec = ContainerSpec {
        image: "example.com/app:2".into(),
        hostname: "other".into(),
        ..ContainerSpec::default()
    };
    let new = laid(&spec, &Removed::default(), &["image"]).unwrap();
    let config = new.config.unwrap();
    assert_eq!(config.image.as_deref(), Some("example.com/app:2"));
    assert_eq!(config.hostname.as_deref(), Some("web"));
    let host = new.host_config.unwrap();
    assert_eq!(host.pids_limit, Some(50));
    assert!(host.sysctls.is_some());
    assert_eq!(host.cap_drop.unwrap(), ["ALL"]);
}

#[test]
fn a_setting_it_does_not_know_is_refused() {
    let why = laid(&ContainerSpec::default(), &Removed::default(), &["sysctls"]).unwrap_err();
    assert!(why.contains("sysctls"), "{why}");
}

#[test]
fn a_variable_not_sent_stays_as_it_is() {
    let spec = ContainerSpec {
        env: vec![set("A", "9"), set("C", "3")],
        ..ContainerSpec::default()
    };
    let removed = Removed {
        env: vec!["TOKEN".into()],
        ..Removed::default()
    };
    let new = laid(&spec, &removed, &["env"]).unwrap();
    assert_eq!(new.config.unwrap().env.unwrap(), ["A=9", "B=2 ", "C=3"]);
}

#[test]
fn what_cannot_be_found_or_was_sent_twice_is_refused() {
    let gone = Removed {
        env: vec!["NOPE".into()],
        labels: vec!["nope".into()],
        ..Removed::default()
    };
    for field in ["env", "labels"] {
        assert!(laid(&ContainerSpec::default(), &gone, &[field]).is_err());
    }
    let twice = ContainerSpec {
        env: vec![set("A", "1"), set("A", "2")],
        ..ContainerSpec::default()
    };
    let why = laid(&twice, &Removed::default(), &["env"]).unwrap_err();
    assert!(why.contains("twice"), "{why}");
}

#[test]
fn the_word_shown_for_a_hidden_part_is_not_saved() {
    let spec = ContainerSpec {
        env: vec![set("DB", "postgres://u:hidden@db.example/x")],
        ..ContainerSpec::default()
    };
    let why = laid(&spec, &Removed::default(), &["env"]).unwrap_err();
    assert!(why.contains("type that value in"), "{why}");
    // A word that merely holds it is the person's own.
    let spec = ContainerSpec {
        command: vec!["serve".into(), "--show-hidden".into()],
        ..ContainerSpec::default()
    };
    let new = laid(&spec, &Removed::default(), &["command"]).unwrap();
    assert_eq!(new.config.unwrap().cmd.unwrap(), ["serve", "--show-hidden"]);
}

#[test]
fn a_label_taken_away_goes_alone() {
    let spec = ContainerSpec {
        labels: vec![("mine".into(), "yes".into())],
        ..ContainerSpec::default()
    };
    let removed = Removed {
        labels: vec!["other".into()],
        ..Removed::default()
    };
    let new = laid(&spec, &removed, &["labels"]).unwrap();
    let mut labels: Vec<String> = new.config.unwrap().labels.unwrap().into_keys().collect();
    labels.sort();
    assert_eq!(labels, ["keep", "mine"]);
}

#[test]
fn a_port_not_sent_keeps_its_own_setting() {
    let spec = ContainerSpec {
        ports: vec![port("", 9090, 90)],
        ..ContainerSpec::default()
    };
    // The number the engine chose is what the page showed.
    let removed = Removed {
        ports: vec![port("", 32768, 81)],
        ..Removed::default()
    };
    let new = laid(&spec, &removed, &["ports"]).unwrap();
    let ports = new.host_config.unwrap().port_bindings.unwrap();
    let mut keys: Vec<&String> = ports.keys().collect();
    keys.sort();
    assert_eq!(keys, ["80/tcp", "90/tcp"]);
    assert_eq!(
        ports["80/tcp"].as_ref().unwrap()[0].host_ip.as_deref(),
        Some("127.0.0.1")
    );
    // Another address or number isn't the line that was taken away.
    let other = Removed {
        ports: vec![port("", 8080, 80)],
        ..Removed::default()
    };
    assert!(laid(&ContainerSpec::default(), &other, &["ports"]).is_err());
}

#[test]
fn a_folder_not_sent_keeps_the_engines_words() {
    let spec = ContainerSpec {
        binds: vec![folder("/srv/b", "/b")],
        ..ContainerSpec::default()
    };
    let removed = Removed {
        binds: vec![folder("data", "/data")],
        ..Removed::default()
    };
    let new = laid(&spec, &removed, &["binds"]).unwrap();
    assert_eq!(
        new.host_config.unwrap().binds.unwrap(),
        ["/srv/a:/a:ro,z", "/srv/b:/b"]
    );
    assert_eq!(new.mounts.unwrap().len(), 1);
    // A second folder at the same place is refused.
    let taken = ContainerSpec {
        binds: vec![folder("/srv/c", "/a")],
        ..ContainerSpec::default()
    };
    assert!(laid(&taken, &Removed::default(), &["binds"]).is_err());
}

#[test]
fn swap_follows_memory_or_is_said() {
    let memory = |limit| ContainerSpec {
        memory: limit,
        ..ContainerSpec::default()
    };
    // Twice the memory is the engine's own: left to it.
    let new = laid(&memory(256), &Removed::default(), &["memory"]).unwrap();
    assert_eq!(new.host_config.unwrap().memory_swap, None);
    let mut had = old();
    had.host_config.get_or_insert_default().memory_swap = Some(100);
    let changed = vec!["memory".to_string()];
    let why = patch(&mut had, &memory(512), &Removed::default(), &changed, false);
    assert!(why.unwrap_err().contains("swap"));
}

#[test]
fn a_variable_that_is_there_twice_becomes_one() {
    let mut had = old();
    had.config.get_or_insert_default().env = Some(vec!["A=1".into(), "B=2".into(), "A=3".into()]);
    let spec = ContainerSpec {
        env: vec![set("A", "9")],
        ..ContainerSpec::default()
    };
    let changed = vec!["env".to_string()];
    patch(&mut had, &spec, &Removed::default(), &changed, false).unwrap();
    assert_eq!(had.config.unwrap().env.unwrap(), ["A=9", "B=2"]);
}

#[test]
fn the_port_with_the_number_goes_before_one_without() {
    let mut had = old();
    let bindings = serde_json::from_value(json!({
        "80/tcp": [{"HostIp": "", "HostPort": ""}, {"HostIp": "", "HostPort": "8080"}]
    }))
    .unwrap();
    had.host_config.get_or_insert_default().port_bindings = Some(bindings);
    let removed = Removed {
        ports: vec![port("", 8080, 80)],
        ..Removed::default()
    };
    let changed = vec!["ports".to_string()];
    patch(
        &mut had,
        &ContainerSpec::default(),
        &removed,
        &changed,
        false,
    )
    .unwrap();
    let left = had.host_config.unwrap().port_bindings.unwrap();
    let left = left["80/tcp"].as_ref().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].host_port.as_deref(), Some(""));
}

#[test]
fn read_only_taken_off_keeps_the_folders_other_options() {
    let mut had = old();
    had.host_config.get_or_insert_default().binds = Some(vec!["/srv/a:/a:z,ro,rslave".into()]);
    let spec = ContainerSpec {
        binds: vec![folder("/srv/a", "/a")],
        ..ContainerSpec::default()
    };
    let removed = Removed {
        binds: vec![Bind {
            read_only: true,
            ..folder("/srv/a", "/a")
        }],
        ..Removed::default()
    };
    let changed = vec!["binds".to_string()];
    patch(&mut had, &spec, &removed, &changed, false).unwrap();
    assert_eq!(
        had.host_config.unwrap().binds.unwrap(),
        ["/srv/a:/a:z,rslave"]
    );
}

#[test]
fn a_masked_address_with_another_part_changed_is_not_saved() {
    let spec = ContainerSpec {
        env: vec![set("HOOK", "https://new.example/x?token=…")],
        ..ContainerSpec::default()
    };
    let why = laid(&spec, &Removed::default(), &["env"]).unwrap_err();
    assert!(why.contains("type that value in"), "{why}");
}

#[test]
fn a_second_folder_for_a_turned_place_is_not_dropped_without_a_word() {
    let mut had = old();
    let spec = ContainerSpec {
        binds: vec![folder("/srv/a", "/a"), folder("/srv/other", "/a")],
        ..ContainerSpec::default()
    };
    let removed = Removed {
        binds: vec![Bind {
            read_only: true,
            ..folder("/srv/a", "/a")
        }],
        ..Removed::default()
    };
    let changed = vec!["binds".to_string()];
    let why = patch(&mut had, &spec, &removed, &changed, false).unwrap_err();
    assert!(why.contains("already a folder"), "{why}");
}

#[test]
fn a_command_pasted_as_the_page_showed_it_is_refused() {
    let long = "x".repeat(400);
    let command = |typed: &[&str]| {
        let mut had = old();
        had.config.get_or_insert_default().cmd = Some(
            ["app", "--api-key=abc", "--password", "s3", &long]
                .map(String::from)
                .to_vec(),
        );
        let spec = ContainerSpec {
            command: typed.iter().map(|word| (*word).to_string()).collect(),
            ..ContainerSpec::default()
        };
        let changed = vec!["command".to_string()];
        patch(&mut had, &spec, &Removed::default(), &changed, false)
    };
    let cut = "x".repeat(300);
    for typed in [
        &["app", "--api-key=hidden"][..],
        &["app", "--password", "hidden"],
        &["app", &cut],
    ] {
        let why = command(typed).unwrap_err();
        assert!(why.contains("type that part in"), "{why}");
    }
    assert!(command(&["app", "--api-key=new", "--password", "other"]).is_ok());
    // Guessing right is answered like any other word.
    assert!(command(&["app", "--api-key=abc"]).is_ok());
}

#[test]
fn a_mac_address_goes_along_with_its_network_running_or_stopped() {
    // As Docker 28 says it after an update asked for the address.
    let said = |mode: &str, listed: &str| {
        serde_json::json!({
            "Config": {"MacAddress": "02:42:ac:11:00:02"},
            "HostConfig": {"NetworkMode": mode},
            "NetworkSettings": {"Networks": {"bridge": {"MacAddress": listed}}}
        })
    };
    let running = said("default", "02:42:AC:11:00:02");
    assert!(mac_goes_along(&running, "1.51"));
    assert_eq!(mac_for_network(&running, "1.51"), None);
    assert!(!mac_goes_along(&running, "1.43"));
    for mode in ["default", "bridge"] {
        let stopped = said(mode, "");
        assert!(mac_goes_along(&stopped, "1.51"), "{mode}");
        assert_eq!(
            mac_for_network(&stopped, "1.51"),
            Some(("bridge".to_string(), "02:42:ac:11:00:02".to_string()))
        );
        assert!(!mac_goes_along(&stopped, "1.43"));
    }
    // No network to put it on, or another address there: it would be lost.
    assert!(!mac_goes_along(&said("host", ""), "1.51"));
    assert!(!mac_goes_along(
        &said("default", "02:42:ac:11:00:09"),
        "1.51"
    ));
}

#[test]
fn before_docker_25_a_mac_address_of_its_own_would_be_lost() {
    let said = |config: Value| {
        serde_json::json!({
            "Config": config,
            "HostConfig": {"NetworkMode": "default"},
            "NetworkSettings": {"Networks": {"bridge": {"MacAddress": "02:42:ac:11:00:02"}}}
        })
    };
    let own = said(serde_json::json!({"MacAddress": "02:42:ac:11:00:02"}));
    assert!(mac_would_be_lost(&own, "1.43"));
    assert!(!mac_would_be_lost(&own, "1.51"));
    // Nobody gave it one.
    assert!(!mac_would_be_lost(&said(serde_json::json!({})), "1.43"));
}

/// A Docker of API 1.52 with a stopped container that has its own MAC address;
/// `older`: whether it still answers API 1.44.
fn docker_with_a_stopped_address(data: &std::path::Path, older: bool) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let socket = data.join(if older { "docker.sock" } else { "newer.sock" });
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = vec![0; 4096];
            let read = stream.read(&mut request).await.unwrap_or(0);
            let text = String::from_utf8_lossy(&request[..read]);
            let line = text.lines().next().unwrap_or_default().to_string();
            let said = |own: &str| {
                format!(
                    r#"{{"Config":{{{own}}},"HostConfig":{{"NetworkMode":"bridge"}},"NetworkSettings":{{"Networks":{{"bridge":{{"MacAddress":""}}}}}}}}"#
                )
            };
            let (status, body) = if line.contains("/version") {
                ("200 OK", r#"{"ApiVersion":"1.52"}"#.to_string())
            } else if line.contains("/v1.44/") {
                match older {
                    true => ("200 OK", said(r#""MacAddress":"02:42:ac:11:00:72""#)),
                    false => ("400 Bad Request", r#"{"message":"too old"}"#.to_string()),
                }
            } else {
                ("200 OK", said(""))
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                 connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    socket.to_str().unwrap().to_string()
}

#[tokio::test]
async fn a_stopped_containers_address_is_asked_for_in_the_words_that_say_it() {
    let data = tempfile::tempdir().unwrap();
    let socket = docker_with_a_stopped_address(data.path(), true);
    assert_eq!(
        stopped_mac(&socket, "abc").await.unwrap(),
        Some(("bridge".to_string(), "02:42:ac:11:00:72".to_string()))
    );
    assert!(!mac_lost(&socket, "abc").await.unwrap());
    // Refused: asked plainly, and nothing fails over it.
    let socket = docker_with_a_stopped_address(data.path(), false);
    assert_eq!(stopped_mac(&socket, "abc").await.unwrap(), None);
    assert!(!mac_lost(&socket, "abc").await.unwrap());
}
