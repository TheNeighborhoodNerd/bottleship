#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use ghostship_proto::stacks::StackFileInfo;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn machine(db: &Connection, name: &str) -> String {
    crate::machines::add(db, name, 0).unwrap().unwrap().0
}

fn seat(account: &str) -> Seat {
    Seat {
        host: "0123456789abcdef".into(),
        account: account.into(),
        rootless: true,
    }
}

fn place(name: &str) -> StackPlace {
    StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: name.into(),
    }
}

fn summary(name: &str) -> StackSummary {
    StackSummary {
        place: place(name),
        writable: true,
        protected: false,
        previous: false,
        files: vec![StackFileInfo {
            name: "web.container".into(),
            kind: "container".into(),
            hmac: "ab".repeat(32),
            bytes: 40,
        }],
        units: Vec::new(),
        containers: vec!["systemd-web".into()],
        warnings: Vec::new(),
    }
}

#[test]
fn a_seat_is_stored_and_old_hellos_have_none() {
    let db = db();
    let id = machine(&db, "media-box");
    assert_eq!(seat_of(&db, &id).unwrap(), None);
    store_seat(&db, &id, Some(&seat("robot"))).unwrap();
    assert_eq!(seat_of(&db, &id).unwrap(), Some(seat("robot")));
    // An older Ghostship's Hello has none: the seat goes.
    store_seat(&db, &id, None).unwrap();
    assert_eq!(seat_of(&db, &id).unwrap(), None);
    // A host that isn't 16 hex digits is no seat.
    let mut bad = seat("robot");
    bad.host = "not-hex-at-all!!".into();
    store_seat(&db, &id, Some(&bad)).unwrap();
    assert_eq!(seat_of(&db, &id).unwrap(), None);
}

#[test]
fn same_host_lists_the_other_users() {
    let db = db();
    let one = machine(&db, "media-box (robot)");
    let two = machine(&db, "media-box (helper)");
    let alone = machine(&db, "garage");
    store_seat(&db, &one, Some(&seat("robot"))).unwrap();
    store_seat(&db, &two, Some(&seat("helper"))).unwrap();
    let listed = same_host(&db, "0123456789abcdef").unwrap();
    let accounts: Vec<&str> = listed
        .iter()
        .map(|(_, _, seat)| seat.account.as_str())
        .collect();
    assert_eq!(accounts, ["helper", "robot"]);
    assert!(listed.iter().all(|(id, _, _)| *id != alone));
}

#[test]
fn stack_pages_are_kept_without_text() {
    let db = db();
    let id = machine(&db, "media-box");
    let page = |index: u32, name: &str| StacksPage {
        id: 1,
        at: 5,
        page: index,
        pages: 2,
        truncated: false,
        engine: Engine::Podman,
        selinux: Some(true),
        stacks: vec![summary(name)],
        bind_roots: Vec::new(),
    };
    save(&db, &id, &[page(0, "media"), page(1, "books")], 100).unwrap();
    let stored = get(&db, &id).unwrap().unwrap();
    assert_eq!(stored.at, 100);
    assert_eq!(stored.engine, Engine::Podman);
    assert_eq!(stored.selinux, Some(true));
    assert_eq!(stored.stacks.len(), 2);
    let report: String = db
        .query_row("SELECT report FROM machine_stacks", [], |row| row.get(0))
        .unwrap();
    assert!(!report.contains("\"text\""), "{report}");
    // One stack changed, then removed.
    let mut changed = summary("media");
    changed.containers.clear();
    replace_one(&db, &id, &place("media"), Some(&changed)).unwrap();
    let stored = get(&db, &id).unwrap().unwrap();
    assert!(
        stored
            .stacks
            .iter()
            .any(|stack| stack.place.name == "media" && stack.containers.is_empty())
    );
    replace_one(&db, &id, &place("media"), None).unwrap();
    assert_eq!(get(&db, &id).unwrap().unwrap().stacks.len(), 1);
    forget(&db, &id).unwrap();
    assert!(get(&db, &id).unwrap().is_none());
}

#[test]
fn notes_say_where_a_stack_came_from() {
    let db = db();
    let id = machine(&db, "media-box");
    assert_eq!(source_of(&db, &id, &place("media")).unwrap(), None);
    note(
        &db,
        &id,
        &place("media"),
        Source::Template,
        Some("jellyfin"),
        None,
        10,
    )
    .unwrap();
    // A later write by hand keeps the first source and template.
    note(&db, &id, &place("media"), Source::Hand, None, None, 20).unwrap();
    assert_eq!(
        source_of(&db, &id, &place("media")).unwrap().as_deref(),
        Some("template")
    );
    assert_eq!(
        template_of(&db, &id, &place("media")).unwrap().as_deref(),
        Some("jellyfin")
    );
    assert_eq!(template_of(&db, &id, &place("other")).unwrap(), None);
    note_result(&db, &id, &place("media"), "Deployed.", 30).unwrap();
}

#[test]
fn words_round_trip() {
    for role in [
        FolderRole::Quadlets,
        FolderRole::Stacks,
        FolderRole::Compose,
        FolderRole::ComposeStacks,
    ] {
        assert_eq!(role_of(role_word(role)), Some(role));
    }
    for kind in [StackKind::Quadlet, StackKind::Compose] {
        assert_eq!(kind_of(kind_word(kind)), Some(kind));
    }
}
