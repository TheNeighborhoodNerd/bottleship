#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::podman::{FEATURE_PODS, PodMember};

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-pods".into(),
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

fn pod(state: &str, unit: Option<&str>) -> Pod {
    Pod {
        id: "p1".into(),
        name: "media".into(),
        state: state.into(),
        infra_id: Some("infra0".into()),
        members: vec![PodMember {
            id: "c1".into(),
            name: "jellyfin".into(),
            state: "running".into(),
        }],
        networks: Vec::new(),
        ports: Vec::new(),
        unit: unit.map(str::to_string),
    }
}

const ALL: [&str; 5] = ["pods", "start", "stop", "restart", "remove"];

#[test]
fn pod_containers_group_under_their_pod() {
    let shown = section(
        &machine(&[FEATURE_PODS], &ALL),
        &Ok(vec![pod("Running", None)]),
        false,
    )
    .into_string();
    assert!(shown.contains("media"));
    assert!(shown.contains("jellyfin"));
    // The pod's placeholder container is never listed.
    assert!(!shown.contains("infra0"));
    // Running: Stop and Restart, no Start, no Remove.
    assert!(shown.contains("value=\"stop\""));
    assert!(!shown.contains("value=\"start\""));
    assert!(!shown.contains("value=\"remove\""));
}

#[test]
fn quadlet_pods_are_never_offered_remove() {
    let all = machine(&[FEATURE_PODS], &ALL);
    let plain = section(&all, &Ok(vec![pod("Exited", None)]), false).into_string();
    assert!(plain.contains("value=\"remove\""));
    let quadlet = section(
        &all,
        &Ok(vec![pod("Exited", Some("media-pod.service"))]),
        false,
    )
    .into_string();
    assert!(!quadlet.contains("value=\"remove\""));
    assert!(quadlet.contains("value=\"start\""));
}

#[test]
fn a_co_admin_on_the_admins_machine_sees_the_list_only() {
    let shown = section(
        &machine(&[FEATURE_PODS], &ALL),
        &Ok(vec![pod("Running", None)]),
        true,
    )
    .into_string();
    assert!(shown.contains("jellyfin"));
    assert!(!shown.contains("<form"));
}

#[test]
fn pods_need_the_word_and_a_ghostship_that_lists_them() {
    assert!(shown(&machine(&[FEATURE_PODS], &["pods"])));
    assert!(!shown(&machine(&[], &["pods"])));
    assert!(!shown(&machine(&[FEATURE_PODS], &["containers"])));
}

#[test]
fn removing_lists_its_containers_and_counts_them() {
    assert_eq!(
        words::pod_remove_button("media", 3),
        "Remove media and its 3 containers"
    );
    assert_eq!(words::pod_remove_button("media", 0), "Remove media");
}

#[test]
fn add_pod_writes_a_quadlet_where_stacks_are_written() {
    let quadlet = machine(
        &[FEATURE_PODS, ghostship_proto::stacks::FEATURE_STACKS],
        &["pods", "stack_write", "stack_powers", "create"],
    );
    assert_eq!(add_pod(&quadlet), AddPod::Quadlet);
    let shown = section(&quadlet, &Ok(Vec::new()), false).into_string();
    assert!(shown.contains("starter=pod"));
    let engine = machine(
        &[FEATURE_PODS, ghostship_proto::podman::FEATURE_POD_CREATE],
        &["pods", "create"],
    );
    assert_eq!(add_pod(&engine), AddPod::Engine);
    let shown = section(&engine, &Ok(Vec::new()), false).into_string();
    assert!(shown.contains(ADMIN_MACHINES_POD_CREATE));
    assert_eq!(add_pod(&machine(&[FEATURE_PODS], &["pods"])), AddPod::No);
    // A Co-Admin on the Admin's machine gets no Add pod.
    let locked = section(&engine, &Ok(Vec::new()), true).into_string();
    assert!(!locked.contains(ADMIN_MACHINES_POD_CREATE));
}
