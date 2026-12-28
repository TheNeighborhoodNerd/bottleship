#![allow(clippy::unwrap_used)]
use super::*;
use crate::integrations::Find;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection.execute("PRAGMA foreign_keys = OFF", []).unwrap();
    connection
}

fn sheet(records: &[&str]) -> PrivacySheet {
    PrivacySheet {
        records: records.iter().map(ToString::to_string).collect(),
        why: "To show what was watched.".into(),
        how_long: "Kept until the admin deletes it.".into(),
        limit_read: None,
        member_accounts: true,
        evidence: vec!["testapp#doc-1".into()],
    }
}

/// A made-up app that the tests can find by its image.
fn sheets() -> Vec<AppSheet> {
    vec![
        AppSheet {
            key: "testapp".into(),
            name: "Testapp".into(),
            sheet: Some(sheet(&["It records what each person played."])),
            find: Some(Find {
                images: vec!["example/testapp".into()],
                port: Some(8000),
                key_hint: String::new(),
            }),
        },
        AppSheet {
            key: "sheetless".into(),
            name: "Sheetless".into(),
            sheet: None,
            find: Some(Find {
                images: vec!["example/sheetless".into()],
                port: None,
                key_hint: String::new(),
            }),
        },
    ]
}

fn run_container(db: &Connection, images: &[&str]) {
    let containers: Vec<ghostship_proto::Container> = images
        .iter()
        .map(|image| ghostship_proto::Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: "c".into(),
            image: (*image).into(),
            state: "running".into(),
            status: String::new(),
            health: None,
            ports: vec!["0.0.0.0:8000->8000/tcp".into()],
        })
        .collect();
    db.execute(
        "INSERT INTO machines (id, name, ghostship_key, hostname, made_at, paired_at, containers, containers_at)
         VALUES ('machine-one', 'one', zeroblob(32), 'one.example.com', 1, 1, ?1, 1)",
        [serde_json::to_string(&containers).unwrap()],
    )
    .unwrap();
}

fn connect(db: &Connection, kind: &str) {
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at) VALUES (?1, ?2, 'http://192.0.2.5:8000', 1)",
        [kind, kind],
    )
    .unwrap();
}

#[test]
fn a_found_app_adds_its_sentences() {
    let db = db();
    assert!(on_server_with(&db, &sheets()).unwrap().is_empty());
    run_container(&db, &["example/testapp:1.2"]);
    let apps = on_server_with(&db, &sheets()).unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].key, "testapp");
    assert!(!apps[0].connected);
    assert!(apps[0].sheet.is_some());
}

#[test]
fn a_connected_app_adds_its_sentences() {
    let db = db();
    connect(&db, "testapp");
    let apps = on_server_with(&db, &sheets()).unwrap();
    assert_eq!(apps.len(), 1);
    assert!(apps[0].connected);
}

#[test]
fn an_app_found_and_connected_is_listed_once() {
    let db = db();
    run_container(&db, &["example/testapp"]);
    connect(&db, "testapp");
    assert_eq!(on_server_with(&db, &sheets()).unwrap().len(), 1);
}

#[test]
fn a_member_sees_only_apps_they_have_an_account_in() {
    let db = db();
    connect(&db, "testapp");
    db.execute("INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES (5, 'p', 'p', 'x', 'member', 0)", []).unwrap();
    let apps = on_server_with(&db, &sheets()).unwrap();
    assert!(for_member(&db, 5, &apps).unwrap().is_empty());
    db.execute(
        "INSERT INTO app_accounts (account_id, username, connection_id, app_id, made_at, state)
         VALUES (5, 'p', 1, 'testapp', 1, 'made')",
        [],
    )
    .unwrap();
    assert_eq!(for_member(&db, 5, &apps).unwrap().len(), 1);
}

#[test]
fn marking_an_app_unused_keeps_its_sentences_and_logs_it() {
    let db = db();
    connect(&db, "testapp");
    assert_eq!(
        mark_unused_with(&db, &sheets(), "testapp", "Nobody here uses it.", 1, 50).unwrap(),
        Ok(())
    );
    let apps = on_server_with(&db, &sheets()).unwrap();
    assert_eq!(apps[0].marked.as_deref(), Some("Nobody here uses it."));
    assert!(apps[0].sheet.is_some(), "the sentences stay");
    let logged: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM activity WHERE event = 'privacy_app_marked'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(logged, 1);
    unmark(&db, "testapp", 1, 60).unwrap();
    assert_eq!(on_server_with(&db, &sheets()).unwrap()[0].marked, None);
    let logged: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM activity WHERE event = 'privacy_app_unmarked'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(logged, 1);
}

#[test]
fn a_mark_needs_a_reason() {
    let db = db();
    assert_eq!(
        mark_unused_with(&db, &sheets(), "testapp", "   ", 1, 1).unwrap(),
        Err(MarkRefused::NoReason)
    );
    assert_eq!(
        mark_unused_with(&db, &sheets(), "testapp", &"a".repeat(201), 1, 1).unwrap(),
        Err(MarkRefused::ReasonTooLong)
    );
    assert_eq!(
        mark_unused_with(&db, &sheets(), "nothing", "why", 1, 1).unwrap(),
        Err(MarkRefused::UnknownApp)
    );
}

#[test]
fn an_unknown_container_adds_the_ask_the_admin_line() {
    let db = db();
    assert!(!unknown_running_with(&db, &sheets()).unwrap());
    run_container(
        &db,
        &["example/testapp", "ghcr.io/example/bottleship:0.0.4"],
    );
    assert!(
        !unknown_running_with(&db, &sheets()).unwrap(),
        "a known app and Bottleship's own image add nothing"
    );
    db.execute("DELETE FROM machines", []).unwrap();
    run_container(&db, &["example/testapp", "example/mystery"]);
    assert!(unknown_running_with(&db, &sheets()).unwrap());
    // So does one that is recognised but has no sheet: nothing speaks for it.
    db.execute("DELETE FROM machines", []).unwrap();
    let recognised = sheets()
        .into_iter()
        .filter(|app| app.sheet.is_none())
        .filter_map(|app| app.find)
        .flat_map(|find| find.images)
        .next()
        .unwrap();
    run_container(&db, &[recognised.as_str()]);
    assert!(unknown_running_with(&db, &sheets()).unwrap());
    // A connected app with no sheet does the same.
    db.execute("DELETE FROM machines", []).unwrap();
    connect(&db, "sheetless");
    assert!(unknown_running_with(&db, &sheets()).unwrap());
}

#[test]
fn a_failed_limit_read_shows_the_sheet_sentence() {
    LimitCache::set("testapp", None);
    let db = db();
    connect(&db, "testapp");
    let apps = on_server_with(&db, &sheets()).unwrap();
    assert_eq!(apps[0].limit_days, None);
    LimitCache::set("testapp", Some(30));
    assert_eq!(
        on_server_with(&db, &sheets()).unwrap()[0].limit_days,
        Some(30)
    );
    LimitCache::set("testapp", None);
}

#[test]
fn jellyfin_has_a_sheet_and_every_sheet_has_a_limit_path_or_none() {
    let jellyfin = crate::integrations::built_in("jellyfin").unwrap();
    let sheet = jellyfin.privacy.unwrap();
    assert_eq!(sheet.limit_read.unwrap().field, "ActivityLogRetentionDays");
}

#[test]
fn every_app_named_in_the_privacy_plan_has_a_sheet() {
    for key in [
        "jellyfin",
        "plex",
        "emby",
        "tautulli",
        "jellystat",
        "seerr",
        "sonarr",
        "radarr",
        "lidarr",
        "prowlarr",
    ] {
        let sheets = crate::integrations::registry::privacy_sheets();
        let app = sheets.iter().find(|app| app.key == key).unwrap();
        assert!(app.sheet.is_some(), "{key}");
        // Without its image names a running copy would not be recognised.
        assert!(
            app.find
                .as_ref()
                .is_some_and(|find| !find.images.is_empty()),
            "{key}"
        );
    }
}

#[test]
fn every_evidence_id_is_in_the_note() {
    let note = include_str!("../../docs/plans/reference/2026-12-app-data-sheets.md");
    let mut seen = 0;
    for (key, text) in crate::integrations::BUILT_IN {
        let found = crate::integrations::read_any(text.as_bytes()).unwrap();
        for id in found.privacy.iter().flat_map(|sheet| &sheet.evidence) {
            let (file, item) = id.split_once('#').unwrap();
            assert_eq!(file, "2026-12-app-data-sheets", "{key}");
            assert!(note.contains(&format!("`{item}`")), "{key}: {id}");
            seen += 1;
        }
    }
    assert!(seen > 0);
}
