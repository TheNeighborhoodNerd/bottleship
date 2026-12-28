#![allow(clippy::unwrap_used)]

use super::*;
use crate::web::form::FormAnswers;
use ghostship_proto::FEATURE_MORE_ACTIONS;

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-changes".into(),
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

fn container(state: &str, protected: bool) -> Container {
    Container {
        oom_killed: false,
        pod: None,
        name: "jellyfin".into(),
        image: "example.com/jellyfin:1".into(),
        state: state.into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
        protected,
        labels: Vec::new(),
    }
}

#[test]
fn remove_is_offered_only_for_a_stopped_container() {
    let both = machine(&[FEATURE_MORE_ACTIONS], &["rename", "remove"]);
    let stopped = forms(&both, &container("exited", false)).into_string();
    assert!(stopped.contains("name=\"to\""));
    assert!(stopped.contains("unnamed_volumes"));
    let running = forms(&both, &container("running", false)).into_string();
    assert!(running.contains("name=\"to\""));
    assert!(!running.contains("unnamed_volumes"));
}

#[test]
fn nothing_without_the_word_a_new_ghostship_or_for_protected_ones() {
    let older = machine(&[], &["rename", "remove"]);
    assert!(
        forms(&older, &container("exited", false))
            .into_string()
            .is_empty()
    );
    let not_allowed = machine(&[FEATURE_MORE_ACTIONS], &["stop"]);
    assert!(
        forms(&not_allowed, &container("exited", false))
            .into_string()
            .is_empty()
    );
    let both = machine(&[FEATURE_MORE_ACTIONS], &["rename", "remove"]);
    assert!(
        forms(&both, &container("exited", true))
            .into_string()
            .is_empty()
    );
}

#[test]
fn the_unnamed_volumes_box_is_off_by_default() {
    let both = machine(&[FEATURE_MORE_ACTIONS], &["remove"]);
    let shown = forms(&both, &container("exited", false)).into_string();
    assert!(!shown.contains("checked"));
    assert_eq!(
        asked(&FormAnswers::parse("change=remove")),
        Some(ContainerChange::Remove {
            unnamed_volumes: false
        })
    );
    assert_eq!(
        asked(&FormAnswers::parse("change=remove&unnamed_volumes=yes")),
        Some(ContainerChange::Remove {
            unnamed_volumes: true
        })
    );
}

#[test]
fn a_bad_new_name_is_never_sent() {
    assert_eq!(asked(&FormAnswers::parse("change=rename&to=..%2Fx")), None);
    assert_eq!(asked(&FormAnswers::parse("change=rename&to=")), None);
    assert_eq!(asked(&FormAnswers::parse("change=wipe")), None);
    assert_eq!(
        asked(&FormAnswers::parse("change=rename&to=films")),
        Some(ContainerChange::Rename { to: "films".into() })
    );
}

fn details(policy: &str, networks: &[&str], quadlet: bool) -> ContainerDetails {
    ContainerDetails {
        name: "sonarr".into(),
        restart_policy: policy.into(),
        network_mode: "bridge".into(),
        quadlet_unit: quadlet.then(|| "sonarr.service".to_string()),
        networks: networks
            .iter()
            .map(|name| ghostship_proto::inspect::DetailNetwork {
                network: ghostship_proto::inventory::ContainerNetwork {
                    name: (*name).to_string(),
                    ipv4: None,
                    ipv6: None,
                },
                aliases: Vec::new(),
            })
            .collect(),
        ..ContainerDetails::default()
    }
}

#[test]
fn restart_policy_and_networks_change_while_it_runs() {
    let shown = settings_forms(
        &machine(&[FEATURE_MORE_ACTIONS], &["reconfigure"]),
        &details("unless-stopped", &["frontend", "backend"], false),
    )
    .into_string();
    assert!(shown.contains("value=\"unless-stopped\" selected"));
    assert!(shown.contains("join_network"));
    // In two networks: either can be left.
    assert!(shown.contains("value=\"backend\""));
    assert!(shown.contains("leave_network"));
}

#[test]
fn leaving_the_last_network_asks_first() {
    let only = settings_forms(
        &machine(&[FEATURE_MORE_ACTIONS], &["reconfigure"]),
        &details("no", &["frontend"], false),
    )
    .into_string();
    assert!(only.contains("leave_network"));
    assert!(only.contains("name=\"last\""));
    let two = settings_forms(
        &machine(&[FEATURE_MORE_ACTIONS], &["reconfigure"]),
        &details("no", &["frontend", "backend"], false),
    )
    .into_string();
    assert!(!two.contains("name=\"last\""));
    let page = leave_last_page("m1", "sonarr", "frontend");
    assert_eq!(page.status(), axum::http::StatusCode::OK);
}

#[test]
fn a_quadlet_points_to_stacks_and_no_word_shows_nothing() {
    let quadlet = settings_forms(
        &machine(&[FEATURE_MORE_ACTIONS], &["reconfigure"]),
        &details("always", &["a"], true),
    )
    .into_string();
    assert!(!quadlet.contains("<form"));
    assert!(quadlet.contains("Stacks"));
    let off = settings_forms(
        &machine(&[FEATURE_MORE_ACTIONS], &["rename"]),
        &details("always", &["a"], false),
    )
    .into_string();
    assert!(off.is_empty());
}

#[test]
fn settings_forms_are_read_back_and_checked() {
    let asked_for = |body: &str| asked(&crate::web::form::FormAnswers::parse(body));
    assert_eq!(
        asked_for("change=restart_policy&policy=on-failure"),
        Some(ContainerChange::RestartPolicy {
            policy: "on-failure".into()
        })
    );
    assert_eq!(asked_for("change=restart_policy&policy=sometimes"), None);
    assert_eq!(
        asked_for("change=join_network&network=backend"),
        Some(ContainerChange::JoinNetwork {
            network: "backend".into()
        })
    );
    assert_eq!(asked_for("change=leave_network&network=..%2Fetc"), None);
}
