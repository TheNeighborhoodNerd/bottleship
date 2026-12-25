#![allow(clippy::unwrap_used)]
use serde_json::json;

use super::*;

const NOW: i64 = 1_798_029_600;

fn gate() -> Zone {
    Zone {
        camera: "driveway".into(),
        zone: "gate".into(),
    }
}

fn seen(id: &str, label: &str, zones: &[&str], ended: Option<i64>) -> Sighting {
    Sighting {
        id: id.into(),
        label: label.into(),
        camera: "driveway".into(),
        zones: zones.iter().map(|zone| zone.to_string()).collect(),
        ended,
    }
}

fn database() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO app_connections (id, name, kind, address, created_at)
         VALUES (1, 'Frigate', 'frigate', 'http://frigate.lan:5000', 0);",
    )
    .unwrap();
    db
}

fn told(db: &Connection) -> Vec<String> {
    db.prepare("SELECT subject FROM event_outbox WHERE kind = 'camera_zone' ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn only_the_names_of_zones_are_read_from_the_settings() {
    let settings = json!({"cameras": {
        "driveway": {"zones": {"gate": {"coordinates": "0,0"}, "a,b": {}}},
        "garden": {"zones": {}},
        "bad/name": {"zones": {"pond": {}}},
    }});
    assert_eq!(zones_in(&settings), Some(vec![gate()]));
    assert_eq!(zones_in(&json!({"message": "no"})), None);
    assert_eq!(Zone::from_value(&gate().value()), Some(gate()));
    assert_eq!(Zone::from_value("driveway"), None);
}

#[test]
fn a_real_answer_is_read() {
    let answer: Value = serde_json::from_str(include_str!(
        "../../tests/data/integrations/frigate-events.json"
    ))
    .unwrap();
    let all = sightings(&answer).unwrap();
    assert_eq!(all[0].label, "cat");
    assert!(all[0].zones.contains(&"gate".to_string()));
    assert_eq!(all[0].ended, Some(1_798_029_524));
}

#[test]
fn a_sighting_is_told_once_and_the_past_never() {
    let db = database();
    let mut hour = VecDeque::new();
    assert!(pick(&db, 1, &[gate()]).unwrap());
    assert!(!pick(&db, 1, &[gate()]).unwrap());
    let first = [seen("a", "person", &["gate"], None)];
    note(&db, 1, &first, &mut hour, NOW).unwrap();
    assert!(told(&db).is_empty(), "there before the zone was watched");
    let more = [
        seen("b", "cat", &["gate"], None),
        seen("c", "dog", &["pond"], None),
        seen("d", "car", &["gate"], Some(NOW - OLD_NEWS - 1)),
        first[0].clone(),
    ];
    note(&db, 1, &more, &mut hour, NOW + 30).unwrap();
    note(&db, 1, &more, &mut hour, NOW + 60).unwrap();
    assert_eq!(told(&db), ["Cat in gate (driveway)"]);
}

#[test]
fn a_zone_waits_between_alerts() {
    let db = database();
    let mut hour = VecDeque::new();
    pick(&db, 1, &[gate()]).unwrap();
    note(&db, 1, &[], &mut hour, NOW).unwrap();
    let one = seen("a", "person", &["gate"], None);
    let two = seen("b", "cat", &["gate"], None);
    let three = seen("c", "dog", &["gate"], None);
    note(&db, 1, std::slice::from_ref(&one), &mut hour, NOW + 1).unwrap();
    note(&db, 1, &[two.clone(), one.clone()], &mut hour, NOW + 60).unwrap();
    assert_eq!(told(&db).len(), 1);
    note(&db, 1, &[three, two, one], &mut hour, NOW + 1 + ZONE_WAIT).unwrap();
    assert_eq!(
        told(&db),
        ["Person in gate (driveway)", "Dog in gate (driveway)"]
    );
}

#[test]
fn at_most_ten_an_hour_are_told() {
    let db = database();
    let mut hour = VecDeque::new();
    pick(&db, 1, &[gate()]).unwrap();
    note(&db, 1, &[], &mut hour, NOW).unwrap();
    for turn in 1..=12 {
        let id = turn.to_string();
        let at = NOW + turn * ZONE_WAIT;
        note(
            &db,
            1,
            &[seen(&id, "person", &["gate"], None)],
            &mut hour,
            at,
        )
        .unwrap();
        // The zone's own wait alone would let 12 through.
        assert_eq!(told(&db).len() as i64, turn.min(10));
    }
    assert!(told(&db)[9].ends_with(LAST_THIS_HOUR));
}

#[test]
fn removing_the_connection_removes_its_zones() {
    let db = database();
    pick(&db, 1, &[gate()]).unwrap();
    db.execute("DELETE FROM app_connections WHERE id = 1", [])
        .unwrap();
    assert!(picked(&db, 1).unwrap().is_empty());
}

#[test]
fn each_zone_is_asked_for_once() {
    let mut other = gate();
    other.camera = "garden".into();
    let mut spaced = gate();
    spaced.zone = "left side".into();
    assert_eq!(
        question(&[gate(), other, spaced], NOW),
        "/api/events?include_thumbnails=0&limit=100&after=1798026000&zones=gate,left%20side"
    );
}
