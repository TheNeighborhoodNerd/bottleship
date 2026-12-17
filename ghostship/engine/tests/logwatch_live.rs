//! C6 live check: the alert rules on a real engine. Ignored unless asked for, with
//! `GHOSTSHIP_TEST_SOCKET` set to a Docker or Podman socket holding the Dozzle study's made-up
//! containers: `trace` writes an ERROR and a stack trace,
//! `chatter` slow-query warnings on stderr, `cpuhog` keeps 60 % of a core busy, `worker` is
//! restarted here. Never point it at real containers: it restarts `worker`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ghostship_engine::logwatch;
use ghostship_proto::FromGhostship;
use ghostship_proto::alerts::{
    EventName, EventRule, LogLevel, LogRule, MetricRule, Pick, Stream, TextMatch, WatchRules,
};

fn by_name(name: &str) -> Pick {
    Pick {
        name_contains: Some(name.into()),
        ..Pick::default()
    }
}

fn rules() -> WatchRules {
    WatchRules {
        at: 0,
        logs: vec![
            LogRule {
                id: 1,
                name: "trace errors".into(),
                pick: by_name("trace"),
                levels: vec![LogLevel::Error],
                text: None,
                stream: None,
                cooldown_s: 3600,
            },
            LogRule {
                id: 2,
                name: "slow queries".into(),
                pick: by_name("chatter"),
                levels: vec![],
                text: Some(TextMatch {
                    text: r"took \d+ms".into(),
                    regex: true,
                }),
                stream: Some(Stream::Err),
                cooldown_s: 3600,
            },
        ],
        events: vec![EventRule {
            id: 3,
            name: "worker stops".into(),
            pick: by_name("worker"),
            events: vec![EventName::Die, EventName::Restart],
            cooldown_s: 0,
        }],
        metrics: vec![MetricRule {
            id: 4,
            name: "busy".into(),
            pick: by_name("cpuhog"),
            cpu_over: Some(30),
            memory_over: None,
            window_s: 15,
            cooldown_s: 300,
        }],
    }
}

#[tokio::test]
#[ignore = "needs GHOSTSHIP_TEST_SOCKET with the Dozzle study's made-up containers"]
async fn rules_fire_on_a_real_engine() {
    let socket = std::env::var("GHOSTSHIP_TEST_SOCKET").expect("GHOSTSHIP_TEST_SOCKET");
    let docker = ghostship_engine::containers::connect(&socket).unwrap();
    let allowed = vec!["logs".to_owned(), "containers".to_owned()];
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let watching = logwatch::start(docker.clone(), &rules(), &allowed, String::new(), tx);
    assert!(watching.is_some());
    // Followers start on the first look; then the worker is restarted.
    tokio::time::sleep(Duration::from_secs(4)).await;
    docker
        .restart_container(
            "worker",
            None::<bollard::query_parameters::RestartContainerOptions>,
        )
        .await
        .unwrap();
    let mut seen: HashMap<u32, String> = HashMap::new();
    let started = Instant::now();
    while seen.len() < 4 && started.elapsed() < Duration::from_secs(60) {
        let Ok(Some(message)) = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await
        else {
            continue;
        };
        match message {
            FromGhostship::LogMatches { matches } => {
                for m in matches {
                    println!(
                        "log rule {} in {}: {:?} {:?}",
                        m.rule, m.container, m.level, m.lines
                    );
                    if m.rule == 1 {
                        assert_eq!(m.level, LogLevel::Error);
                        assert!(
                            m.lines.len() >= 3,
                            "the stack trace is one entry: {:?}",
                            m.lines
                        );
                    }
                    seen.insert(m.rule, m.container);
                }
            }
            FromGhostship::EventMatches { matches } => {
                for m in matches {
                    println!(
                        "event rule {} in {}: {:?} exit {:?}",
                        m.rule, m.container, m.event, m.exit_code
                    );
                    seen.insert(m.rule, m.container);
                }
            }
            FromGhostship::MetricMatches { matches } => {
                for m in matches {
                    println!(
                        "usage rule {} in {}: cpu {:.1} memory {:.1}",
                        m.rule, m.container, m.cpu, m.memory
                    );
                    seen.insert(m.rule, m.container);
                }
            }
            other => panic!("unexpected message {other:?}"),
        }
    }
    let mut fired: Vec<u32> = seen.keys().copied().collect();
    fired.sort_unstable();
    assert_eq!(
        fired,
        vec![1, 2, 3, 4],
        "rules that fired in 60 s: {seen:?}"
    );
    // Dropped: everything stops.
    drop(watching);
}
