#![allow(clippy::unwrap_used)]
use super::*;

fn limits(powers: bool) -> Limits {
    let mut allowed = vec![WORD.to_string()];
    if powers {
        allowed.push("stack_powers".to_string());
    }
    Limits::new(&allowed, &["/srv/data".to_string()])
}

fn network(name: &str, driver: NetworkDriver, parent: &str) -> Made {
    Made::Network(NetworkSpec {
        name: name.into(),
        driver,
        subnet: String::new(),
        gateway: String::new(),
        ip_range: String::new(),
        internal: false,
        parent: parent.into(),
        labels: Vec::new(),
    })
}

fn volume(options: &[(&str, &str)]) -> Made {
    Made::Volume(VolumeSpec {
        name: "data".into(),
        options: options
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect(),
        labels: Vec::new(),
    })
}

#[test]
fn builtin_networks_are_not_removable() {
    // Nor made again under their names: the same list keeps them on the
    // storage page (ghostship-engine's storage keeps them from removal).
    for name in BUILT_IN_NETWORKS {
        assert!(
            problem(&network(name, NetworkDriver::Bridge, ""), &limits(true)).is_some(),
            "{name}"
        );
    }
    assert_eq!(
        problem(&network("apps", NetworkDriver::Bridge, ""), &limits(false)),
        None
    );
}

#[test]
fn macvlan_needs_a_parent_interface() {
    assert!(problem(&network("lan", NetworkDriver::Macvlan, ""), &limits(false)).is_some());
    assert!(
        problem(
            &network("lan", NetworkDriver::Ipvlan, "eth0; rm"),
            &limits(false)
        )
        .is_some()
    );
    assert_eq!(
        problem(
            &network("lan", NetworkDriver::Macvlan, "eth0"),
            &limits(false)
        ),
        None
    );
    assert!(
        problem(
            &network("apps", NetworkDriver::Bridge, "eth0"),
            &limits(false)
        )
        .is_some()
    );
}

#[test]
fn subnets_gateways_and_ranges_are_checked() {
    let mut spec = NetworkSpec {
        name: "apps".into(),
        driver: NetworkDriver::Bridge,
        subnet: "10.1.0.0/24".into(),
        gateway: "10.1.0.1".into(),
        ip_range: "10.1.0.128/25".into(),
        internal: true,
        parent: String::new(),
        labels: vec![("team".into(), "home".into())],
    };
    assert_eq!(problem(&Made::Network(spec.clone()), &limits(false)), None);
    spec.subnet = "10.1.0.0/40".into();
    assert!(problem(&Made::Network(spec.clone()), &limits(false)).is_some());
    spec.subnet = String::new();
    assert!(problem(&Made::Network(spec), &limits(false)).is_some());
}

#[test]
fn a_volume_folder_stays_inside_the_bind_roots() {
    assert_eq!(problem(&volume(&[]), &limits(false)), None);
    assert_eq!(
        problem(
            &volume(&[("type", "tmpfs"), ("o", "size=64m")]),
            &limits(false)
        ),
        None
    );
    let inside = volume(&[("type", "none"), ("o", "bind"), ("device", "/srv/data/web")]);
    assert_eq!(problem(&inside, &limits(false)), None);
    let outside = volume(&[("type", "none"), ("o", "bind"), ("device", "/etc")]);
    assert!(problem(&outside, &limits(false)).is_some());
    assert_eq!(problem(&outside, &limits(true)), None);
    let sneaky = volume(&[("o", "rbind"), ("device", "/srv/data/../../etc")]);
    assert!(problem(&sneaky, &limits(false)).is_some());
    assert!(problem(&volume(&[("mountpoint", "/x")]), &limits(true)).is_some());
    assert!(problem(&volume(&[("type", "cifs")]), &limits(true)).is_some());
}

#[test]
fn storage_create_needs_its_word() {
    let request = StorageCreateRequest {
        id: 1,
        at: 0,
        made: volume(&[]),
    };
    assert!(refusal(&request, &["containers".to_string()], &[]).is_some());
    assert_eq!(refusal(&request, &[WORD.to_string()], &[]), None);
}

#[test]
fn form_pairs_are_read() {
    assert_eq!(
        parse_pairs("a=1\n\n b = two words \n").unwrap(),
        vec![
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "two words".to_string())
        ]
    );
    assert!(parse_pairs("no equals").is_none());
}
