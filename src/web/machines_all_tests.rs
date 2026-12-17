#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

#[test]
fn an_unknown_part_is_the_machines_tab() {
    assert_eq!(Top::from_key("nonsense"), Top::Machines);
    for top in Top::ALL {
        assert_eq!(Top::from_key(top.key()), top);
    }
}

#[test]
fn the_busiest_three_hours_may_wrap_past_midnight() {
    let mut times = vec![Some(5.0); 24];
    times[23] = Some(90.0);
    times[0] = Some(95.0);
    times[1] = Some(80.0);
    assert_eq!(busiest_window(&times), Some(23));
}

#[test]
fn too_few_hours_say_nothing() {
    let mut times = vec![None; 24];
    times[3] = Some(50.0);
    assert_eq!(busiest_window(&times), None);
}

#[test]
fn hours_are_read_in_the_sites_own_time_zone() {
    let reading = |at| crate::machines::Reading {
        at,
        cpu: 50.0,
        memory_used: 0,
        memory_total: 0,
        load1: 0.0,
        uptime: 0,
        disks: Vec::new(),
        temperatures: Vec::new(),
        gpus: Vec::new(),
        drives: Vec::new(),
        swap_used: 0,
        swap_total: 0,
        network: Vec::new(),
        disk_io: Vec::new(),
        container_usage: Vec::new(),
        cpu_cores: Vec::new(),
        fans: Vec::new(),
        batteries: Vec::new(),
        pools: Vec::new(),
        checks: Vec::new(),
        updates: None,
    };
    // 03:00 UTC is 20:00 the evening before in Los Angeles (UTC-7 or -8).
    let at = 1_800_000_000 - 1_800_000_000 % 86_400 + 3 * 3600;
    let utc = hour_of_day(&[reading(at)], &jiff::tz::TimeZone::UTC);
    assert!(utc[3].is_some());
    let la = hour_of_day(
        &[reading(at)],
        &jiff::tz::TimeZone::get("America/Los_Angeles").unwrap(),
    );
    assert!(la[3].is_none() && (la[19].is_some() || la[20].is_some()));
}

#[test]
fn search_finds_by_name_image_or_machine_ignoring_case() {
    let machine = |name: &str| crate::machines::Machine {
        id: "machine-0001".into(),
        name: name.into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: Vec::new(),
        made_at: 0,
        paired_at: None,
        last_seen: None,
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: Vec::new(),
    };
    let container = ghostship_proto::Container {
        protected: false,
        labels: Vec::new(),
        name: "Jellyfin".into(),
        image: "ghcr.io/jellyfin/jellyfin".into(),
        state: "running".into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
    };
    let media = machine("Media box");
    assert!(matches("JELLY", &media, &container));
    assert!(matches("ghcr", &media, &container));
    assert!(matches("media", &media, &container));
    assert!(matches("  ", &media, &container));
    assert!(!matches("sonarr", &media, &container));
}

#[test]
fn the_words_for_a_full_disk_are_plain() {
    assert_eq!(words::full_in(0), "full now");
    assert_eq!(words::full_in(9), "full in about 9 days");
    assert_eq!(words::full_in(35), "full in about 5 weeks");
    assert_eq!(words::clock_hour(0), "12 AM");
    assert_eq!(words::clock_hour(19), "7 PM");
    assert_eq!(words::busy_window(19), "Busiest around 7 PM to 10 PM");
}

#[test]
fn a_state_pill_says_its_word_and_looks_like_what_it_means() {
    // The exit code is part of the word, and a failing one looks down.
    assert_eq!(
        words::state_pill_words("exited", "Exited (137) 2 hours ago", None),
        "exited (137)"
    );
    assert_eq!(
        words::state_pill_look("exited", "Exited (137) 2 hours ago", None),
        "down"
    );
    // Stopped on purpose is quiet, not an alarm.
    assert_eq!(
        words::state_pill_look("exited", "Exited (0) 2 hours ago", None),
        "quiet"
    );
    assert_eq!(words::state_pill_look("running", "Up 3 hours", None), "up");
    assert_eq!(
        words::state_pill_look("running", "Up 3 hours", Some("unhealthy")),
        "down"
    );
    assert_eq!(
        words::state_pill_words("running", "Up 3 hours", Some("healthy")),
        "running (healthy)"
    );
    assert_eq!(words::state_pill_look("created", "", None), "quiet");
}

#[test]
fn ports_are_shown_in_few_words() {
    assert_eq!(words::port_short("0.0.0.0:8585->8585/tcp"), ":8585");
    assert_eq!(words::port_short("0.0.0.0:8080->80/tcp"), ":8080->80");
    assert_eq!(
        words::port_short("10.0.0.5:8586->8586/tcp"),
        "10.0.0.5:8586"
    );
    assert_eq!(words::port_short("[::]:7000->7000/tcp"), ":7000");
    assert_eq!(words::port_short("8080/tcp"), "8080");
}

#[test]
fn a_rack_plate_covers_its_units_from_the_bottom() {
    // Unit 1 is the bottom of a 12 unit rack, so it is the last grid row.
    assert_eq!(words::rack_rows(12, 1, 1), "rack-at-12 rack-span-1");
    // Units 1 and 2 are the bottom two rows: they start on row 11.
    assert_eq!(words::rack_rows(12, 1, 2), "rack-at-11 rack-span-2");
    assert_eq!(words::rack_rows(12, 12, 1), "rack-at-1 rack-span-1");
}
