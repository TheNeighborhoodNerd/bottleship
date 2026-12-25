#![allow(clippy::unwrap_used)]
use super::*;

const DAY: i64 = 86_400;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn account(db: &Connection, id: i64) {
    db.execute(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES (?1, ?2, ?2, 'x', 'member', 0)",
        params![id, format!("person{id}")],
    )
    .unwrap();
}

fn seen() -> Seen {
    Seen {
        device: "Firefox on Linux".to_string(),
        app: "Password",
        country: Some("NL".to_string()),
    }
}

fn address() -> IpAddr {
    "192.0.2.10".parse().unwrap()
}

#[test]
fn a_sign_in_keeps_address_device_app_and_country() {
    let db = db();
    account(&db, 1);
    note(&db, 1, address(), &seen(), 100).unwrap();
    assert_eq!(
        of(&db, 1).unwrap(),
        vec![Place {
            at: 100,
            address: Some("192.0.2.10".to_string()),
            device: Some("Firefox on Linux".to_string()),
            app: Some("Password".to_string()),
            country: Some("NL".to_string()),
        }]
    );
}

#[test]
fn the_full_address_is_gone_after_30_days_and_the_country_stays() {
    let db = db();
    account(&db, 1);
    note(&db, 1, address(), &seen(), 0).unwrap();
    assert_eq!(sweep(&db, 29 * DAY).unwrap(), (0, 0));
    assert_eq!(sweep(&db, 31 * DAY).unwrap(), (1, 0));
    let kept = of(&db, 1).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (&kept[0].address, &kept[0].device, &kept[0].app),
        (&None, &None, &None)
    );
    assert_eq!(kept[0].country.as_deref(), Some("NL"));
    // Sweeping again blanks nothing more.
    assert_eq!(sweep(&db, 32 * DAY).unwrap(), (0, 0));
}

#[test]
fn the_country_is_gone_after_365_days() {
    let db = db();
    account(&db, 1);
    note(&db, 1, address(), &seen(), 0).unwrap();
    assert_eq!(sweep(&db, 364 * DAY).unwrap().1, 0);
    assert_eq!(sweep(&db, 366 * DAY).unwrap().1, 1);
    assert!(of(&db, 1).unwrap().is_empty());
}

#[test]
fn an_admin_may_shorten_but_not_lengthen() {
    let db = db();
    account(&db, 1);
    assert_eq!(limits(&db).unwrap(), (30, 365));
    assert_eq!(set_limits(&db, 31, 365).unwrap(), Err(Refused::FullTooLong));
    assert_eq!(
        set_limits(&db, 30, 366).unwrap(),
        Err(Refused::PlaceTooLong)
    );
    assert_eq!(set_limits(&db, 0, 10).unwrap(), Err(Refused::NotADay));
    assert_eq!(
        set_limits(&db, 20, 10).unwrap(),
        Err(Refused::PlaceShorterThanFull)
    );
    assert_eq!(limits(&db).unwrap(), (30, 365), "refusals change nothing");
    assert_eq!(set_limits(&db, 7, 90).unwrap(), Ok(()));
    note(&db, 1, address(), &seen(), 0).unwrap();
    assert_eq!(sweep(&db, 8 * DAY).unwrap(), (1, 0));
    assert_eq!(sweep(&db, 91 * DAY).unwrap(), (0, 1));
}

#[test]
fn a_member_sees_only_their_own_places() {
    let db = db();
    account(&db, 1);
    account(&db, 2);
    note(&db, 1, address(), &seen(), 5).unwrap();
    assert_eq!(of(&db, 1).unwrap().len(), 1);
    assert!(of(&db, 2).unwrap().is_empty());
}

#[test]
fn deleting_an_account_deletes_its_places() {
    let db = db();
    db.execute("PRAGMA foreign_keys = ON", []).unwrap();
    account(&db, 1);
    note(&db, 1, address(), &seen(), 5).unwrap();
    db.execute("DELETE FROM accounts WHERE id = 1", []).unwrap();
    let left: i64 = db
        .query_row("SELECT COUNT(*) FROM member_places", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn somewhere_new_is_judged_by_what_is_kept_and_nothing_more() {
    let db = db();
    account(&db, 1);
    account(&db, 2);
    let away: IpAddr = "203.0.113.50".parse().unwrap();
    let new = |from, country| is_new(&db, 1, from, Some(country)).unwrap();
    assert!(!new(address(), "NL"), "the first sign-in");
    note(&db, 1, address(), &seen(), 0).unwrap();
    assert!(!new(address(), "NL"));
    assert!(new(away, "NL"));
    note(&db, 2, away, &seen(), 0).unwrap();
    assert!(new(away, "NL"), "someone else was there, not this person");
    // A phone gets another address of the same line every day.
    let home6 = |end: &str| format!("2001:db8:1:2::{end}").parse::<IpAddr>().unwrap();
    note(&db, 1, home6("a"), &seen(), 0).unwrap();
    assert!(!new(home6("b"), "NL"));
    // The addresses are blanked: only another country is new.
    sweep(&db, 31 * DAY).unwrap();
    assert!(!new(away, "NL"));
    assert!(new(away, "DE"));
    assert!(!is_new(&db, 1, away, None).unwrap());
}
