#![allow(clippy::unwrap_used)]
use super::*;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn titles(db: &Connection) -> Vec<String> {
    list(db)
        .unwrap()
        .into_iter()
        .map(|step| step.title)
        .collect()
}

fn add_one(db: &Connection, title: &str) -> i64 {
    add(db, title, "text", "", "", None).unwrap().unwrap()
}

#[test]
fn steps_are_added_in_order_and_listed() {
    let db = db();
    assert!(!any(&db).unwrap());
    add_one(&db, "one");
    add(
        &db,
        "two",
        "**bold**",
        "Open",
        "https://jellyfin.example",
        None,
    )
    .unwrap()
    .unwrap();
    assert!(any(&db).unwrap());
    let steps = list(&db).unwrap();
    assert_eq!(steps.iter().map(|s| s.position).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(steps[0].button, None);
    assert_eq!(
        steps[1].button,
        Some(("Open".to_string(), "https://jellyfin.example".to_string()))
    );
}

#[test]
fn what_is_typed_is_checked() {
    let db = db();
    let bad = |title: &str, body: &str, label: &str, url: &str| {
        add(&db, title, body, label, url, None).unwrap()
    };
    assert_eq!(bad("", "text", "", ""), Err(Problem::Title));
    assert_eq!(bad(&"x".repeat(81), "text", "", ""), Err(Problem::Title));
    assert_eq!(bad("t", "  ", "", ""), Err(Problem::Body));
    assert_eq!(bad("t", &"x".repeat(4001), "", ""), Err(Problem::Body));
    // A button needs both parts, and only a safe address.
    assert_eq!(bad("t", "b", "Open", ""), Err(Problem::Button));
    assert_eq!(bad("t", "b", "", "https://a.example"), Err(Problem::Button));
    for url in [
        "javascript:alert(1)",
        "data:text/html,x",
        "//evil.example",
        "ftp://x",
        "https://a b",
    ] {
        assert_eq!(bad("t", "b", "Open", url), Err(Problem::Button), "{url}");
    }
    assert!(bad("t", "b", "Open", "/account").is_ok());
    assert!(bad("t", "b", "Open", "http://192.168.1.5:8096").is_ok());
    assert_eq!(titles(&db).len(), 2, "only the good ones were kept");
}

#[test]
fn there_is_a_limit_on_steps() {
    let db = db();
    for n in 0..MAX_STEPS {
        add_one(&db, &format!("s{n}"));
    }
    assert_eq!(
        add(&db, "more", "text", "", "", None).unwrap(),
        Err(Problem::TooMany)
    );
}

#[test]
fn changing_a_step_keeps_its_place_and_an_unknown_one_says_so() {
    let db = db();
    let first = add_one(&db, "one");
    add_one(&db, "two");
    assert_eq!(
        change(&db, first, "uno", "new text", "", "", None).unwrap(),
        Ok(true)
    );
    assert_eq!(titles(&db), ["uno", "two"]);
    assert_eq!(change(&db, 999, "x", "y", "", "", None).unwrap(), Ok(false));
    assert_eq!(
        change(&db, first, "", "y", "", "", None).unwrap(),
        Err(Problem::Title)
    );
    assert_eq!(titles(&db)[0], "uno", "a refused change changes nothing");
}

#[test]
fn steps_move_up_and_down_and_stop_at_the_ends() {
    let db = db();
    let a = add_one(&db, "a");
    let b = add_one(&db, "b");
    let c = add_one(&db, "c");
    assert!(shift(&db, c, true).unwrap());
    assert_eq!(titles(&db), ["a", "c", "b"]);
    assert!(shift(&db, a, false).unwrap());
    assert_eq!(titles(&db), ["c", "a", "b"]);
    assert!(!shift(&db, c, true).unwrap(), "already first");
    assert!(!shift(&db, b, false).unwrap(), "already last");
    assert!(!shift(&db, 999, true).unwrap());
    let positions: Vec<i64> = list(&db).unwrap().iter().map(|s| s.position).collect();
    assert_eq!(positions, [1, 2, 3]);
}

#[test]
fn taking_one_away_closes_the_gap() {
    let db = db();
    add_one(&db, "a");
    let b = add_one(&db, "b");
    add_one(&db, "c");
    assert!(remove(&db, b).unwrap());
    assert!(!remove(&db, b).unwrap());
    let steps = list(&db).unwrap();
    assert_eq!(
        steps.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
        ["a", "c"]
    );
    assert_eq!(steps.iter().map(|s| s.position).collect::<Vec<_>>(), [1, 2]);
    // And the next one added goes last.
    add_one(&db, "d");
    assert_eq!(titles(&db), ["a", "c", "d"]);
}

// Steps for each app (Task 20).

/// A connection, an invite that gives it to a person, and the person.
fn connection(db: &Connection, name: &str) -> i64 {
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at)
         VALUES (?1, 'other', 'http://192.0.2.10:8096', 0)",
        [name],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn member(db: &Connection, name: &str, invite_apps: Option<&[i64]>) -> i64 {
    db.execute(
        "INSERT INTO accounts (username, username_key, password_hash, role, created_at)
         VALUES (?1, lower(?1), 'x', 'member', 0)",
        [name],
    )
    .unwrap();
    let account = db.last_insert_rowid();
    if let Some(apps) = invite_apps {
        db.execute(
            "INSERT INTO invites (code_hash, made_at, expires_at) VALUES (CAST(?1 AS BLOB), 0, 9999999999)",
            [name],
        )
        .unwrap();
        let invite = db.last_insert_rowid();
        for app in apps {
            db.execute(
                "INSERT INTO invite_apps (invite_id, connection_id) VALUES (?1, ?2)",
                (invite, app),
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO invite_uses (invite_id, account_id, username, used_at) VALUES (?1, ?2, ?3, 0)",
            (invite, account, name),
        )
        .unwrap();
    }
    account
}

fn seen(db: &Connection, account: i64) -> Vec<String> {
    for_member(db, account)
        .unwrap()
        .into_iter()
        .map(|step| step.title)
        .collect()
}

#[test]
fn steps_without_an_app_go_to_everyone() {
    let db = db();
    add_one(&db, "hello");
    let with = member(&db, "Robin", Some(&[]));
    let without = member(&db, "Blake", None);
    assert_eq!(seen(&db, with), ["hello"]);
    assert_eq!(seen(&db, without), ["hello"]);
}

#[test]
fn app_steps_only_for_members_given_that_app() {
    let db = db();
    let jellyfin = connection(&db, "Jellyfin");
    let plex = connection(&db, "Plex");
    add_one(&db, "hello");
    add(&db, "watch on Jellyfin", "x", "", "", Some(jellyfin))
        .unwrap()
        .unwrap();
    add(&db, "watch on Plex", "x", "", "", Some(plex))
        .unwrap()
        .unwrap();
    let robin = member(&db, "Robin", Some(&[jellyfin]));
    let blake = member(&db, "Blake", Some(&[jellyfin, plex]));
    assert_eq!(seen(&db, robin), ["hello", "watch on Jellyfin"]);
    assert_eq!(
        seen(&db, blake),
        ["hello", "watch on Jellyfin", "watch on Plex"]
    );
    assert_eq!(titles(&db).len(), 3, "the editor still lists every step");
}

#[test]
fn progress_counts_only_the_members_steps() {
    let db = db();
    let jellyfin = connection(&db, "Jellyfin");
    let plex = connection(&db, "Plex");
    add_one(&db, "a");
    add(&db, "j", "x", "", "", Some(jellyfin)).unwrap().unwrap();
    add(&db, "p", "x", "", "", Some(plex)).unwrap().unwrap();
    add_one(&db, "b");
    let robin = member(&db, "Robin", Some(&[plex]));
    let steps = for_member(&db, robin).unwrap();
    // The page numbers what the member sees: 4 steps exist, they see 3.
    assert_eq!(steps.len(), 3);
    assert_eq!(
        steps.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
        ["a", "p", "b"]
    );
}

#[test]
fn removing_a_connection_removes_its_steps_and_moving_still_works() {
    let db = db();
    let jellyfin = connection(&db, "Jellyfin");
    let a = add_one(&db, "a");
    add(&db, "j", "x", "", "", Some(jellyfin)).unwrap().unwrap();
    let c = add_one(&db, "c");
    db.execute("DELETE FROM app_connections WHERE id = ?1", [jellyfin])
        .unwrap();
    assert_eq!(titles(&db), ["a", "c"]);
    // A gap in the numbers doesn't stop a step moving.
    assert!(shift(&db, c, true).unwrap());
    assert_eq!(titles(&db), ["c", "a"]);
    assert!(shift(&db, a, true).unwrap());
}

#[test]
fn joined_without_invite_sees_everyone_steps_only() {
    let db = db();
    let jellyfin = connection(&db, "Jellyfin");
    add_one(&db, "hello");
    add(&db, "j", "x", "", "", Some(jellyfin)).unwrap().unwrap();
    let setup = member(&db, "Sam", None);
    assert_eq!(seen(&db, setup), ["hello"]);
    assert!(any_for_member(&db, setup).unwrap());
}

#[test]
fn a_step_can_only_be_for_a_connection_that_exists() {
    let db = db();
    assert_eq!(
        add(&db, "t", "b", "", "", Some(999)).unwrap(),
        Err(Problem::App)
    );
    let id = add_one(&db, "t");
    assert_eq!(
        change(&db, id, "t", "b", "", "", Some(999)).unwrap(),
        Err(Problem::App)
    );
}
