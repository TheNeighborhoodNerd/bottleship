#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ghostship_proto::updates::{Change, UpdateSource, UpdateState};

use super::*;

fn item(machine: &str, container: &str, image: &str, will: Option<&str>) -> Item {
    Item {
        row: UpdateRow {
            machine_id: machine.to_string(),
            machine_name: machine.to_string(),
            container: container.to_string(),
            image: image.to_string(),
            state: UpdateState::Newer,
            source: UpdateSource::Registry,
            can_update: true,
            why_not: None,
            quadlet: false,
            volumes: Vec::new(),
            checked_at: 0,
            change: Change {
                will: will.map(str::to_string),
                ..Change::default()
            },
        },
        why: None,
    }
}

#[test]
fn containers_going_to_the_same_image_share_a_card() {
    let groups = group(vec![
        item("nas", "web", "docker.io/library/nginx:1", Some("2")),
        item("pi", "web", "docker.io/library/nginx:1", Some("2")),
        item("nas", "other", "docker.io/library/nginx:1", Some("3")),
        item("nas", "one", "ghcr.io/a/tool:latest", None),
        item("nas", "two", "ghcr.io/a/tool:latest", None),
    ]);
    let found: Vec<(&str, usize)> = groups
        .iter()
        .map(|group| (group.title(), group.items.len()))
        .collect();
    // Shared name: the container's. Different names: the image's.
    assert_eq!(found, [("other", 1), ("tool", 2), ("web", 2)]);
}

#[test]
fn hosts_on_different_versions_get_their_own_cards() {
    let mut old = item("nas", "web", "docker.io/library/web:latest", Some("3"));
    old.row.change.have = Some("1".to_string());
    let mut newer = item("pi", "web", "docker.io/library/web:latest", Some("3"));
    newer.row.change.have = Some("2".to_string());
    assert_eq!(group(vec![old, newer]).len(), 2);
}

#[test]
fn a_project_link_says_which_host_it_leads_to() {
    assert_eq!(host_of("https://example.org/a/b"), "example.org");
    assert_eq!(host_of("https://example.org?x"), "example.org");
}
