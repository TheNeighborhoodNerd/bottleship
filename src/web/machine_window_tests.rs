use super::*;

fn machine() -> Machine {
    Machine {
        id: "machine-w".into(),
        name: "pi".into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: vec!["update".into()],
        made_at: 0,
        paired_at: Some(0),
        last_seen: None,
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        containers_problem_facts: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: Vec::new(),
    }
}

#[test]
fn times_are_read_from_the_time_box() {
    assert_eq!(minute_of("03:00"), Some(180));
    assert_eq!(minute_of("23:59"), Some(1439));
    assert_eq!(minute_of("03:00:00"), Some(180));
    assert_eq!(minute_of("24:00"), None);
    assert_eq!(minute_of("nonsense"), None);
    assert_eq!(time_text(185), "03:05");
}

#[test]
fn the_section_shows_the_window_and_the_queue() {
    let window = Window {
        days: 1 << 5,
        start_minute: 180,
        hours: 2,
    };
    let queued = vec![Queued {
        id: 7,
        container: "jellyfin".into(),
        queued_by: None,
        queued_at: 0,
        missed: true,
    }];
    let page = section(&machine(), Some(&window), &queued, &TimeZone::UTC).into_string();
    assert!(page.contains("value=\"03:00\""), "{page}");
    assert!(page.contains("id=\"window-day-5\" checked"), "{page}");
    assert!(!page.contains("id=\"window-day-0\" checked"));
    assert!(page.contains("Next window: Sat 03:00"));
    assert!(page.contains("jellyfin") && page.contains(ADMIN_MACHINES_QUEUE_CANCEL));
    assert!(page.contains(words::UPDATES_MISSED));
    assert!(page.contains(words::WINDOW_REMOVE));
    let none = section(&machine(), None, &[], &TimeZone::UTC).into_string();
    assert!(none.contains(words::WINDOW_QUEUE_NONE));
    assert!(!none.contains(words::WINDOW_REMOVE));
}
