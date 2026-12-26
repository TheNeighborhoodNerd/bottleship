#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;
use ghostship_proto::stacks::{Engine, Seat, StackFileInfo, StackUnit};

fn machine(id: &str, name: &str, allowed: &[&str], features: &[&str]) -> Machine {
    Machine {
        id: id.into(),
        name: name.into(),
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

fn stack(kind: StackKind, role: FolderRole, name: &str, file_kind: &str) -> StackSummary {
    StackSummary {
        place: StackPlace {
            kind,
            role,
            folder: 0,
            name: name.into(),
        },
        writable: role.writable(),
        protected: false,
        previous: false,
        files: vec![StackFileInfo {
            name: format!("{name}.{file_kind}"),
            kind: file_kind.into(),
            hmac: String::new(),
            bytes: 10,
        }],
        units: vec![
            StackUnit {
                name: "web.service".into(),
                file: "web.container".into(),
                active: "active".into(),
                sub: "running".into(),
            },
            StackUnit {
                name: "db.service".into(),
                file: "db.container".into(),
                active: "inactive".into(),
                sub: "dead".into(),
            },
        ],
        containers: Vec::new(),
        warnings: Vec::new(),
    }
}

fn stored() -> StoredStacks {
    StoredStacks {
        at: 0,
        engine: Engine::Podman,
        selinux: Some(false),
        stacks: vec![
            stack(StackKind::Compose, FolderRole::Compose, "books", "compose"),
            stack(
                StackKind::Quadlet,
                FolderRole::Quadlets,
                LOOSE_FILES,
                "container",
            ),
            stack(StackKind::Quadlet, FolderRole::Quadlets, "photos", "pod"),
            stack(
                StackKind::Quadlet,
                FolderRole::Quadlets,
                "notes",
                "container",
            ),
            stack(StackKind::Quadlet, FolderRole::Stacks, "media", "container"),
        ],
        truncated: false,
        bind_roots: Vec::new(),
    }
}

const FULL: [&str; 3] = ["containers", "stack_write", "stack_powers"];

#[test]
fn stacks_tab_lists_groups() {
    let ui = Ui::current();
    let one = machine("machine-a", "media-box", &FULL, &["stacks"]);
    let html = stacks_tab(&ui, &one, Some(&stored()), &[]).into_string();
    let order = [
        "Bottleship",
        "Other quadlet stacks",
        "Pods",
        "Compose",
        "Files on their own",
    ];
    let places: Vec<usize> = order
        .iter()
        .map(|heading| {
            html.find(heading)
                .unwrap_or_else(|| panic!("{heading} missing: {html}"))
        })
        .collect();
    assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{html}");
    assert!(html.contains("1 of 2 running"), "{html}");
    assert!(html.contains("/admin/stack?machine=machine-a&amp;kind=quadlet&amp;role=stacks&amp;folder=0&amp;name=media"), "{html}");
    assert!(
        html.contains("/admin/stack/new?machine=machine-a"),
        "{html}"
    );
}

#[test]
fn stacks_tab_hidden_without_containers_or_feature() {
    let ui = Ui::current();
    let stats_only = machine("machine-a", "box", &["stats"], &["stacks"]);
    assert!(!shown(&stats_only));
    let old = machine("machine-a", "box", &["containers"], &[]);
    assert!(!shown(&old));
    let html = stacks_tab(&ui, &old, Some(&stored()), &[]).into_string();
    assert!(!html.contains("/admin/stack?"), "{html}");
    let counts = crate::web::pages::machines_tabs::Counts::default();
    let nav = crate::web::pages::machines_tabs::nav(
        "machine-a",
        crate::web::pages::machines_tabs::Tab::Overview,
        &counts,
    )
    .into_string();
    assert!(!nav.contains("tab=stacks"), "{nav}");
}

#[test]
fn write_off_line_without_stack_write() {
    let ui = Ui::current();
    let one = machine("machine-a", "box", &["containers"], &["stacks"]);
    let html = stacks_tab(&ui, &one, Some(&stored()), &[]).into_string();
    assert!(
        html.contains("Writing stacks is off on this host."),
        "{html}"
    );
    assert!(!html.contains("/admin/stack/new"), "{html}");
}

fn seat(account: &str) -> Seat {
    Seat {
        host: "0123456789abcdef".into(),
        account: account.into(),
        rootless: true,
    }
}

#[test]
fn other_users_are_linked() {
    let ui = Ui::current();
    let one = machine("machine-a", "media-box robot", &FULL, &["stacks"]);
    let same_host = vec![
        (
            "machine-a".to_string(),
            "media-box robot".to_string(),
            seat("robot"),
        ),
        (
            "machine-b".to_string(),
            "media-box helper".to_string(),
            seat("helper"),
        ),
    ];
    let html = stacks_tab(&ui, &one, Some(&stored()), &same_host).into_string();
    assert!(html.contains("Also on this host:"), "{html}");
    assert!(html.contains("helper (media-box helper)"), "{html}");
    assert!(html.contains("id=machine-b&amp;tab=stacks"), "{html}");
    assert!(
        !html.contains("robot (media-box robot)"),
        "itself is left out: {html}"
    );
}

#[test]
fn all_machines_tab_groups_by_host_then_account() {
    let ui = Ui::current();
    let row = |id: &str, name: &str, seat: Option<Seat>| Row {
        machine: machine(id, name, &FULL, &["stacks"]),
        seat,
        stored: Some(stored()),
    };
    let rows = vec![
        row("machine-c", "garage", None),
        row("machine-a", "media robot", Some(seat("robot"))),
        row("machine-b", "media helper", Some(seat("helper"))),
    ];
    let html = all_stacks(&ui, &rows, "", None).into_string();
    let helper = html.find("media helper").unwrap();
    let robot = html.find(">media robot<").unwrap();
    let alone = html.find("Hosts on their own").unwrap();
    assert!(helper < robot && robot < alone, "{html}");
    // The search keeps only what matches.
    let found = all_stacks(&ui, &rows, "photos", None).into_string();
    assert!(
        found.contains("photos") && !found.contains(">notes<"),
        "{found}"
    );
    let none = all_stacks(&ui, &rows, "nothing-like-this", None).into_string();
    assert!(none.contains("No stacks match."), "{none}");
}

#[test]
fn groups_are_found() {
    assert_eq!(
        group_of(&stack(
            StackKind::Quadlet,
            FolderRole::Stacks,
            "a",
            "container"
        )),
        Group::Own
    );
    assert_eq!(
        group_of(&stack(
            StackKind::Compose,
            FolderRole::ComposeStacks,
            "a",
            "compose"
        )),
        Group::Own
    );
    assert_eq!(
        group_of(&stack(
            StackKind::Compose,
            FolderRole::Compose,
            "a",
            "compose"
        )),
        Group::Compose
    );
    assert_eq!(
        group_of(&stack(StackKind::Quadlet, FolderRole::Quadlets, "a", "pod")),
        Group::Pods
    );
    assert_eq!(
        group_of(&stack(
            StackKind::Quadlet,
            FolderRole::Quadlets,
            LOOSE_FILES,
            "container"
        )),
        Group::Loose
    );
}

#[test]
fn the_containers_menu_offers_new_stack_where_the_host_allows_it() {
    let ui = Ui::current();
    let row = |id: &str, allowed: &[&str], stacks: Vec<StackSummary>| Row {
        machine: machine(id, id, allowed, &["stacks"]),
        seat: None,
        stored: Some(StoredStacks { stacks, ..stored() }),
    };
    let rows = [
        row("writes-some", &FULL, stored().stacks),
        row("writes-none", &FULL, Vec::new()),
        row("reads-only", &["containers"], stored().stacks),
    ];
    let html = all_stacks(&ui, &rows, "", None).into_string();
    for id in ["writes-some", "writes-none"] {
        assert!(
            html.contains(&format!("/admin/stack/new?machine={id}\"")),
            "{html}"
        );
    }
    assert!(!html.contains("machine=reads-only\""), "{html}");
    // With no stacks anywhere the way to make one is still there.
    let empty = all_stacks(&ui, &rows[1..2], "", None).into_string();
    assert!(
        empty.contains("/admin/stack/new?machine=writes-none"),
        "{empty}"
    );
    // A search lists only what it found.
    let none = all_stacks(&ui, &rows, "nothing-like-this", None).into_string();
    assert!(!none.contains("/admin/stack/new"), "{none}");
}

#[test]
fn a_search_stays_on_the_stacks_view_and_its_host() {
    let ui = Ui::current();
    let all = all_stacks(&ui, &[], "web", None).into_string();
    assert!(all.contains("action=\"/containers\""), "{all}");
    assert!(all.contains("name=\"part\" value=\"stacks\""), "{all}");
    assert!(!all.contains("name=\"host\""), "{all}");
    let one = all_stacks(&ui, &[], "web", Some("machine-a")).into_string();
    assert!(one.contains("name=\"host\" value=\"machine-a\""), "{one}");
}
