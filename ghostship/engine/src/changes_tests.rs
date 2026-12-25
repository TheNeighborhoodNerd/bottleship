#![allow(clippy::unwrap_used)]

use super::*;

fn target(labels: &[(&str, &str)]) -> Target {
    Target {
        id: "0123456789abcdef".into(),
        name: "app".into(),
        images: vec!["example.com/app:1".into()],
        labels: labels
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_string()).collect()
}

fn rename(to: &str) -> ContainerChange {
    ContainerChange::Rename { to: to.into() }
}

const REMOVE: ContainerChange = ContainerChange::Remove {
    unnamed_volumes: false,
};

#[test]
fn each_change_needs_its_own_word() {
    let plain = target(&[]);
    assert!(refusal(&plain, &rename("web"), &words(&["remove"]), "").is_some());
    assert!(refusal(&plain, &rename("web"), &words(&["rename"]), "").is_none());
    assert!(refusal(&plain, &REMOVE, &words(&["rename"]), "").is_some());
    assert!(refusal(&plain, &REMOVE, &words(&["remove"]), "").is_none());
}

#[test]
fn quadlet_remove_is_refused_with_the_stacks_link() {
    let quadlet = target(&[("PODMAN_SYSTEMD_UNIT", "app.service")]);
    let why = refusal(&quadlet, &REMOVE, &words(&["remove"]), "").unwrap();
    assert!(why.contains("Stacks"), "{why}");
    assert!(refusal(&quadlet, &rename("web"), &words(&["rename"]), "").is_some());
}

#[test]
fn protected_and_denied_containers_are_left_alone() {
    let caddy = Target {
        images: vec!["docker.io/library/caddy:2".into()],
        ..target(&[])
    };
    assert!(refusal(&caddy, &REMOVE, &words(&["remove"]), "").is_some());
    let denied = target(&[("ghostship.deny", "start, remove")]);
    assert!(refusal(&denied, &REMOVE, &words(&["remove"]), "").is_some());
    assert!(refusal(&denied, &rename("web"), &words(&["rename"]), "").is_none());
}

#[test]
fn a_new_name_follows_the_engines_rule() {
    let plain = target(&[]);
    let allowed = words(&["rename"]);
    for bad in ["", "-web", "web/../x", "web name", "app"] {
        assert!(
            refusal(&plain, &rename(bad), &allowed, "").is_some(),
            "{bad:?}"
        );
    }
    let old = ["web", OLD_SUFFIX].concat();
    assert!(refusal(&plain, &rename(&old), &allowed, "").is_some());
}

#[test]
fn settings_need_reconfigure_and_good_values() {
    let plain = target(&[]);
    let allowed = words(&["reconfigure"]);
    let policy = |p: &str| ContainerChange::RestartPolicy { policy: p.into() };
    let join = |n: &str| ContainerChange::JoinNetwork { network: n.into() };
    assert!(refusal(&plain, &policy("always"), &words(&["rename"]), "").is_some());
    assert!(refusal(&plain, &policy("always"), &allowed, "").is_none());
    assert!(refusal(&plain, &policy("sometimes"), &allowed, "").is_some());
    assert!(refusal(&plain, &join("backend"), &allowed, "").is_none());
    assert!(refusal(&plain, &join("../etc"), &allowed, "").is_some());
    assert!(refusal(&plain, &join("host"), &allowed, "").is_some());
    let leave = ContainerChange::LeaveNetwork {
        network: "none".into(),
    };
    assert!(refusal(&plain, &leave, &allowed, "").is_some());
    // A quadlet's settings are in its file.
    let quadlet = target(&[("PODMAN_SYSTEMD_UNIT", "app.service")]);
    assert!(refusal(&quadlet, &policy("always"), &allowed, "").is_some());
}
