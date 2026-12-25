use super::*;
use ghostship_proto::{DiskRate, NetworkRate, Stats};

fn live(at_ms: i64, ready: bool, stats: Stats) -> HostLive {
    HostLive {
        at_ms,
        ready,
        stats,
        containers_every: 0,
        containers_at_ms: 0,
    }
}

fn reading_at(at: i64) -> Reading {
    reading_of(&live(at * 1000, true, Stats::default()))
}

#[test]
fn an_answer_becomes_a_reading_the_charts_already_draw() {
    let stats = Stats {
        cpu_percent: 42.5,
        memory_used: 4_000,
        memory_total: 8_000,
        memory_cache: Some(1_000),
        load: [0.5, 0.4, 0.3],
        network: vec![
            NetworkRate {
                name: "eth0".into(),
                receive: 100,
                send: 10,
                signal: None,
            },
            NetworkRate {
                name: "wlan0".into(),
                receive: 50,
                send: 5,
                signal: None,
            },
        ],
        disk_io: vec![DiskRate {
            name: "sda".into(),
            read: 7,
            write: 3,
            busy: Some(20.0),
            wait: Some(1.5),
        }],
        cpu_cores: vec![10.0, 75.0],
        ..Stats::default()
    };
    let reading = reading_of(&live(1_700_000_123_456, true, stats));
    assert_eq!(reading.at, 1_700_000_123);
    assert_eq!(reading.cpu, 42.5);
    assert_eq!(reading.load5, Some(f64::from(0.4_f32)));
    assert_eq!(reading.memory_cache, Some(1_000));
    assert_eq!(reading.cpu_cores, vec![10.0, 75.0]);
    // Whole-host totals are summed across interfaces and disks.
    assert_eq!(reading.network_total(), Some((150.0, 15.0)));
    assert_eq!(reading.disk_io_total(), Some((7.0, 3.0)));
    // None of the slow figures are in it.
    assert!(reading.drives.is_empty() && reading.container_usage.is_empty());
    assert!(reading.disks.is_empty() && reading.pools.is_empty() && reading.checks.is_empty());
}

#[test]
fn odd_figures_are_tamed() {
    let stats = Stats {
        cpu_percent: f32::NAN,
        memory_used: 9_000,
        memory_total: 8_000,
        memory_cache: Some(99_000),
        load: [f32::INFINITY, -1.0, 0.0],
        ..Stats::default()
    };
    let reading = reading_of(&live(5_000, true, stats));
    assert_eq!(reading.cpu, 0.0);
    assert_eq!(reading.memory_used, 8_000);
    assert_eq!(reading.memory_cache, Some(8_000));
    assert_eq!(reading.load1, 0.0);
    assert_eq!(reading.load5, Some(0.0));
}

#[test]
fn the_ring_holds_only_the_last_minute_and_never_a_repeated_second() {
    let mut ring = Ring::default();
    for at in 0..=100 {
        add(&mut ring, reading_at(at));
    }
    // 100 is the newest; 40 is the oldest within a minute.
    assert_eq!(ring.samples.front().map(|r| r.at), Some(40));
    assert_eq!(ring.samples.back().map(|r| r.at), Some(100));
    assert_eq!(ring.samples.len(), 61);
    // The same second again, or an older one, is not added.
    add(&mut ring, reading_at(100));
    add(&mut ring, reading_at(50));
    assert_eq!(ring.samples.len(), 61);
}

#[test]
fn only_a_ghostship_that_lists_the_view_and_allows_stats_offers_it() {
    let machine = |features: &[&str], allowed: &[&str]| crate::machines::Machine {
        id: "machine-m".into(),
        name: "box".into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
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
        features: features.iter().map(|word| (*word).to_string()).collect(),
    };
    assert!(offered(&machine(&[FEATURE_HOST_LIVE], &["stats"])));
    // An older Ghostship doesn't list it.
    assert!(!offered(&machine(&[], &["stats"])));
    // The host doesn't allow its figures.
    assert!(!offered(&machine(&[FEATURE_HOST_LIVE], &["containers"])));
}

#[test]
fn the_request_names_its_feature() {
    let request = ToGhostship::HostLive(HostLiveRequest { id: 1, at: 0 });
    assert_eq!(
        crate::machines::asks::feature_for(&request),
        Some(FEATURE_HOST_LIVE)
    );
    assert_eq!(request.id(), Some(1));
}

#[test]
fn container_figures_ride_in_the_reading_tamed_and_capped() {
    let one = |name: &str, cpu: f32| ghostship_proto::ContainerUsage {
        name: name.into(),
        cpu_percent: cpu,
        memory_used: 1,
        memory_limit: 0,
        receive: 2,
        send: 3,
        network_missing: false,
        disk_read: None,
        disk_write: None,
    };
    let mut usage = vec![one("web", 12.5), one("odd", f32::NAN), one("back", -3.0)];
    usage.extend((0..100).map(|n| one(&format!("c{n}"), 1.0)));
    let stats = Stats {
        container_usage: usage,
        ..Stats::default()
    };
    let reading = reading_of(&live(9_000, true, stats));
    assert_eq!(reading.container_usage.len(), ghostship_proto::MAX_USAGE);
    assert_eq!(reading.container_usage[0].cpu_percent, 12.5);
    assert_eq!(reading.container_usage[1].cpu_percent, 0.0);
    assert_eq!(reading.container_usage[2].cpu_percent, 0.0);
}

#[test]
fn the_page_says_how_often_containers_are_read() {
    let line = crate::machines::words::host_live_containers_every(5);
    assert!(line.contains("every 5 seconds"), "{line}");
}

fn round_of(at_ms: i64, round_at_ms: i64, cpu: f32, missing: bool) -> HostLive {
    HostLive {
        at_ms,
        ready: true,
        stats: Stats {
            container_usage: vec![ghostship_proto::ContainerUsage {
                name: "web".into(),
                cpu_percent: cpu,
                memory_used: 1,
                memory_limit: 0,
                receive: 0,
                send: 0,
                network_missing: missing,
                disk_read: None,
                disk_write: None,
            }],
            ..Stats::default()
        },
        containers_every: 1,
        containers_at_ms: round_at_ms,
    }
}

#[test]
fn a_round_read_in_a_second_already_in_the_ring_is_not_lost() {
    let mut ring = Ring::default();
    take_answer(&mut ring, &round_of(10_000, 9_900, 5.0, false), true);
    // The next ask lands in the same second and brings a new round: its
    // reading is dropped, the round must not be.
    take_answer(&mut ring, &round_of(10_400, 10_300, 7.0, false), true);
    assert_eq!(ring.samples.len(), 1);
    assert_eq!(ring.samples[0].container_usage[0].cpu_percent, 7.0);
    assert_eq!(ring.containers_at, 10_300);
    // The same round again adds nothing and takes nothing.
    take_answer(&mut ring, &round_of(11_000, 10_300, 7.0, false), true);
    assert_eq!(ring.samples.len(), 2);
    assert!(ring.samples[1].container_usage.is_empty());
    assert_eq!(ring.samples[0].container_usage[0].cpu_percent, 7.0);
}

#[test]
fn a_container_with_no_network_count_keeps_saying_so() {
    let mut ring = Ring::default();
    take_answer(&mut ring, &round_of(10_000, 9_900, 5.0, true), true);
    assert!(ring.samples[0].container_usage[0].network_missing);
}

#[test]
#[allow(clippy::unwrap_used)]
fn an_older_ghostship_has_a_count_for_every_container() {
    let usage: ghostship_proto::ContainerUsage = serde_json::from_str(
        r#"{"name":"web","cpu_percent":1.0,"memory_used":2,"memory_limit":0,"receive":3,"send":4}"#,
    )
    .unwrap();
    assert!(!usage.network_missing);
    let text = serde_json::to_string(&usage).unwrap();
    assert!(!text.contains("network_missing"), "{text}");
    // Nor disk speed: that is "not reported", not 0, and stays out of the JSON.
    assert_eq!((usage.disk_read, usage.disk_write), (None, None));
    assert!(!text.contains("disk_"), "{text}");
    let none = ghostship_proto::ContainerUsage {
        network_missing: true,
        ..usage
    };
    assert!(
        serde_json::to_string(&none)
            .unwrap()
            .contains("\"network_missing\":true")
    );
}

#[test]
fn a_line_says_not_reported_instead_of_no_traffic() {
    let one = ghostship_proto::ContainerUsage {
        name: "web".into(),
        cpu_percent: 1.0,
        memory_used: 2,
        memory_limit: 0,
        receive: 0,
        send: 0,
        network_missing: true,
        disk_read: None,
        disk_write: None,
    };
    assert!(crate::machines::words::container_usage_line(&one).contains("not reported"));
    let counted = ghostship_proto::ContainerUsage {
        network_missing: false,
        ..one
    };
    assert!(crate::machines::words::container_usage_line(&counted).contains("down 0"));
}
