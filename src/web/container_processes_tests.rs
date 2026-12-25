#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::processes::FEATURE_PROCESSES;

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-ps".into(),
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
    }
}

fn list() -> ProcessList {
    ProcessList {
        titles: vec!["PID".into(), "USER".into(), "COMMAND".into()],
        rows: vec![
            vec!["10".into(), "app".into(), "nginx worker".into()],
            vec!["9".into(), "root".into(), "nginx master".into()],
            vec!["100".into(), "app".into(), "sleep 60".into()],
        ],
        cut: false,
    }
}

fn on() -> Machine {
    machine(&[FEATURE_PROCESSES], &["processes"])
}

#[test]
fn processes_need_their_word() {
    let asked = Ok(list());
    let off = machine(&[FEATURE_PROCESSES], &["containers"]);
    assert!(
        section(&off, "web", true, Some(&asked), &Shown::default())
            .into_string()
            .is_empty()
    );
    let old = machine(&[], &["processes"]);
    assert!(
        section(&old, "web", true, Some(&asked), &Shown::default())
            .into_string()
            .is_empty()
    );
    let shown = section(&on(), "web", true, Some(&asked), &Shown::default()).into_string();
    assert!(shown.contains("nginx master"));
}

#[test]
fn stopped_container_says_no_processes() {
    let shown = section(&on(), "web", false, None, &Shown::default()).into_string();
    assert!(shown.contains(words::PROCESSES_NOT_RUNNING));
    assert!(!shown.contains("<table"));
}

#[test]
fn processes_sort_by_number_and_search() {
    let all = list();
    let by_pid = Shown {
        sort: Some(0),
        ..Shown::default()
    };
    let pids: Vec<&str> = rows(&all, &by_pid)
        .iter()
        .map(|row| row[0].as_str())
        .collect();
    assert_eq!(pids, ["9", "10", "100"]);
    let backwards = Shown {
        sort: Some(0),
        descending: true,
        ..Shown::default()
    };
    assert_eq!(rows(&all, &backwards)[0][0], "100");
    let nginx = Shown {
        search: "NGINX".into(),
        ..Shown::default()
    };
    assert_eq!(rows(&all, &nginx).len(), 2);
    // A column past the end is ignored, not a panic.
    let past = Shown {
        sort: Some(9),
        ..Shown::default()
    };
    assert_eq!(rows(&all, &past).len(), 3);
}
