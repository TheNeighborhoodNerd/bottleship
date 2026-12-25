#![allow(clippy::unwrap_used)]
use super::*;

fn stats(json: &str) -> ContainerStatsResponse {
    serde_json::from_str(json).unwrap()
}

const FIRST: &str = r#"{
 "read": "2026-12-13T22:00:00Z",
 "cpu_stats": {"cpu_usage": {"total_usage": 2000000000}, "system_cpu_usage": 90000000000, "online_cpus": 4},
 "precpu_stats": {"cpu_usage": {"total_usage": 1000000000}, "system_cpu_usage": 80000000000, "online_cpus": 4},
 "memory_stats": {"usage": 1000000, "limit": 8000000},
 "networks": {"eth0": {"rx_bytes": 1000, "tx_bytes": 100}},
 "blkio_stats": {"io_service_bytes_recursive": [{"op": "read", "value": 4096}, {"op": "write", "value": 0}]},
 "pids_stats": {"current": 3}}"#;
const SECOND: &str = r#"{
 "read": "2026-12-13T22:00:02Z",
 "cpu_stats": {"cpu_usage": {"total_usage": 3000000000}, "system_cpu_usage": 100000000000, "online_cpus": 4},
 "precpu_stats": {"cpu_usage": {"total_usage": 2000000000}, "system_cpu_usage": 90000000000, "online_cpus": 4},
 "memory_stats": {"usage": 2000000, "limit": 8000000},
 "networks": {"eth0": {"rx_bytes": 3000, "tx_bytes": 600}},
 "blkio_stats": {"io_service_bytes_recursive": [{"op": "Read", "value": 12288}, {"op": "Write", "value": 2048}]},
 "pids_stats": {"current": 5}}"#;

#[test]
fn live_stats_come_from_two_samples() {
    let live = live_from("web", true, &stats(FIRST), &stats(SECOND), 2, 7).unwrap();
    assert_eq!(live.at, 7);
    assert_eq!(live.usage.name, "web");
    assert_eq!((live.usage.receive, live.usage.send), (1000, 250));
    assert_eq!((live.block_read, live.block_write), (4096, 1024));
    assert_eq!(live.pids, 5);
    assert_eq!(live.usage.memory_used, 2_000_000);
    assert!(live.network_reported);
    // 1e9 ns of processor time over the 2 s between the answers' read times.
    assert!(
        (live.usage.cpu_percent - 50.0).abs() < 0.01,
        "{}",
        live.usage.cpu_percent
    );
}

#[test]
fn stats_answer_refused_when_stopped() {
    let refused = live_from("web", false, &stats(FIRST), &stats(SECOND), 1, 0);
    assert_eq!(refused, Err("not running".to_owned()));
}

#[test]
fn stats_without_network_numbers_say_so() {
    let quiet = SECOND.replace(
        r#""networks": {"eth0": {"rx_bytes": 3000, "tx_bytes": 600}},"#,
        "",
    );
    let live = live_from("web", true, &stats(FIRST), &stats(&quiet), 1, 0).unwrap();
    assert!(!live.network_reported);
    assert_eq!((live.usage.receive, live.usage.send), (0, 0));
    let empty = SECOND.replace(r#"{"eth0": {"rx_bytes": 3000, "tx_bytes": 600}}"#, "{}");
    assert!(
        !live_from("web", true, &stats(FIRST), &stats(&empty), 1, 0)
            .unwrap()
            .network_reported
    );
}

/// Against a real engine with made-up containers:
/// `GHOSTSHIP_REAL_SOCKET=/path/podman.sock LIVE_CONTAINER=web cargo test -p ghostship-engine -- --ignored one_container`.
#[tokio::test]
#[ignore = "needs a real socket and a running container"]
async fn one_container_is_measured_live() {
    let socket = std::env::var("GHOSTSHIP_REAL_SOCKET").unwrap();
    let name = std::env::var("LIVE_CONTAINER").unwrap();
    let docker = crate::containers::connect(&socket).unwrap();
    let target = crate::containers::find(&docker, &name).await.unwrap();
    let live = live(&docker, &target).await.unwrap();
    println!("{live:?}");
    assert!(live.usage.memory_used > 0);
    if std::env::var("LIVE_ONE_CORE").is_ok() {
        let share = live.usage.cpu_percent;
        let first = sample(&one_stats(&docker, &target.id).await.unwrap()).unwrap();
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let later = sample(&one_stats(&docker, &target.id).await.unwrap()).unwrap();
        let round = round_share(&first, &later, 2);
        println!("first round {} then {round}", first.cpu_percent);
        assert!(
            (80.0..=120.0).contains(&round),
            "sampler rounds read {round}"
        );
        assert!(
            (80.0..=120.0).contains(&share),
            "a one-core loop reads {share}, not about 100"
        );
    }
    assert!(
        live.usage.cpu_percent > 1.0,
        "a busy container reads as busy"
    );
}

#[test]
fn cpu_is_time_over_time_not_dockers_formula() {
    // Podman's system counter moves with the machine's busy time only; the
    // container used one whole core for the second between the answers.
    let a = stats(
        r#"{"read": "2026-12-13T22:00:00Z", "cpu_stats": {"cpu_usage": {"total_usage": 5000000000}, "system_cpu_usage": 10000000000, "online_cpus": 16}}"#,
    );
    let b = stats(
        r#"{"read": "2026-12-13T22:00:01Z", "cpu_stats": {"cpu_usage": {"total_usage": 6000000000}, "system_cpu_usage": 14200000000, "online_cpus": 16}}"#,
    );
    let share = cpu_between(&a, &b, 9);
    assert!((share - 100.0).abs() < 0.01, "{share}");
    let no_times =
        stats(r#"{"cpu_stats": {"cpu_usage": {"total_usage": 6000000000}, "online_cpus": 16}}"#);
    let first =
        stats(r#"{"cpu_stats": {"cpu_usage": {"total_usage": 5000000000}, "online_cpus": 16}}"#);
    assert!(
        (cpu_between(&first, &no_times, 2) - 50.0).abs() < 0.01,
        "falls back to seconds"
    );
}

#[test]
fn rounds_measure_podman_right() {
    // Podman: no previous sample in the answer, machine count = busy time.
    let first = stats(
        r#"{"read": "2026-12-13T22:00:00Z", "cpu_stats": {"cpu_usage": {"total_usage": 5000000000}, "system_cpu_usage": 10000000000, "online_cpus": 16}, "precpu_stats": {"cpu_usage": {"total_usage": 0}}}"#,
    );
    let later = stats(
        r#"{"read": "2026-12-13T22:00:15Z", "cpu_stats": {"cpu_usage": {"total_usage": 20000000000}, "system_cpu_usage": 73000000000, "online_cpus": 16}, "precpu_stats": {"cpu_usage": {"total_usage": 0}}}"#,
    );
    let (a, b) = (sample(&first).unwrap(), sample(&later).unwrap());
    assert_eq!(a.cpu_percent, 0.0, "no previous sample: no guess");
    let share = round_share(&a, &b, 99);
    assert!(
        (share - 100.0).abs() < 0.01,
        "15 s of processor in 15 s is one core: {share}"
    );
}

#[test]
fn rates_use_the_read_stamps_not_the_seconds_asked() {
    // Asked one second apart, but Docker's one-shot answer took its own
    // second: the stamps say two, and the rate follows them.
    let live = live_from("web", true, &stats(FIRST), &stats(SECOND), 1, 0).unwrap();
    assert_eq!((live.usage.receive, live.usage.send), (1000, 250));
    assert_eq!((live.block_read, live.block_write), (4096, 1024));
    assert_eq!(rate(0, 3000, 1_500_000_000), 2000);
    assert_eq!(rate(500, 100, 1_000_000_000), 0, "a counter that went back");
    assert_eq!(wall_between(None, Some(5), 3), 3_000_000_000);
    assert_eq!(
        wall_between(Some(9), Some(5), 2),
        2_000_000_000,
        "stamps going back"
    );
}
