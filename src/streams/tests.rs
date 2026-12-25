#![allow(clippy::unwrap_used)]
use super::*;
use read::State;

fn database() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn seen(session: &str, state: State, city: Option<&str>) -> Seen {
    Seen {
        viewing: Viewing {
            session: session.into(),
            item: "i".into(),
            title: "Pilot".into(),
            user: "maya".into(),
            device: "TV".into(),
            address: None,
            local: city.is_none(),
            state,
        },
        home: city.is_none(),
        place: city.map(|city| City {
            country: "US".into(),
            region: Some("Texas".into()),
            city: Some(city.into()),
            latitude: 32.78,
            longitude: -96.8,
        }),
    }
}

#[test]
fn a_play_is_one_row_until_the_server_stops_naming_it() {
    let db = database();
    db.execute(
        "INSERT INTO app_connections (id, name, kind, address, created_at)
         VALUES (1, 'J', 'jellyfin', 'http://jellyfin:8096', 0)",
        [],
    )
    .unwrap();
    set_on(&db, true).unwrap();
    record(&db, 1, &[seen("a", State::Playing, Some("Dallas"))], 1000).unwrap();
    record(&db, 1, &[seen("a", State::Paused, Some("Dallas"))], 1015).unwrap();
    let now = playing(&db, 1015).unwrap();
    assert_eq!(plays_since(&db, 0, None).unwrap(), 1);
    assert_eq!(now.len(), 1);
    assert_eq!(now[0].state, "paused");
    assert_eq!(now[0].city.as_deref(), Some("Dallas"));
    record(&db, 1, &[], 1030).unwrap();
    assert!(playing(&db, 1030).unwrap().is_empty());
    let cities = cities_since(&db, 0, None).unwrap();
    assert_eq!(cities.len(), 1);
    assert_eq!(cities[0].times, 1);
    // Off forgets everything.
    set_on(&db, false).unwrap();
    assert_eq!(plays_since(&db, 0, None).unwrap(), 0);
}

#[test]
fn a_place_is_written_as_far_as_it_is_known() {
    assert_eq!(
        place_words(Some("Dallas"), Some("Texas"), "US"),
        "Dallas, Texas, United States"
    );
    assert_eq!(
        place_words(Some("Osaka"), Some("Osaka"), "JP"),
        "Osaka, Japan"
    );
    assert_eq!(place_words(None, None, "FR"), "France");
}

#[test]
fn only_places_on_the_earth_are_home() {
    assert_eq!(place_of(" 45.5 ", "-122.68"), Some((45.5, -122.68)));
    assert_eq!(place_of("91", "0"), None);
    assert_eq!(place_of("0", "181"), None);
    assert_eq!(place_of("NaN", "0"), None);
}

fn event(kind: events::Kind, account: Option<i64>, at: i64) -> events::Noted {
    events::Noted {
        kind,
        from: "203.0.113.7".parse().unwrap(),
        or: None,
        times: 1,
        account,
        what: "Password".into(),
        at,
    }
}

fn dallas() -> City {
    City {
        country: "US".into(),
        region: Some("Texas".into()),
        city: Some("Dallas".into()),
        latitude: 32.78,
        longitude: -96.8,
    }
}

#[test]
fn a_busy_city_is_counted_by_the_hour_so_old_events_age_out() {
    let db = database();
    set_on(&db, true).unwrap();
    let attack = |at| (event(events::Kind::Attack, None, at), dallas());
    // Every half hour: two in each of two hours of the clock.
    events::write(
        &db,
        &[attack(1000), attack(2800), attack(4600), attack(6400)],
    )
    .unwrap();
    let mut repeated = attack(6500);
    repeated.0.times = 41;
    events::write(&db, &[repeated]).unwrap();
    let kinds = [events::Kind::Attack, events::Kind::Attack];
    let count = |since| events::places(&db, kinds, since, None).unwrap()[0].times;
    assert_eq!(count(0), 45);
    assert_eq!(count(3600), 43, "the first hour is outside the view");
    // Thirty days after the first hour began, only the second is left.
    events::sweep(&db, KEEP_DAYS * 86_400 + 10).unwrap();
    assert_eq!(count(0), 43);
}

#[test]
fn the_end_outside_the_home_networks_is_the_one_placed() {
    let home = [Network::parse("203.0.113.0/24").unwrap()];
    let between = |from: &str, or: &str| events::Noted {
        from: from.parse().unwrap(),
        or: Some(or.parse().unwrap()),
        ..event(events::Kind::Attack, None, 1000)
    };
    let kept = from_outside(
        vec![
            // A public home network first: the other end is where it came from.
            between("203.0.113.5", "198.51.100.9"),
            between("192.168.1.5", "203.0.113.5"),
        ],
        &home,
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].from, "198.51.100.9".parse::<IpAddr>().unwrap());
}

#[test]
fn events_from_one_city_are_counted_and_forgotten() {
    let db = database();
    set_on(&db, true).unwrap();
    let failed = event(events::Kind::Failed, None, 1000);
    // An account that is gone by the time its sign-in is written is left out.
    let gone = event(events::Kind::SignIn, Some(99), 1000);
    events::write(
        &db,
        &[
            (failed.clone(), dallas()),
            (failed, dallas()),
            (gone, dallas()),
        ],
    )
    .unwrap();
    let kinds = [events::Kind::SignIn, events::Kind::Failed];
    let places = events::places(&db, kinds, 0, None).unwrap();
    assert_eq!(places.len(), 1);
    assert_eq!((places[0].times, places[0].bad), (2, 2));
    assert_eq!(places[0].at, (-96.8, 32.78));
    assert_eq!(places[0].latest.len(), 1);
    let visits = [events::Kind::Visit, events::Kind::Visit];
    assert!(events::places(&db, visits, 0, None).unwrap().is_empty());
    events::sweep(&db, 1000 + 31 * 86_400).unwrap();
    assert!(events::places(&db, kinds, 0, None).unwrap().is_empty());
}
