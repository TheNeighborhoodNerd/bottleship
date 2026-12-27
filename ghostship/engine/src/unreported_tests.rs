#![allow(clippy::unwrap_used)]
use super::*;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

const IMAGE: &str = "docker.io/library/alpine:3";

fn read(line: &str) -> Result<Unreported, String> {
    Unreported::from_command(&words(line), &[IMAGE])
}

#[test]
fn the_options_are_read_in_both_forms() {
    let found = read(
        "podman run -dit --name web -p8080:80 -e A=1 --device /dev/dri --device=/dev/null:/dev/card:r \
         --sysctl net.core.somaxconn=512 --sysctl=net.ipv4.ip_unprivileged_port_start=90 \
         --log-driver k8s-file --log-opt max-size=1m --cap-add chown,NET_ADMIN --ulimit nofile=512:1024 \
         alpine:3 sleep 9",
    )
    .unwrap();
    assert_eq!(
        found.devices,
        [
            Device {
                host: "/dev/dri".into(),
                container: "/dev/dri".into(),
                mode: "rwm".into()
            },
            Device {
                host: "/dev/null".into(),
                container: "/dev/card".into(),
                mode: "r".into()
            },
        ]
    );
    assert_eq!(found.sysctls["net.core.somaxconn"], "512");
    assert_eq!(found.sysctls["net.ipv4.ip_unprivileged_port_start"], "90");
    assert_eq!(found.log_driver, "k8s-file");
    assert_eq!(found.log_options["max-size"], "1m");
    assert_eq!(
        found.cap_add.iter().collect::<Vec<_>>(),
        ["CAP_CHOWN", "CAP_NET_ADMIN"]
    );
    assert_eq!(found.ulimits["nofile"], (512, 1024));
}

#[test]
fn the_containers_own_arguments_are_not_options() {
    let found =
        read("podman --log-level=debug run alpine:3 tool --device /dev/sda --ip 1").unwrap();
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn an_option_that_is_not_known_to_be_kept_is_refused_by_name() {
    for (line, option) in [
        ("podman run --uidmap 0:1:2 alpine:3", "--uidmap"),
        (
            "podman run --cgroup-parent=x.slice alpine:3",
            "--cgroup-parent",
        ),
        ("podman run --rootfs /srv/root alpine:3", "--rootfs"),
        ("podman run --systemd=always alpine:3", "--systemd"),
        ("podman run --sdnotify healthy alpine:3", "--sdnotify"),
        ("podman run -dx alpine:3", "-x"),
        (
            "podman run --brand-new-option alpine:3",
            "--brand-new-option",
        ),
    ] {
        let why = read(line).unwrap_err();
        assert!(why.contains(option), "{line}: {why}");
    }
    assert!(read("podman run --systemd=true --sdnotify container alpine:3").is_ok());
}

#[test]
fn a_listed_option_with_a_value_that_is_not_kept_is_refused() {
    for line in [
        "podman run --network bridge:interface_name=eth9 alpine:3",
        "podman run --os windows alpine:3",
        "podman run --arch mips alpine:3",
        "podman run --platform=linux/mips alpine:3",
        "podman run --net=slirp4netns:allow_host_loopback=true alpine:3",
        "podman run -v /srv/a:/a:O alpine:3",
        "podman run -v=/srv/a:/a:ro,idmap alpine:3",
        "podman run --mount type=image,src=alpine,dst=/a alpine:3",
        "podman run --mount=type=volume,src=a,dst=/a,subpath=b alpine:3",
        "podman run --security-opt unmask=ALL alpine:3",
        "podman run --secret token,type=env alpine:3",
        "podman run --http-proxy=false alpine:3",
        "podman run --umask 0000 alpine:3",
        "podman --runtime runsc run alpine:3",
        "podman --hooks-dir=/srv/hooks run alpine:3",
        "podman run --memory 1g --memory-swap -1 alpine:3",
        "podman run --health-interval=disable alpine:3",
        "podman run --healthcheck-interval=disable alpine:3",
        "podman run --health-interval 0s alpine:3",
        "podman run --dns=none alpine:3",
        "podman run --entrypoint [] alpine:3",
        "podman run --cgroupns=host alpine:3",
    ] {
        assert!(read(line).is_err(), "{line}");
    }
    for line in [
        "podman --log-level=debug container run --network mine --net container:db alpine:3",
        "podman run -v /srv/a:/a:ro,z -v data:/data --mount type=bind,src=/srv/b,dst=/b,ro alpine:3",
        "podman run --security-opt label=disable --security-opt=no-new-privileges alpine:3",
        "podman run --healthcheck-command true --http-proxy alpine:3",
        "podman run -v /srv/a:/a:U,Z --mount type=volume,src=b,dst=/b,U=true --mount type=bind,src=/c,dst=/c,chown=true alpine:3",
        "podman run --dns-opt ndots:2 --dns-option=timeout:1 alpine:3",
        "podman run --network=proj_default:alias=web,alias=www alpine:3",
        "podman run --memory 1g --memory-swap 2g --health-interval 30s alpine:3",
        "podman run --dns 192.0.2.1 --cgroupns=private alpine:3",
    ] {
        assert!(read(line).is_ok(), "{line}: {:?}", read(line));
    }
    // A short name the engine resolved elsewhere.
    assert!(
        Unreported::from_command(&words("podman run nginx"), &["quay.io/a/nginx:latest"]).is_ok()
    );
}

#[test]
fn what_cannot_be_told_for_certain_is_refused() {
    // Not the container's image: the line wasn't understood.
    assert!(read("podman run debian").is_err());
    // No image at all.
    assert!(read("podman run --device alpine:3").is_err());
    assert!(read("podman container clone x").is_err());
    // A device that is neither a path nor a card's name.
    assert!(read("podman run --device vendor.com/gpu alpine:3").is_err());
}

#[test]
fn a_note_is_used_only_where_there_is_no_start_command() {
    let noted = Unreported {
        sysctls: BTreeMap::from([("net.core.somaxconn".to_string(), "99".to_string())]),
        ..Unreported::default()
    };
    let mut inspect = serde_json::json!({
        "ImageName": IMAGE,
        "Config": {"User": "1000:1000"},
        "HostConfig": {"LogConfig": {"Type": "k8s-file", "Size": "1MB"}},
        "EffectiveCaps": ["CAP_CHOWN"]
    });
    let found = Unreported::of_inspect(&inspect, Some(&noted)).unwrap();
    assert_eq!(found.sysctls["net.core.somaxconn"], "99");
    assert_eq!(found.log_options["max-size"], "1mb");
    assert!(found.cap_add.contains("CAP_CHOWN"));
    inspect["Config"]["CreateCommand"] = serde_json::json!(["podman", "run", "alpine:3"]);
    let found = Unreported::of_inspect(&inspect, Some(&noted)).unwrap();
    assert!(found.sysctls.is_empty());
    // Root has its capabilities without them being asked for.
    inspect["Config"]["User"] = serde_json::json!("0");
    assert!(
        Unreported::of_inspect(&inspect, None)
            .unwrap()
            .cap_add
            .is_empty()
    );
}

#[test]
fn a_device_without_a_mode_gets_one_and_a_narrow_one_stays() {
    let mut host: HostConfig = serde_json::from_value(serde_json::json!({
        "Devices": [
            {"PathOnHost": "/dev/null", "PathInContainer": "/dev/card", "CgroupPermissions": ""},
            {"PathOnHost": "/dev/zero", "PathInContainer": "/dev/zero", "CgroupPermissions": ""}
        ]
    }))
    .unwrap();
    let known = Unreported {
        devices: vec![Device {
            host: "/dev/null".into(),
            container: "/dev/card".into(),
            mode: "r".into(),
        }],
        ..Unreported::default()
    };
    known.lay_on(&mut host);
    let modes: Vec<_> = host
        .devices
        .unwrap()
        .into_iter()
        .map(|d| d.cgroup_permissions.unwrap())
        .collect();
    assert_eq!(modes, ["r", "rwm"]);
}

#[test]
fn a_card_given_by_name_is_asked_for_by_name_again() {
    let found =
        read("podman run --device nvidia.com/gpu=0:1 --gpus all --device /dev/dri alpine:3")
            .unwrap();
    // What the engine lists includes what the cards brought along.
    let mut host: HostConfig = serde_json::from_value(serde_json::json!({
        "Devices": [
            {"PathOnHost": "/dev/nvidia0", "PathInContainer": "/dev/nvidia0"},
            {"PathOnHost": "/dev/dri/card0", "PathInContainer": "/dev/dri/card0"}
        ]
    }))
    .unwrap();
    found.lay_on(&mut host);
    let cards = host.device_requests.clone().unwrap();
    assert_eq!(cards[0].driver.as_deref(), Some("cdi"));
    assert_eq!(
        cards[0].device_ids.clone().unwrap(),
        ["nvidia.com/gpu=0:1", "nvidia.com/gpu=all"]
    );
    let paths: Vec<_> = host
        .devices
        .clone()
        .unwrap()
        .into_iter()
        .map(|d| d.path_in_container.unwrap())
        .collect();
    assert_eq!(paths, ["/dev/dri"]);
    // And noted from what was asked for, for the time after.
    assert_eq!(Unreported::set_on(Some(&host)).devices.len(), 3);
}

#[test]
fn a_fixed_address_goes_to_its_network() {
    use bollard::models::{ContainerCreateBody, EndpointSettings, NetworkingConfig};
    let found = read(
        "podman run --network web --ip 10.9.0.5 --ip6=fd00::5 --mac-address 02:00:00:00:00:05 alpine:3",
    )
    .unwrap();
    assert_eq!(found.addresses["web"].ipv4, "10.9.0.5");
    assert_eq!(found.addresses["web"].ipv6, "fd00::5");
    let two = read("podman run --network a:ip=10.1.0.2 --network b:mac=02:00:00:00:00:06 alpine:3")
        .unwrap();
    let mut body = ContainerCreateBody {
        networking_config: Some(NetworkingConfig {
            endpoints_config: Some([("a".to_string(), EndpointSettings::default())].into()),
        }),
        ..ContainerCreateBody::default()
    };
    let mut later = vec![("b".to_string(), EndpointSettings::default())];
    let laid = two.lay_addresses(&mut body, &mut later, false);
    assert_eq!(laid.keys().collect::<Vec<_>>(), ["a", "b"]);
    let first = &body.networking_config.unwrap().endpoints_config.unwrap()["a"];
    let ipam = first.ipam_config.clone().unwrap();
    assert_eq!(ipam.ipv4_address.as_deref(), Some("10.1.0.2"));
    assert_eq!(later[0].1.mac_address.as_deref(), Some("02:00:00:00:00:06"));
    assert!(later[0].1.ipam_config.is_none());
    // A network left and joined again: the address it has now.
    let inspect = serde_json::json!({
        "ImageName": "alpine:3",
        "Config": {"CreateCommand": ["podman", "run", "--ip", "10.9.0.5", "alpine:3"]},
        "NetworkSettings": {"Networks": {"podman": {"IPAddress": "10.88.0.7"}}}
    });
    let said = Unreported::said(&inspect, None).unwrap();
    assert_eq!(said.addresses[""].ipv4, "10.88.0.7");
}

#[test]
fn an_address_given_on_the_default_network_stays_there() {
    use bollard::models::{ContainerCreateBody, EndpointSettings, NetworkingConfig};
    let found = read("podman run --ip 10.88.0.5 alpine:3").unwrap();
    let joined = |name: &str| ContainerCreateBody {
        networking_config: Some(NetworkingConfig {
            endpoints_config: Some([(name.to_string(), EndpointSettings::default())].into()),
        }),
        ..ContainerCreateBody::default()
    };
    // Moved to another network: not asked for there, and not kept.
    let mut body = joined("web");
    assert!(found.lay_addresses(&mut body, &mut [], true).is_empty());
    // Still on the default network beside a second one.
    let mut body = joined("podman");
    let mut later = vec![("web".to_string(), EndpointSettings::default())];
    let laid = found.lay_addresses(&mut body, &mut later, true);
    assert_eq!(laid["podman"].ipv4, "10.88.0.5");
    assert!(later[0].1.ipam_config.is_none());
}
