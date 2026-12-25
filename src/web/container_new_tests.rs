#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::create::FEATURE_CREATE as CREATE_FEATURE;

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
