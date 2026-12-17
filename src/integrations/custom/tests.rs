#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn spec() -> Spec {
    Spec {
        name: "My Stats".into(),
        sign_in: SignIn::Bearer,
        sign_in_name: String::new(),
        path: "/api/stats".into(),
        rows: String::new(),
        values: vec![
            Value1 {
                label: "Users".into(),
                path: "data.users".into(),
                how: How::Thousands,
            },
            Value1 {
                label: "Disk".into(),
                path: "data.disk.used".into(),
                how: How::Size,
            },
        ],
        every: None,
    }
}

#[test]
fn a_form_makes_an_ordinary_file_that_passes_the_review() {
    let bytes = build(&spec(), "custom-my-stats").unwrap();
    let found = crate::integrations::read(&bytes).unwrap();
    assert_eq!(found.key, "custom-my-stats");
    assert_eq!(found.name, "My Stats");
    assert!(found.needs_key);
    assert!(found.headers.is_empty());
    assert!(!found.posts());
}

#[test]
fn a_list_makes_one_line_a_row_with_the_rest_as_details() {
    let mut list = spec();
    list.rows = "data.items".into();
    let bytes = build(&list, "custom-my-stats").unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("\"rows\":\"data.items\""));
    assert!(text.contains("\"limit\":8"));
}

#[test]
fn bad_forms_are_refused_with_the_reason() {
    let refused = |change: &dyn Fn(&mut Spec)| {
        let mut one = spec();
        change(&mut one);
        build(&one, "custom-x").unwrap_err()
    };
    assert_eq!(refused(&|s| s.name = "  ".into()), Why::Name);
    for path in [
        "api/stats",
        "//evil.example/x",
        "/a/../b",
        "/a b",
        "/a%2e",
        "/a?x={key}",
        "http://evil.example/",
    ] {
        assert_eq!(refused(&|s| s.path = path.into()), Why::Path, "{path}");
    }
    assert_eq!(refused(&|s| s.rows = "a b".into()), Why::Rows);
    assert_eq!(refused(&|s| s.rows = "a..b".into()), Why::Rows);
    assert_eq!(refused(&|s| s.values.clear()), Why::NoValues);
    assert_eq!(
        refused(&|s| s.values = vec![s.values[0].clone(); MOST_VALUES + 1]),
        Why::TooManyValues
    );
    // A label can't smuggle a template in.
    for label in ["{key}", "a|b", "", "x}"] {
        assert_eq!(
            refused(&|s| s.values[0].label = label.into()),
            Why::Label,
            "{label}"
        );
    }
    for path in ["a|string", "a{b}", "", ".a", "a."] {
        assert_eq!(
            refused(&|s| s.values[0].path = path.into()),
            Why::ValuePath,
            "{path}"
        );
    }
    assert_eq!(refused(&|s| s.every = Some(5)), Why::Every);
    assert_eq!(refused(&|s| s.every = Some(MOST_EVERY + 1)), Why::Every);
    // A header or parameter sign-in needs a plain name.
    assert_eq!(refused(&|s| s.sign_in = SignIn::Header), Why::SignInName);
    assert_eq!(
        refused(&|s| {
            s.sign_in = SignIn::Query;
            s.sign_in_name = "a b".into();
        }),
        Why::SignInName
    );
}

#[test]
fn a_header_sign_in_with_a_plain_name_is_kept() {
    let mut one = spec();
    one.sign_in = SignIn::Header;
    one.sign_in_name = "X-Api-Key".into();
    let bytes = build(&one, "custom-x").unwrap();
    assert!(String::from_utf8(bytes).unwrap().contains("X-Api-Key"));
}

#[test]
fn keys_are_plain_and_short() {
    assert_eq!(key_for("My Stats"), "custom-my-stats");
    assert_eq!(key_for("  !!  "), "custom-api");
    assert!(key_for(&"a".repeat(200)).len() <= 32);
    assert_eq!(key_for("Über"), "custom-ber");
}

fn database() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate_to(&mut db, 151).unwrap();
    db
}

#[test]
fn a_saved_one_shows_up_beside_the_built_in_ones_and_goes_when_removed() {
    let db = database();
    let key = add(&db, &spec(), 1).unwrap().unwrap();
    assert_eq!(key, "custom-my-stats");
    // The same name again gets a number.
    assert_eq!(add(&db, &spec(), 2).unwrap().unwrap(), "custom-my-stats-2");
    let found = crate::integrations::registry::find(&db, &key).unwrap();
    assert_eq!(found.unwrap().name, "My Stats");
    let listed = crate::integrations::registry::available(&db).unwrap();
    assert!(listed.iter().any(|item| item.integration.key == key
        && item.source == crate::integrations::registry::Source::Custom));
    assert!(remove(&db, &key).unwrap());
    assert!(
        crate::integrations::registry::find(&db, &key)
            .unwrap()
            .is_none()
    );
}

#[test]
fn one_in_use_by_a_connection_cannot_be_removed() {
    let db = database();
    let key = add(&db, &spec(), 1).unwrap().unwrap();
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Mine', ?1, 'http://192.0.2.1', 1)",
        [&key],
    )
    .unwrap();
    assert!(!remove(&db, &key).unwrap());
    assert_eq!(all(&db).unwrap().len(), 1);
}

#[test]
fn there_is_a_limit_and_a_bad_form_saves_nothing() {
    let db = database();
    let mut bad = spec();
    bad.path = "nope".into();
    assert_eq!(add(&db, &bad, 1).unwrap().unwrap_err(), Why::Path);
    assert!(all(&db).unwrap().is_empty());
    for at in 0..MOST_CUSTOM {
        let mut one = spec();
        one.name = format!("Thing {at}");
        add(&db, &one, 1).unwrap().unwrap();
    }
    assert_eq!(add(&db, &spec(), 1).unwrap().unwrap_err(), Why::TooMany);
}

#[test]
fn a_custom_key_cannot_replace_a_built_in_one() {
    let db = database();
    // A built-in key never starts with `custom-`, and the table refuses others.
    assert!(
        db.execute(
            "INSERT INTO custom_integrations (key, name, data, created_at) VALUES ('sonarr', 'x', x'00', 1)",
            [],
        )
        .is_err()
    );
}
