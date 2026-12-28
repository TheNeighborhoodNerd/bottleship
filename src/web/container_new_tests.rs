#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::create::FEATURE_CREATE as CREATE_FEATURE;
use ghostship_proto::create::FEATURE_EDIT_KEEPS;

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-new".into(),
        name: "box".into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
        made_at: 0,
        paired_at: Some(0),
        last_seen: None,
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        containers_problem_facts: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: features.iter().map(|word| (*word).to_string()).collect(),
    }
}

fn container(protected: bool) -> ghostship_proto::Container {
    ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        name: "web".into(),
        image: "nginx:1".into(),
        state: "running".into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
        protected,
        labels: Vec::new(),
    }
}

#[test]
fn create_on_podman_goes_through_stacks_and_docker_through_the_engine() {
    let podman = machine(
        &[CREATE_FEATURE],
        &["create", "stack_write", "stack_powers"],
    );
    let both = ways(&podman, Engine::Podman);
    assert!(both.quadlet && both.engine && both.podman);
    let docker = ways(&podman, Engine::Docker);
    assert!(!docker.quadlet && docker.engine);
    let none = ways(&machine(&[], &["containers"]), Engine::Docker);
    assert!(
        add_menu(&[(&machine(&[], &["containers"]), none)])
            .into_string()
            .is_empty()
    );
    // One host that can is a button; two are a menu that names them.
    let one = add_menu(&[(&podman, both)]).into_string();
    assert!(one.contains("ct-add") && !one.contains("<details"), "{one}");
    let two = add_menu(&[(&podman, both), (&podman, docker)]).into_string();
    assert!(two.contains("<details"), "{two}");
}

#[test]
fn quadlets_and_protected_get_no_edit_or_recreate() {
    let on = machine(&[CREATE_FEATURE], &["create"]);
    let engine = ways(&on, Engine::Docker);
    let plain = buttons(&on, &container(false), engine, false).into_string();
    assert!(plain.contains("mode=edit"));
    assert!(plain.contains(ADMIN_MACHINES_RECREATE));
    let quadlet = buttons(&on, &container(false), engine, true).into_string();
    assert!(quadlet.contains("mode=duplicate"));
    assert!(!quadlet.contains("mode=edit"));
    assert!(!quadlet.contains(ADMIN_MACHINES_RECREATE));
    assert!(
        buttons(&on, &container(true), engine, false)
            .into_string()
            .is_empty()
    );
}

#[test]
fn an_older_ghostship_is_refused_only_where_there_is_an_address_to_keep() {
    use ghostship_proto::inspect::{ContainerDetails, PortLine};
    // The form as filled from a container, then saved unchanged.
    let saved = |ips: &[&str], podman: bool| {
        let ports = ips.iter().map(|ip| PortLine {
            container_port: 80,
            protocol: "tcp".into(),
            host_ip: (*ip).to_string(),
            host_port: Some(8080),
        });
        let details = ContainerDetails {
            name: "web".into(),
            image: "example.invalid/web:1".into(),
            ports: ports.collect(),
            ..ContainerDetails::default()
        };
        Fields::from_details(&details, podman).spec().unwrap()
    };
    let older: Vec<String> = Vec::new();
    let newer = vec![FEATURE_PORT_ADDRESSES.to_string()];
    // One address: refused, in words that say what to do.
    let said = say_addresses(&mut saved(&["127.0.0.1"], false), &older).unwrap();
    assert!(
        said.starts_with("Update Ghostship on this host first"),
        "{said}"
    );
    // Every address, as Docker and as Podman list it, or no port: as before.
    for (ips, podman) in [
        (&["0.0.0.0", "::"][..], false),
        (&["0.0.0.0"][..], true),
        (&[][..], false),
    ] {
        let mut spec = saved(ips, podman);
        assert_eq!(say_addresses(&mut spec, &older), None, "{ips:?}");
        assert!(spec.ports.iter().all(|port| port.host_ip.is_none()));
    }
    // A newer one is told what each port is, every address included.
    let mut spec = saved(&["127.0.0.1"], false);
    assert_eq!(say_addresses(&mut spec, &newer), None);
    assert_eq!(spec.ports[0].host_ip.as_deref(), Some("127.0.0.1"));
    let mut spec = saved(&["0.0.0.0", "::"], false);
    assert_eq!(say_addresses(&mut spec, &newer), None);
    assert_eq!(spec.ports[0].host_ip.as_deref(), Some(""));
}

#[test]
fn a_stopped_docker_container_waits_for_a_newer_ghostship() {
    let older: Vec<String> = Vec::new();
    let newer = vec![FEATURE_PORT_ADDRESSES.to_string()];
    for state in ["exited", "created", "restarting", "dead"] {
        assert!(ports_unread(state, false, &older), "{state}");
        assert!(!ports_unread(state, false, &newer), "{state}");
        // Podman lists a stopped container's ports.
        assert!(!ports_unread(state, true, &older), "{state}");
    }
    assert!(!ports_unread("running", false, &older));
    assert!(!ports_unread("paused", false, &older));
}

#[test]
fn a_port_written_with_0_is_said_on_the_form() {
    let form = |ports: &str| Fields {
        ports: ports.to_string(),
        ..Fields::default()
    };
    for ports in ["0:80/tcp", "8080:80\n127.0.0.1:0:80/tcp", "[::1]:0:80/udp"] {
        assert!(unnumbered(&form(ports)), "{ports}");
    }
    for ports in ["", "8080:80/tcp", "127.0.0.1:8080:80"] {
        assert!(!unnumbered(&form(ports)), "{ports}");
    }
}

#[test]
fn the_engine_is_waited_for_where_only_its_name_says_there_is_a_form() {
    let short = Some(std::time::Duration::from_secs(4));
    let creates = machine(&[CREATE_FEATURE], &["containers", "create"]);
    assert_eq!(engine_wait(short, &creates), short);
    let nothing = machine(&[], &["containers"]);
    assert_eq!(engine_wait(short, &nothing), short);
    let stacks = machine(&[], &["containers", "stack_write", "stack_powers"]);
    assert_eq!(engine_wait(short, &stacks), None);
    assert_eq!(engine_wait(None, &creates), None);
}

#[test]
fn edit_waits_for_a_ghostship_that_keeps_the_settings_and_duplicate_stays_off() {
    let older = vec![CREATE_FEATURE.to_string()];
    let newer = vec![FEATURE_EDIT_KEEPS.to_string()];
    for from in [Some("web"), None] {
        assert_eq!(
            copying_off(Mode::Edit, from, &older),
            Some(words::FORM_EDIT_OFF)
        );
        assert_eq!(copying_off(Mode::Edit, from, &newer), None);
        for features in [&older, &newer] {
            assert_eq!(
                copying_off(Mode::Duplicate, from, features),
                Some(words::FORM_COPY_OFF)
            );
        }
    }
    // A request made by hand: Add that names a container to copy from.
    assert!(copying_off(Mode::Add, Some("web"), &newer).is_some());
    assert_eq!(copying_off(Mode::Add, None, &older), None);
}
