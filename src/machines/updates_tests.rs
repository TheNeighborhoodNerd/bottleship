#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use ghostship_proto::updates::{Change, UpdateItem};

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn item(name: &str, state: UpdateState) -> UpdateItem {
    UpdateItem {
        change: None,
        container: name.into(),
        image: format!("registry.example.com/{name}:1"),
        state,
        source: UpdateSource::Registry,
        can_update: state == UpdateState::Newer,
        why_not: None,
        quadlet: false,
        volumes: Vec::new(),
        version: None,
    }
}

fn report(items: Vec<UpdateItem>, checked_at: i64) -> UpdateReport {
    UpdateReport {
        at: checked_at,
        checked_at,
        items,
        podman_error: None,
    }
}

#[test]
fn an_empty_report_does_not_make_the_same_updates_news_again() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
    crate::alerts::test_place(&db, "app_updates");
    let day = 24 * 60 * 60;
    for (items, at) in [
        (vec![item("web", UpdateState::Newer)], day),
        (Vec::new(), 2 * day),
        (vec![item("web", UpdateState::Newer)], 3 * day),
    ] {
        store(&db, &id, &report(items, at), at).unwrap();
    }
    let told: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM event_outbox WHERE kind = 'app_updates'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(told, 1);
}

#[test]
fn a_new_report_replaces_the_old_rows() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
    store(
        &db,
        &id,
        &report(
            vec![
                item("web", UpdateState::Newer),
                item("db", UpdateState::Current),
            ],
            10,
        ),
        100,
    )
    .unwrap();
    assert_eq!(all(&db).unwrap().len(), 2);
    let mut newer = item("web", UpdateState::Newer);
    newer.volumes = vec!["paperless_data".into()];
    newer.why_not = Some("pinned to one exact image".into());
    store(&db, &id, &report(vec![newer], 20), 100).unwrap();
    let rows = all(&db).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].machine_name, "media-box");
    assert_eq!(rows[0].volumes, ["paperless_data"]);
    assert_eq!(
        rows[0].why_not.as_deref(),
        Some("pinned to one exact image")
    );
    assert_eq!(checked_at(&rows).get(&id), Some(&20));
}

#[test]
fn a_time_from_the_future_is_now() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
    store(
        &db,
        &id,
        &report(vec![item("web", UpdateState::Current)], 9_999),
        100,
    )
    .unwrap();
    assert_eq!(all(&db).unwrap()[0].checked_at, 100);
}

#[test]
fn removing_a_machine_removes_its_rows() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
    store(
        &db,
        &id,
        &report(vec![item("web", UpdateState::Newer)], 10),
        100,
    )
    .unwrap();
    crate::machines::remove(&db, &id).unwrap();
    assert!(all(&db).unwrap().is_empty());
}

#[test]
fn long_text_is_cut_to_the_tables_limits() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
    let mut long = item(&"c".repeat(400), UpdateState::Unknown);
    long.image = "i".repeat(900);
    long.why_not = Some("w".repeat(900));
    store(&db, &id, &report(vec![long], 10), 100).unwrap();
    let row = &all(&db).unwrap()[0];
    assert_eq!(row.container.chars().count(), 128);
    assert_eq!(row.image.chars().count(), 300);
    assert_eq!(row.why_not.as_ref().unwrap().chars().count(), 300);
}

#[test]
fn what_the_images_say_is_kept_only_when_it_reads_as_such() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "media-box", 0).unwrap().unwrap();
    let mut good = item("good", UpdateState::Newer);
    good.change = Some(Change {
        have: Some("1.0".into()),
        will: Some("2.0".into()),
        built: Some("2026-12-03".into()),
        project: Some("https://github.com/example/good".into()),
    });
    let mut odd = item("odd", UpdateState::Newer);
    odd.change = Some(Change {
        have: Some("   ".into()),
        will: Some(["2.0", "\u{7}", &"x".repeat(200)].concat()),
        built: Some("yesterday!".into()),
        project: Some("javascript:alert(1)".into()),
    });
    let mut posing = item("posing", UpdateState::Newer);
    posing.change = Some(Change {
        project: Some("https://github.com@elsewhere.example/a/b".into()),
        ..Change::default()
    });
    let mut slashed = item("slashed", UpdateState::Newer);
    slashed.change = Some(Change {
        project: Some(r"https://elsewhere.example\.github.com/a".into()),
        ..Change::default()
    });
    store(
        &db,
        &id,
        &report(vec![good.clone(), odd, posing, slashed], 10),
        100,
    )
    .unwrap();
    let rows = all(&db).unwrap();
    assert_eq!(rows[2].change.project, None);
    assert_eq!(rows[3].change.project, None);
    assert_eq!(Some(rows[0].change.clone()), good.change);
    let odd = &rows[1].change;
    assert_eq!(odd.have, None);
    assert!(odd.will.as_ref().unwrap().starts_with("2.0x"));
    assert!(odd.will.as_ref().unwrap().chars().count() <= 64);
    assert_eq!((&odd.built, &odd.project), (&None, &None));
}

#[test]
fn podman_error_is_kept_for_its_machine() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "podman-box", 0).unwrap().unwrap();
    let mut failed = report(vec![item("web", UpdateState::Newer)], 10);
    failed.podman_error = Some("no PODMAN_SYSTEMD_UNIT label found".into());
    store(&db, &id, &failed, 100).unwrap();
    assert_eq!(
        podman_error(&id).as_deref(),
        Some("no PODMAN_SYSTEMD_UNIT label found")
    );
    // The registry rows stay.
    assert_eq!(all(&db).unwrap().len(), 1);
    store(&db, &id, &report(Vec::new(), 11), 100).unwrap();
    assert_eq!(podman_error(&id), None);
}
