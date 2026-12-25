#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use ghostship_proto::updates::UpdateItem;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn item(name: &str, state: UpdateState) -> UpdateItem {
    UpdateItem {
        container: name.into(),
        image: format!("registry.example.com/{name}:1"),
        state,
        source: UpdateSource::Registry,
        can_update: state == UpdateState::Newer,
        why_not: None,
        quadlet: false,
        volumes: Vec::new(),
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
