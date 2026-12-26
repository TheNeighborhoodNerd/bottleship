#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn pair() -> Pair {
    Pair {
        warning: 80.0,
        critical: 90.0,
    }
}

#[test]
fn a_number_is_judged_by_the_machines_own_limits() {
    assert_eq!(Level::of(79.9, pair()), Level::Ok);
    assert_eq!(Level::of(80.0, pair()), Level::Warning);
    assert_eq!(Level::of(95.0, pair()), Level::Critical);
}

#[test]
fn a_ring_always_says_it_in_words_and_a_shape() {
    let ok = ring("CPU", Some(40.0), " %", Level::Ok, None).into_string();
    assert!(ok.contains("\u{25cf} OK") && ok.contains("40 %"), "{ok}");
    assert!(
        ok.contains("</circle><text") || ok.contains("</circle>"),
        "circles are closed: {ok}"
    );
    let hot = ring("Disk", Some(87.0), " %", Level::Critical, None).into_string();
    assert!(hot.contains("\u{25b2} Critical"), "{hot}");
    // Not known is never 0 % and never "OK", whatever level was given.
    let none = ring("Temp", None, " \u{b0}C", Level::Ok, None).into_string();
    assert!(none.contains("Not known") && !none.contains("OK"), "{none}");
    assert!(!none.contains("ring-fill"), "no level is drawn: {none}");
    // A number past 100 never draws past the ring.
    let big = ring("Disk", Some(140.0), " %", Level::Critical, None).into_string();
    assert!(big.contains("100.0 0.0"), "{big}");
    // The step a dial's hand points at: whole, kept to 0..100, none unknown.
    assert!(ok.contains(r#"data-value="40""#), "{ok}");
    assert!(big.contains(r#"data-value="100""#), "{big}");
    assert!(!none.contains("data-value"), "{none}");
    let part = ring("CPU", Some(66.6), " %", Level::Ok, None).into_string();
    assert!(part.contains(r#"data-value="67""#), "{part}");
}

#[test]
fn the_busy_strip_has_a_block_for_each_hour() {
    let mut hours = vec![None; 24];
    hours[23] = Some(80.0);
    hours[22] = Some(20.0);
    let strip = busy_strip(&hours).into_string();
    assert_eq!(strip.matches("<rect").count(), 24);
    assert!(strip.matches("</rect>").count() == 24, "{strip}");
    assert!(
        strip.contains(r#"x="23""#) && strip.contains(r#"x="5""#),
        "{strip}"
    );
    assert!(strip.contains("average 50 %, busiest hour 80 %"), "{strip}");
    let empty = busy_strip(&vec![None; 24]).into_string();
    assert!(empty.contains("No readings"), "{empty}");
}

fn reading(at: i64, cpu: f64) -> Reading {
    Reading {
        at,
        cpu,
        memory_used: 0,
        memory_total: 0,
        load1: 0.0,
        load5: None,
        load15: None,
        memory_cache: None,
        uptime: 0,
        disks: vec![],
        temperatures: vec![],
        gpus: vec![],
        drives: vec![],
        drives_read: None,
        swap_used: 0,
        swap_total: 0,
        network: vec![],
        disk_io: vec![],
        container_usage: vec![],
        cpu_cores: vec![],
        fans: vec![],
        batteries: vec![],
        pools: vec![],
        checks: vec![],
        updates: None,
        totals: None,
    }
}

#[test]
fn readings_land_in_their_hour_and_old_ones_are_left_out() {
    let now = 1_000_000;
    let hours = hourly(
        &[
            reading(now - 10, 10.0),
            reading(now - 20, 30.0),
            reading(now - 3_700, 50.0),
            reading(now - 25 * 3_600, 99.0),
            reading(now + 500, 99.0),
        ],
        now,
    );
    assert_eq!(hours.len(), 24);
    assert_eq!(hours[23], Some(20.0));
    assert_eq!(hours[22], Some(50.0));
    assert_eq!(hours[0], None);
}

#[test]
fn a_quiet_machine_shows_no_live_numbers() {
    let mut r = reading(10, 55.0);
    r.disks = vec![ghostship_proto::Disk {
        name: "/".into(),
        used: 87,
        total: 100,
    }];
    let live = Numbers::of(Some(&r), true);
    assert_eq!((live.cpu, live.disk), (Some(55.0), Some(87.0)));
    let quiet = Numbers::of(Some(&r), false);
    assert_eq!((quiet.cpu, quiet.disk, quiet.heat), (None, None, None));
}

#[test]
fn a_quiet_machine_is_said_in_words() {
    assert_eq!(words::ago(30), "a minute");
    assert_eq!(words::ago(600), "10 minutes");
    assert_eq!(words::ago(7_200), "2 hours");
    assert_eq!(words::ago(3 * 86_400), "3 days");
}

#[test]
fn containers_count_running_stopped_and_problems() {
    let make = |name: &str, state: &str, health: Option<&str>| Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: name.into(),
        image: String::new(),
        state: state.into(),
        status: String::new(),
        health: health.map(str::to_string),
        ports: vec![],
    };
    let all = [
        make("a", words::TILE_RUNNING, None),
        make("b", words::TILE_RUNNING, Some("unhealthy")),
        make("c", "exited", None),
    ];
    assert_eq!(container_counts(&all), (3, 2, 1, 1));
    assert_eq!(
        words::container_summary(3, 2, 1, 1),
        "3 containers: 2 running, 1 stopped, 1 problem"
    );
}

#[test]
fn stopping_on_purpose_reads_as_stopped_and_other_codes_as_an_error() {
    use crate::web::pieces::chips::State;
    for code in [0, 137, 143] {
        let status = format!("Exited ({code}) 3 weeks ago");
        assert_eq!(
            state_of("exited", &status, None, false),
            (State::Stopped, words::STATE_STOPPED),
            "{code}"
        );
        assert_eq!(
            words::state_pill_look("exited", &status, None, false),
            "quiet",
            "{code}"
        );
    }
    assert_eq!(
        state_of("exited", "Exited (1) 3 weeks ago", None, false),
        (State::Warning, words::STATE_FAILED)
    );
    assert_eq!(
        words::state_pill_look("exited", "Exited (1) 3 weeks ago", None, false),
        "down"
    );
}

#[test]
fn a_137_the_engine_calls_out_of_memory_is_an_error_everywhere() {
    use crate::web::pieces::chips::State;
    let status = "Exited (137) 2 hours ago";
    assert_eq!(
        state_of("exited", status, None, true),
        (State::Warning, words::STATE_OOM)
    );
    assert_eq!(
        state_of("exited", status, None, false).1,
        words::STATE_STOPPED
    );
    // Other codes do not depend on the flag.
    assert_eq!(
        state_of("exited", "Exited (1) 2 hours ago", None, true).1,
        words::STATE_OOM
    );
    assert_eq!(
        state_of("exited", "Exited (0) 2 hours ago", None, true).1,
        words::STATE_STOPPED
    );
}

#[test]
fn a_container_the_engine_is_still_stopping_shows_only_that_word() {
    use crate::web::pieces::chips::State;
    // By its state, or by its status text while the state has not caught up.
    for (state, status, word) in [
        ("stopping", "Stopping", words::STATE_STOPPING),
        ("exited", "Stopping", words::STATE_STOPPING),
        ("removing", "Removing", words::STATE_REMOVING),
        (
            "restarting",
            "Restarting (1) 2 seconds ago",
            words::STATE_RESTARTING,
        ),
    ] {
        assert_eq!(
            state_of(state, status, None, false),
            (State::Warning, word),
            "{state}"
        );
        assert_eq!(in_progress(state, status), Some(word), "{state}");
    }
    // A running container, and a finished one, are not "in progress".
    assert_eq!(in_progress("running", "Up 3 hours"), None);
    assert_eq!(in_progress("exited", "Exited (0) 3 weeks ago"), None);
}
