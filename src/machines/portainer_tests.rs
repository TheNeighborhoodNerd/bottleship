#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

fn a_host(podman: bool) -> Host {
    Host {
        id: 3,
        name: "nas".into(),
        own_name: "nas-1".into(),
        podman,
        own_user: false,
        selinux: false,
        running: Some(11),
        state: HostState::Ready,
    }
}

#[test]
fn each_disk_is_found_once() {
    let mounts = "\
/dev/sda2 / ext4 rw,relatime 0 0
proc /proc proc rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/sda1 /boot/efi vfat rw 0 0
/dev/sda3 /boot ext4 rw 0 0
/dev/sda2 /var/lib/docker/overlay2 ext4 rw 0 0
overlay /var/lib/docker/overlay2/a/merged overlay rw 0 0
/dev/sdc1 /srv/deep/media xfs rw 0 0
/dev/sdc1 /mnt/media xfs rw 0 0
tank /tank zfs rw 0 0
tank/photos /tank/photos zfs rw 0 0
/dev/sdd1 /mnt/my\\040disk ext4 rw 0 0
/dev/sde1 /media/media btrfs rw 0 0
nas:/share /mnt/share nfs4 rw 0 0
/dev/sdf1 /srv/system ext4 rw 0 0
";
    let found = disks(mounts);
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(name, folder)| (name.as_str(), folder.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("system", "/"),
            ("tank", "/tank"),
            ("media", "/media/media"),
            ("media-2", "/mnt/media"),
            ("my-disk", "/mnt/my disk"),
            ("system-2", "/srv/system"),
        ]
    );
}

#[test]
fn the_helpers_answer_is_read() {
    let look = parse_look("/dev/sda2 / ext4 rw 0 0\n===\n998\n===\non\n").unwrap();
    assert_eq!(look.socket_group, 998);
    assert!(look.restarts);
    assert_eq!(look.disks, [("system".to_string(), "/".to_string())]);
    assert!(look.there.is_empty());
    let look = parse_look(
        "/dev/sda2 / ext4 rw 0 0\n===\n998\n===\n===\n/var/log/journal 999\n/etc/shadow 0\n===\netc/os-release\netc/passwd\netc/shadow\n",
    )
    .unwrap();
    assert_eq!(look.there, [("/var/log/journal", 999)]);
    assert_eq!(look.system, ["etc/os-release", "etc/passwd"]);
    assert!(
        !parse_look("/dev/sda2 / ext4 rw\n===\n0\n===\n")
            .unwrap()
            .restarts
    );
    // No socket there: `stat` printed an error in place of a number.
    assert!(parse_look("/dev/sda2 / ext4 rw\n===\nstat: can't stat\n===\n").is_none());
    assert!(parse_look("").is_none());
}

#[test]
fn a_containers_output_is_unwrapped() {
    let mut framed = vec![1, 0, 0, 0, 0, 0, 0, 200];
    framed.extend(std::iter::repeat_n(b'a', 200));
    framed.extend([2, 0, 0, 0, 0, 0, 0, 3]);
    framed.extend(b"end");
    assert_eq!(
        unframed(&framed),
        ["a".repeat(200).as_str(), "end"].concat()
    );
    assert_eq!(
        unframed(b"plain words, no frames"),
        "plain words, no frames"
    );
    // Cut off in the middle: what is there, no panic.
    assert_eq!(unframed(&[1, 0, 0, 0, 0, 0, 0, 9, b'x']), "x");
}

#[test]
fn ghostship_is_started_locked_down() {
    let look = Look {
        disks: vec![
            ("system".into(), "/".into()),
            ("tank".into(), "/mnt/tank".into()),
        ],
        socket_group: 998,
        restarts: true,
        there: vec![
            ("/var/log/journal", 999),
            ("/srv/suricata/log", 998),
            (BUS, 0),
        ],
        system: SYSTEM_FILES.to_vec(),
    };
    let docker = ghostship(
        &a_host(false),
        &look,
        "image:1",
        "http://192.168.7.10:8585",
        "CODE",
        "stats",
    );
    let settings = &docker["HostConfig"];
    assert_eq!(settings["CapDrop"], json!(["ALL"]));
    assert_eq!(settings["ReadonlyRootfs"], json!(true));
    // With the bus, AppArmor's limit is off (#683); Podman's below has neither.
    assert_eq!(
        settings["SecurityOpt"],
        json!(["no-new-privileges:true", "apparmor=unconfined"])
    );
    // What only looks (#628): only what this host has, each group once.
    assert_eq!(settings["GroupAdd"], json!(["998", "999"]));
    // Never the host's own network, nor the bus where Ghostship is root.
    assert!(settings.get("NetworkMode").is_none());
    assert_eq!(
        settings["Binds"],
        json!([
            "/srv/suricata/log:/suricata:ro",
            "/var/log/journal:/journal:ro",
            "/run/dbus/system_bus_socket:/run/dbus/system_bus_socket",
            "/var/run/docker.sock:/var/run/docker.sock",
            "ghostship-data:/data"
        ])
    );
    let env = docker["Env"].to_string();
    assert!(!env.contains("GHOSTSHIP_SUBNET") && env.contains("SURICATA_EVE"));
    assert!(env.contains("GHOSTSHIP_NAME=nas-1"), "{env}");
    assert!(settings.get("Privileged").is_none());
    assert!(docker.get("User").is_none());
    let docker_mounts = settings["Mounts"].as_array().unwrap();
    assert_eq!(
        docker_mounts[3]["BindOptions"],
        json!({ "NonRecursive": true })
    );
    let mut host = a_host(true);
    host.selinux = true;
    let podman = ghostship(&host, &look, "image:1", "http://b:8585", "CODE", "stats");
    assert!(podman["HostConfig"].get("NetworkMode").is_none());
    let binds = podman["HostConfig"]["Binds"].to_string();
    assert!(
        binds.contains("/journal:ro") && !binds.contains("bus"),
        "{binds}"
    );
    assert_eq!(podman["User"], json!("0:0"));
    assert_eq!(podman["HostConfig"]["CapDrop"], json!(["ALL"]));
    assert_eq!(
        podman["HostConfig"]["SecurityOpt"],
        json!(["no-new-privileges:true", "label=disable"])
    );
    assert_eq!(
        podman["HostConfig"]["RestartPolicy"]["Name"],
        json!("always")
    );
    assert!(
        podman["Env"]
            .as_array()
            .unwrap()
            .contains(&json!("GHOSTSHIP_SOCKET=/run/podman/podman.sock"))
    );
    assert!(
        podman["Env"]
            .as_array()
            .unwrap()
            .contains(&json!("GHOSTSHIP_NAME=nas-1"))
    );
    // The same mounts as in the quadlet files.
    let mounts = podman["HostConfig"]["Mounts"].as_array().unwrap();
    let from: Vec<&str> = mounts
        .iter()
        .map(|mount| mount["Source"].as_str().unwrap())
        .collect();
    assert_eq!(
        from,
        [
            "/etc/machine-id",
            "/etc/os-release",
            "/etc/passwd",
            "/mnt/tank"
        ]
    );
    for (mount, docker) in mounts.iter().zip(docker_mounts) {
        assert_eq!(mount["ReadOnly"], json!(true));
        assert_eq!(docker["ReadOnly"], json!(true));
        assert_eq!(mount["Source"], docker["Source"]);
        assert_eq!(mount["Target"], docker["Target"]);
    }
    assert_eq!(mounts[0]["Target"], json!("/disks/system/etc/machine-id"));
    assert_eq!(
        mounts[3]["BindOptions"],
        json!({ "NonRecursive": true, "Propagation": "private" })
    );
}

#[test]
fn portainers_local_host_gets_its_own_name() {
    assert_eq!(name_for("local", "media-server"), "media-server");
    assert_eq!(name_for("nas", "other"), "nas");
    assert_eq!(name_for("local", ""), "local");
    assert_eq!(name_for(&"x".repeat(90), "").len(), 60);
}

/// A stand-in Portainer that knows one token, and four hosts.
async fn stand_in() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buffer = vec![0; 8192];
                let read = tcp.read(&mut buffer).await.unwrap_or(0);
                let asked = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = asked.split(' ').nth(1).unwrap_or_default();
                let (status, body) = if !asked.contains("good-token") {
                    (
                        401,
                        r#"{"message":"A valid authorization token is missing"}"#,
                    )
                } else {
                    match path {
                        "/api/endpoints" => (
                            200,
                            r#"[{"Id":1,"Name":"local","Type":1},{"Id":2,"Name":"office","Type":2,"ContainerEngine":"podman"},
                                {"Id":3,"Name":"garage","Type":2},{"Id":4,"Name":"cluster","Type":5},{"Id":5,"Name":"mine","Type":2}]"#,
                        ),
                        "/api/endpoints/1/docker/info" => (
                            200,
                            r#"{"Name":"media-server","ContainersRunning":24,"OSType":"linux","SecurityOptions":["name=seccomp"]}"#,
                        ),
                        "/api/endpoints/2/docker/info" => (
                            200,
                            r#"{"Name":"office","ContainersRunning":6,"OSType":"linux"}"#,
                        ),
                        "/api/endpoints/5/docker/info" => (
                            200,
                            r#"{"Name":"mine","ContainersRunning":2,"OSType":"linux","SecurityOptions":["name=rootless"]}"#,
                        ),
                        "/api/endpoints/2/docker/containers/ghostship/json" => {
                            (200, r#"{"Id":"abc"}"#)
                        }
                        _ => (404, r#"{"message":"not there"}"#),
                    }
                };
                let _ = tcp
                    .write_all(
                        format!(
                            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[tokio::test]
async fn hosts_are_found_with_what_can_be_added() {
    let folder = tempfile::tempdir().unwrap();
    let config = crate::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = crate::db::open(&config).await.unwrap();
    let address = stand_in().await;
    let someone = AccountId::new(9001);

    let refused = find(&db, someone, &address, "wrong").await;
    assert_eq!(refused, Err(words::TOKEN_REFUSED.to_string()));

    let id = find(&db, someone, &address, "good-token").await.unwrap();
    let Some(Shown::Choose(hosts)) = shown(&id, someone) else {
        panic!("no hosts to choose from")
    };
    let said: Vec<(&str, bool, HostState)> = hosts
        .iter()
        .map(|host| (host.name.as_str(), host.podman, host.state))
        .collect();
    assert_eq!(
        said,
        [
            ("media-server", false, HostState::Ready),
            ("office", true, HostState::HasGhostship),
            ("garage", false, HostState::NotReached),
            ("mine", false, HostState::OwnUser),
        ]
    );
    // Nobody else's to see, and gone once told to forget it.
    assert_eq!(shown(&id, AccountId::new(9002)), None);
    forget(&id, AccountId::new(9002));
    assert!(shown(&id, someone).is_some());
    forget(&id, someone);
    assert_eq!(shown(&id, someone), None);
}
