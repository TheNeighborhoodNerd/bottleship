#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;
use ghostship_proto::alerts::{EventMatch, EventName, LogLevel, LogMatch, MetricMatch, TextMatch};

fn db() -> (Connection, String) {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    let (machine, _) = super::super::add(&connection, "Media server", 1000)
        .unwrap()
        .unwrap();
    (connection, machine)
}

fn log_rule(pick: Pick) -> Rule {
    Rule::Log(LogRule {
        id: 0,
        name: "Errors in chatter".into(),
        pick,
        levels: vec![LogLevel::Error],
        text: Some(TextMatch {
            text: "disk".into(),
            regex: false,
        }),
        stream: None,
        cooldown_s: 60,
    })
}

fn by_name(name: &str) -> Pick {
    Pick {
        name_contains: Some(name.into()),
        ..Pick::default()
    }
}

fn outbox(db: &Connection) -> Vec<String> {
    let mut ask = db
        .prepare("SELECT subject FROM event_outbox WHERE kind = 'container_alert' ORDER BY id")
        .unwrap();
    ask.query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn log_match(rule: i64, line: &str) -> LogMatch {
    LogMatch {
        rule: u32::try_from(rule).unwrap(),
        container: "chatter".into(),
        at_ns: 0,
        level: LogLevel::Error,
        lines: vec![line.into(), "  at frame".into()],
    }
}

#[test]
fn a_bad_rule_is_refused_in_words() {
    let (db, _) = db();
    let refused = add(&db, log_rule(Pick::default()), None, 1).unwrap();
    assert_eq!(refused, Err("Choose which containers to watch.".to_owned()));
}

#[test]
fn rules_go_only_to_the_machines_they_watch() {
    let (db, machine) = db();
    let everywhere = add(&db, log_rule(by_name("chatter")), None, 1)
        .unwrap()
        .unwrap();
    let here = Pick {
        machine: Some(machine.clone()),
        ..by_name("db")
    };
    let here = add(&db, log_rule(here), None, 1).unwrap().unwrap();
    let elsewhere = Pick {
        machine: Some("other".into()),
        ..by_name("db")
    };
    add(&db, log_rule(elsewhere), None, 1).unwrap().unwrap();
    let paused = add(&db, log_rule(by_name("x")), None, 1).unwrap().unwrap();
    set_enabled(&db, paused, false).unwrap();
    let sent = watch_rules_for(&db, &machine, 5).unwrap();
    let ids: Vec<i64> = sent.logs.iter().map(|rule| i64::from(rule.id)).collect();
    assert_eq!(ids, vec![everywhere, here]);
    assert!(
        sent.logs.iter().all(|rule| rule.pick.machine.is_none()),
        "Ghostship isn't told its own id"
    );
    assert_eq!(sent.at, 5);
}

#[test]
fn a_log_match_becomes_one_redacted_alert_then_waits() {
    let (db, machine) = db();
    let id = add(&db, log_rule(by_name("chatter")), None, 1)
        .unwrap()
        .unwrap();
    let line = "ERROR disk full at /reset?token=abc123";
    assert_eq!(
        record_logs(&db, &machine, &[log_match(id, line)], 100).unwrap(),
        1
    );
    let told = outbox(&db);
    assert_eq!(told.len(), 1);
    assert!(
        told[0].starts_with("Errors in chatter: chatter on Media server: ERROR disk full"),
        "{}",
        told[0]
    );
    assert!(
        !told[0].contains("abc123"),
        "secrets in addresses are hidden: {}",
        told[0]
    );
    assert!(told[0].contains("(+1 lines)"));
    // Within the rule's minute: counted by Ghostship's wait too, but held here as well.
    assert_eq!(
        record_logs(&db, &machine, &[log_match(id, line)], 130).unwrap(),
        0
    );
    assert_eq!(
        record_logs(&db, &machine, &[log_match(id, line)], 160).unwrap(),
        1
    );
    let saved = get(&db, id).unwrap().unwrap();
    assert_eq!((saved.fired, saved.containers), (2, 1));
    assert_eq!(saved.last.unwrap().0, 160);
}

#[test]
fn matches_for_paused_gone_or_other_kinds_are_ignored() {
    let (db, machine) = db();
    let id = add(&db, log_rule(by_name("chatter")), None, 1)
        .unwrap()
        .unwrap();
    let wrong_kind = EventMatch {
        rule: u32::try_from(id).unwrap(),
        container: "chatter".into(),
        at_s: 1,
        event: EventName::Die,
        exit_code: Some(137),
    };
    assert_eq!(record_events(&db, &machine, &[wrong_kind], 100).unwrap(), 0);
    set_enabled(&db, id, false).unwrap();
    assert_eq!(
        record_logs(&db, &machine, &[log_match(id, "ERROR disk")], 100).unwrap(),
        0
    );
    assert_eq!(
        record_logs(&db, &machine, &[log_match(999, "ERROR disk")], 100).unwrap(),
        0
    );
    assert!(outbox(&db).is_empty());
}

#[test]
fn an_event_says_the_signal() {
    let (db, machine) = db();
    let rule = Rule::Event(EventRule {
        id: 0,
        name: "Deaths".into(),
        pick: Pick {
            all: true,
            ..Pick::default()
        },
        events: vec![EventName::Die],
        cooldown_s: 0,
    });
    let id = add(&db, rule, None, 1).unwrap().unwrap();
    let found = EventMatch {
        rule: u32::try_from(id).unwrap(),
        container: "worker".into(),
        at_s: 1,
        event: EventName::Die,
        exit_code: Some(137),
    };
    record_events(&db, &machine, &[found], 100).unwrap();
    assert_eq!(
        outbox(&db),
        vec!["Deaths: worker on Media server: stopped (exit code 137 (SIGKILL))"]
    );
}

#[test]
fn each_rule_tells_at_most_ten_an_hour_and_never_silences_another() {
    let (db, machine) = db();
    let rule = Rule::Metric(MetricRule {
        id: 0,
        name: "Busy".into(),
        pick: Pick {
            all: true,
            ..Pick::default()
        },
        cpu_over: Some(50),
        memory_over: None,
        window_s: 15,
        cooldown_s: 0,
    });
    let id = add(&db, rule, None, 1).unwrap().unwrap();
    let other = add(
        &db,
        Rule::Metric(MetricRule {
            id: 0,
            name: "Other".into(),
            pick: Pick {
                all: true,
                ..Pick::default()
            },
            cpu_over: Some(50),
            memory_over: None,
            window_s: 15,
            cooldown_s: 0,
        }),
        None,
        1,
    )
    .unwrap()
    .unwrap();
    let found: Vec<MetricMatch> = (0..15)
        .map(|n| MetricMatch {
            rule: u32::try_from(id).unwrap(),
            container: format!("c{n}"),
            at_s: 1,
            cpu: 99.0,
            memory: 10.0,
        })
        .collect();
    let told = record_metrics(&db, &machine, &found[..10], 100).unwrap()
        + record_metrics(&db, &machine, &found[10..], 101).unwrap();
    assert_eq!(told, 10);
    let saved = list(&db).unwrap();
    assert_eq!(saved[0].held_until, Some(100 + 3600));
    assert_eq!(saved[1].held_until, None);
    let crash = MetricMatch {
        rule: u32::try_from(other).unwrap(),
        ..found[0].clone()
    };
    assert_eq!(
        record_metrics(&db, &machine, &[crash], 102).unwrap(),
        1,
        "the other rule still tells"
    );
    assert_eq!(
        record_metrics(&db, &machine, &found[10..11], 100 + 3600).unwrap(),
        1,
        "a new hour"
    );
    assert_eq!(list(&db).unwrap()[0].held_until, None);
}

#[test]
fn fifty_rules_at_most() {
    let (db, _) = db();
    for _ in 0..MAX_RULES {
        add(&db, log_rule(by_name("a")), None, 1).unwrap().unwrap();
    }
    assert!(add(&db, log_rule(by_name("a")), None, 1).unwrap().is_err());
}

#[test]
fn watching_now_lists_running_matches_and_leaves_labels_to_the_machine() {
    let (db, machine) = db();
    let mut found = super::super::get(&db, &machine).unwrap().unwrap();
    let container = |name: &str, image: &str, state: &str| ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        name: name.into(),
        image: image.into(),
        state: state.into(),
        status: String::new(),
        health: None,
        ports: vec![],
        protected: false,
        labels: Vec::new(),
    };
    found.containers = vec![
        container("shop-db", "docker.io/library/postgres:16", "running"),
        container("old-db", "postgres:15", "exited"),
        container("web", "nginx:alpine", "running"),
    ];
    let machines = [found];
    let by_image = log_rule(Pick {
        image_starts: Some("postgres".into()),
        ..Pick::default()
    });
    assert_eq!(
        watching_now(&by_image, &machines),
        Some(vec!["shop-db".to_owned()]),
        "one machine: no machine name"
    );
    let by_label = log_rule(Pick {
        label: Some(("env".into(), "prod".into())),
        ..Pick::default()
    });
    assert_eq!(watching_now(&by_label, &machines), None);
}
