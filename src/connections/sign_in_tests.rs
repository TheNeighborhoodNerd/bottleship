#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

const NOW: i64 = 1_800_000_000;
const HOME: &str = "http://jellyfin.lan:8096";
const MOVED: &str = "http://media.lan:8096";

fn db() -> Sql {
    let mut db = Sql::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    db.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    db
}

fn given(address: &str, key: &str) -> SignIn {
    SignIn {
        address: address.to_string(),
        before: None,
        key: key.to_string(),
    }
}

/// Every Jellyfin under Apps: its address and the key it would send.
fn apps(db: &Sql, sealer: &WidgetSealer) -> Vec<(String, Option<String>)> {
    let ids: Vec<i64> = db
        .prepare("SELECT id FROM app_connections WHERE kind = 'jellyfin' ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    ids.into_iter()
        .map(|id| {
            let (target, key) = super::super::target(db, sealer, id).unwrap().unwrap();
            (target.address.to_string(), key.unwrap())
        })
        .collect()
}

fn add(db: &Sql, address: &str) -> i64 {
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at)
         VALUES (?1, 'jellyfin', ?1, 0)",
        [address],
    )
    .unwrap();
    db.last_insert_rowid()
}

#[test]
fn what_sign_in_was_given_is_set_up_under_apps() {
    let (db, sealer) = (db(), WidgetSealer::for_tests());
    let done = keep(&db, &sealer, &given(HOME, "first"), NOW).unwrap();
    assert!(done.is_some());
    assert_eq!(
        apps(&db, &sealer),
        [(HOME.to_string(), Some("first".to_string()))]
    );
}

#[test]
fn a_new_key_replaces_the_one_at_that_address() {
    let (db, sealer) = (db(), WidgetSealer::for_tests());
    keep(&db, &sealer, &given(HOME, "first"), NOW).unwrap();
    keep(&db, &sealer, &given(HOME, "second"), NOW).unwrap();
    assert_eq!(
        apps(&db, &sealer),
        [(HOME.to_string(), Some("second".to_string()))]
    );
}

#[test]
fn a_jellyfin_set_up_elsewhere_is_left_alone() {
    let (db, sealer) = (db(), WidgetSealer::for_tests());
    add(&db, MOVED);
    let done = keep(&db, &sealer, &given(HOME, "first"), NOW).unwrap();
    assert!(done.is_none());
    assert_eq!(apps(&db, &sealer), [(MOVED.to_string(), None)]);
}

#[test]
fn a_new_sign_in_address_moves_the_app_that_had_the_old_one() {
    let (db, sealer) = (db(), WidgetSealer::for_tests());
    keep(&db, &sealer, &given(HOME, "first"), NOW).unwrap();
    let moved = SignIn {
        before: Some(HOME.to_string()),
        ..given(MOVED, "second")
    };
    keep(&db, &sealer, &moved, NOW).unwrap();
    assert_eq!(
        apps(&db, &sealer),
        [(MOVED.to_string(), Some("second".to_string()))]
    );
}

#[test]
fn an_app_with_a_confirmed_certificate_is_not_moved() {
    let (db, sealer) = (db(), WidgetSealer::for_tests());
    let id = add(&db, HOME);
    db.execute(
        "UPDATE app_connections SET certificate = zeroblob(32) WHERE id = ?1",
        [id],
    )
    .unwrap();
    let moved = SignIn {
        before: Some(HOME.to_string()),
        ..given(MOVED, "second")
    };
    assert!(keep(&db, &sealer, &moved, NOW).unwrap().is_none());
    assert_eq!(apps(&db, &sealer), [(HOME.to_string(), None)]);
}
