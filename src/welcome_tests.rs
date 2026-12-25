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

fn invite_with_set(db: &Connection, code: &str, set: Option<i64>, apps: &[i64]) -> i64 {
    db.execute(
        "INSERT INTO invites (code_hash, made_at, expires_at, set_id)
         VALUES (CAST(?1 AS BLOB), 0, 9999999999, ?2)",
        (code, set),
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
    invite
}

#[test]
fn steps_before_joining_are_for_the_invite_and_never_in_the_guide() {
    let db = db();
    let jellyfin = connection(&db, "Jellyfin");
    let immich = connection(&db, "Immich");
    let before = Extras {
        phase: Phase::Before,
        ..Extras::default()
    };
    add_with(&db, "Rules", "text", "", "", None, before)
        .unwrap()
        .unwrap();
    add_with(
        &db,
        "Jellyfin first",
        "text",
        "",
        "",
        Some(jellyfin),
        before,
    )
    .unwrap()
    .unwrap();
    add_with(&db, "Immich first", "text", "", "", Some(immich), before)
        .unwrap()
        .unwrap();
    add_one(&db, "After");
    let invite = invite_with_set(&db, "a", None, &[jellyfin]);
    let titles: Vec<String> = before_for_invite(&db, invite)
        .unwrap()
        .into_iter()
        .map(|step| step.title)
        .collect();
    assert_eq!(titles, ["Rules", "Jellyfin first"]);
    // A member of that invite sees only "After" in the guide.
    let robin = member(&db, "robin", None);
    db.execute(
        "INSERT INTO invite_uses (invite_id, account_id, username, used_at) VALUES (?1, ?2, 'robin', 0)",
        (invite, robin),
    )
    .unwrap();
    assert_eq!(seen(&db, robin), ["After"]);
}

#[test]
fn a_set_limits_a_step_to_the_invites_that_chose_it() {
    let db = db();
    db.execute("INSERT INTO join_sets (name) VALUES ('Family')", [])
        .unwrap();
    let family = db.last_insert_rowid();
    let before = Extras {
        phase: Phase::Before,
        must_click: true,
        set_id: Some(family),
    };
    add_with(
        &db,
        "Family rules",
        "text",
        "Open",
        "https://example.org",
        None,
        before,
    )
    .unwrap()
    .unwrap();
    add_with(
        &db,
        "Everyone",
        "text",
        "",
        "",
        None,
        Extras {
            set_id: None,
            ..before
        },
    )
    .unwrap()
    .unwrap();
    let plain = invite_with_set(&db, "a", None, &[]);
    let chosen = invite_with_set(&db, "b", Some(family), &[]);
    let names = |invite| -> Vec<String> {
        before_for_invite(&db, invite)
            .unwrap()
            .into_iter()
            .map(|step| step.title)
            .collect()
    };
    assert_eq!(names(plain), ["Everyone"]);
    assert_eq!(names(chosen), ["Family rules", "Everyone"]);
    assert!(before_for_invite(&db, chosen).unwrap()[0].must_click);
    // A step in a set that is not there is refused.
    assert_eq!(
        add_with(
            &db,
            "x",
            "text",
            "",
            "",
            None,
            Extras {
                set_id: Some(999),
                ..Extras::default()
            }
        )
        .unwrap(),
        Err(Problem::Set)
    );
}

#[test]
fn sets_have_unique_names_and_are_kept_while_they_hold_steps() {
    let db = db();
    let family = add_set(&db, " Family ").unwrap().unwrap();
    assert_eq!(add_set(&db, "family").unwrap(), Err(Problem::SetName));
    assert_eq!(add_set(&db, "  ").unwrap(), Err(Problem::SetName));
    let club = add_set(&db, "Club").unwrap().unwrap();
    assert_eq!(
        rename_set(&db, club, "FAMILY").unwrap(),
        Err(Problem::SetName)
    );
    assert_eq!(rename_set(&db, club, "Book club").unwrap(), Ok(true));
    assert_eq!(rename_set(&db, 999, "x").unwrap(), Ok(false));
    let in_family = Extras {
        set_id: Some(family),
        ..Extras::default()
    };
    add_with(&db, "Rules", "text", "", "", None, in_family)
        .unwrap()
        .unwrap();
    assert_eq!(remove_set(&db, family).unwrap(), Err(Problem::SetInUse));
    assert_eq!(remove_set(&db, club).unwrap(), Ok(true));
    let names: Vec<String> = sets(&db).unwrap().into_iter().map(|set| set.name).collect();
    assert_eq!(names, ["Family"]);
    // An invite that chose a set falls back to the standard steps when it goes.
    let invite = invite_with_set(&db, "z", Some(family), &[]);
    db.execute("DELETE FROM welcome_steps", []).unwrap();
    assert_eq!(remove_set(&db, family).unwrap(), Ok(true));
    let chosen: Option<i64> = db
        .query_row(
            "SELECT set_id FROM invites WHERE id = ?1",
            [invite],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(chosen, None);
}

// Invites P4: the address people use, when an app has no gate.

#[test]
fn an_app_with_no_gate_shows_the_address_people_use_on_the_join_page() {
    let db = db();
    for (name, public) in [("Jellyfin", Some("jf.example.com:8096")), ("Plain", None)] {
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at, public_address)
             VALUES (?1, 'jellyfin', 'http://192.0.2.10:8096', 0, ?2)",
            (name, public),
        )
        .unwrap();
    }
    let shown: Vec<(String, String)> = crate::onboarding::offers(&db)
        .unwrap()
        .into_iter()
        .map(|offer| (offer.name, offer.address))
        .collect();
    // The inside address (192.0.2.10) is never shown.
    assert_eq!(
        shown,
        [
            ("Jellyfin".to_string(), "jf.example.com:8096".to_string()),
            ("Plain".to_string(), String::new()),
        ]
    );
}

#[test]
fn a_gate_hostname_wins_over_the_address_people_use() {
    let db = db();
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at, public_address)
         VALUES ('Jellyfin', 'jellyfin', 'http://192.0.2.10:8096', 0, 'typed.example.com')",
        [],
    )
    .unwrap();
    let connection = db.last_insert_rowid();
    db.execute(
        "INSERT INTO apps (name, address, upstream, created_at) VALUES ('Jellyfin', 'jf.gate.example.com', 'http://192.0.2.10:8096', 0)",
        [],
    )
    .unwrap();
    let app = db.last_insert_rowid();
    db.execute(
        "UPDATE app_connections SET app_id = ?1 WHERE id = ?2",
        (app, connection),
    )
    .unwrap();
    let offers = crate::onboarding::offers(&db).unwrap();
    assert_eq!(offers[0].address, "jf.gate.example.com");
}
