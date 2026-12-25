use std::collections::BTreeMap;

use super::*;
use crate::machines::map::{Group, PathIn, Placed};

fn machine(id: &str) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: Vec::new(),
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
        features: Vec::new(),
    }
}

fn map_with(image: &str, address: &str) -> MachineMap {
    let placed = Placed {
        name: "tool".into(),
        state: "running".into(),
        health: None,
        image: image.into(),
        ports: Vec::new(),
        detail: None,
        quadlet: None,
        paths_in: vec![PathIn {
            app: "Tool".into(),
            address: address.into(),
            open: false,
            upstream: "tool:8080".into(),
        }],
        warnings: Vec::new(),
        labels: Vec::new(),
        icon: None,
    };
    MachineMap {
        groups: BTreeMap::from([(Group::Alone, vec![placed])]),
        images: Vec::new(),
        networks: Vec::new(),
        quadlets: Vec::new(),
        inventory_at: None,
        truncated: false,
    }
}

fn app(name: &str, address: &str) -> MapApp {
    MapApp {
        name: name.into(),
        address: address.into(),
        upstream: String::new(),
        open: false,
    }
}

const ID: &str = "0123456789abcdef0123";

fn https(address: &str) -> String {
    format!("https://{address}/")
}
const LINK: Linker<'static> = &https;

#[test]
fn dozzle_link_points_at_the_container_on_the_same_machine() {
    let here = machine("machine-a");
    let map = map_with(
        "docker.io/amir20/dozzle:latest",
        "https://logs.example.com/",
    );
    let maps = [(&here, &map)];
    assert_eq!(
        dozzle_link(&[], &maps, LINK, &here, ID, None).as_deref(),
        Some("https://logs.example.com/container/0123456789ab")
    );
}

#[test]
fn dozzle_link_carries_the_window() {
    let here = machine("machine-a");
    let map = map_with("amir20/dozzle", "https://logs.example.com");
    let maps = [(&here, &map)];
    // 2026-12-13 12:00 UTC.
    assert_eq!(
        dozzle_link(&[], &maps, LINK, &here, ID, Some(1_797_163_200)).as_deref(),
        Some("https://logs.example.com/container/0123456789ab?since=2026-12-13T12:00:00Z")
    );
}

#[test]
fn dozzle_link_is_the_home_page_elsewhere() {
    let (here, there) = (machine("machine-a"), machine("machine-b"));
    let map = map_with("amir20/dozzle", "https://logs.example.com");
    let maps = [(&there, &map)];
    assert_eq!(
        dozzle_link(&[], &maps, LINK, &here, ID, Some(1_797_163_200)).as_deref(),
        Some("https://logs.example.com")
    );
    // A bare host name, as apps keep it, becomes a link.
    let apps = [app("Dozzle", "dz.example.com")];
    assert_eq!(
        dozzle_link(&apps, &[], LINK, &here, ID, None).as_deref(),
        Some("https://dz.example.com")
    );
    // Matched by name only: the machine is unknown, so the home page.
    let apps = [app("dozzle", "https://dz.example.com")];
    assert_eq!(
        dozzle_link(&apps, &[], LINK, &here, ID, None).as_deref(),
        Some("https://dz.example.com")
    );
}

#[test]
fn no_dozzle_no_link() {
    let here = machine("machine-a");
    let map = map_with("library/nginx", "https://web.example.com");
    let maps = [(&here, &map)];
    let apps = [app("Sonarr", "https://tv.example.com")];
    assert_eq!(dozzle_link(&apps, &maps, LINK, &here, ID, None), None);
}

#[test]
fn grafana_needs_app_and_template() {
    let template = "https://grafana.example.com/d/abc?var-host={machine}&var-c={container}";
    assert_eq!(grafana_link(&[], &[], LINK, template, "box", "web"), None);
    let apps = [app("Grafana", "https://grafana.example.com")];
    assert_eq!(grafana_link(&apps, &[], LINK, "", "box", "web"), None);
    assert_eq!(
        grafana_link(&apps, &[], LINK, template, "box", "web").as_deref(),
        Some("https://grafana.example.com/d/abc?var-host=box&var-c=web")
    );
}

#[test]
fn grafana_template_must_start_with_the_app_address() {
    let base = "https://grafana.example.com/";
    assert!(grafana_template_ok(
        "https://grafana.example.com/d/x?c={container}",
        base
    ));
    assert!(!grafana_template_ok(
        "https://evil.example/d/x?c={container}",
        base
    ));
    assert!(!grafana_template_ok(
        "https://grafana.example.com.evil.example/x",
        base
    ));
    assert!(!grafana_template_ok(
        "https://grafana.example.com/d/{other}",
        base
    ));
    assert!(!grafana_template_ok(
        "https://grafana.example.com/d/x\n",
        base
    ));
    assert!(!grafana_template_ok("anything", ""));
}

#[test]
fn grafana_values_are_url_encoded() {
    let apps = [app("grafana", "https://grafana.example.com")];
    let template = "https://grafana.example.com/d/abc?var-c={container}&var-m={machine}";
    assert_eq!(
        grafana_link(&apps, &[], LINK, template, "my box", "my app&x=1").as_deref(),
        Some("https://grafana.example.com/d/abc?var-c=my%20app%26x%3D1&var-m=my%20box")
    );
}
