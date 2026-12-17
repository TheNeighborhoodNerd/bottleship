#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::db::{migrate, migrate_to};

fn before() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    migrate_to(&mut db, 93).unwrap();
    db
}

fn after(mut db: Connection) -> Features {
    migrate(&mut db).unwrap();
    Features::read(&db).unwrap()
}

#[test]
fn a_new_install_has_everything_off() {
    assert_eq!(after(before()), Features::default());
}

#[test]
fn the_floor_alone_does_not_turn_security_on() {
    let db = before();
    let rows: i64 = db
        .query_row("SELECT COUNT(*) FROM security_settings", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rows, 1);
    assert!(!after(db).security);
}

#[test]
fn features_in_use_are_kept_on() {
    let db = before();
    db.execute_batch(
        "INSERT INTO machines (id, name, allowed, made_at)
             VALUES ('machine-one', 'one', 'hostwatch,suricata', 1);
         INSERT INTO scrape_tokens (name, secret_hash, made_at)
             VALUES ('prom', zeroblob(32), 1);
         INSERT INTO pages (title, slug, body, position, created_at, updated_at)
             VALUES ('Hello', 'hello', 'Hi' || char(10) || '{{contact form}}', 1, 1, 1);",
    )
    .unwrap();
    assert_eq!(
        after(db),
        Features {
            security: true,
            metrics: true,
            git: false,
            contact: true,
            visits: false,
        }
    );
}

#[test]
fn a_machine_without_suricata_keeps_security_off() {
    let db = before();
    db.execute(
        "INSERT INTO machines (id, name, allowed, made_at)
         VALUES ('machine-one', 'one', 'hostwatch,suricatax', 1)",
        [],
    )
    .unwrap();
    assert!(!after(db).security);
}

#[test]
fn a_stored_message_keeps_contact_on() {
    let db = before();
    db.execute(
        "INSERT INTO contact_messages (page_title, body, received_at) VALUES ('p', 'b', 1)",
        [],
    )
    .unwrap();
    assert!(after(db).contact);
}

#[test]
fn writing_and_reading_agree() {
    let mut db = Connection::open_in_memory().unwrap();
    migrate(&mut db).unwrap();
    let chosen = Features {
        security: false,
        metrics: true,
        git: true,
        contact: false,
        visits: true,
    };
    chosen.write(&db).unwrap();
    assert_eq!(Features::read(&db).unwrap(), chosen);
}

#[test]
fn a_new_install_has_visit_counts_off() {
    let mut db = Connection::open_in_memory().unwrap();
    migrate(&mut db).unwrap();
    assert!(!Features::read(&db).unwrap().visits);
}

#[test]
fn an_install_that_counted_visits_keeps_them_on() {
    let mut db = Connection::open_in_memory().unwrap();
    migrate_to(&mut db, 153).unwrap();
    db.execute(
        "INSERT INTO visits_daily (day, place, path, views, signed_in, others)
         VALUES ('2026-12-01', '*', '*', 3, 0, 3)",
        [],
    )
    .unwrap();
    migrate(&mut db).unwrap();
    assert!(Features::read(&db).unwrap().visits);
}
