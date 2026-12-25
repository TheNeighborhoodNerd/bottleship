#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::json;

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-raw".into(),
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

fn tree() -> Value {
    json!({
        "Name": "/web",
        "Config": { "Env": ["TZ=UTC", "API_TOKEN=hidden"], "Labels": {} },
        "State": { "Running": true, "Pid": 42 },
    })
}

#[test]
fn raw_inspect_shows_a_tree_and_text() {
    let on = machine(&[], &["inspect"]);
    let asked = Ok((tree(), false));
    let shown = tab(&on, "web", false, Some(&asked), View::Tree).into_string();
    assert!(shown.contains("<details"));
    assert!(shown.contains("TZ=UTC"));
    assert!(!shown.contains("notice"));
    let text = tab(&on, "web", false, Some(&asked), View::Text).into_string();
    assert!(text.contains("<pre"));
    assert!(text.contains("&quot;Pid&quot;: 42") || text.contains("\"Pid\": 42"));
}

#[test]
fn raw_inspect_says_when_it_was_cut() {
    let asked = Ok((tree(), true));
    let shown = tab(
        &machine(&[], &["inspect"]),
        "web",
        false,
        Some(&asked),
        View::Tree,
    )
    .into_string();
    assert!(shown.contains(words::RAW_CUT));
}

#[test]
fn raw_inspect_needs_its_word_and_the_owner() {
    let asked = Ok((tree(), false));
    let off = tab(
        &machine(&[], &["logs"]),
        "web",
        false,
        Some(&asked),
        View::Tree,
    )
    .into_string();
    assert!(!off.contains("TZ=UTC"));
    let locked = tab(
        &machine(&[], &["inspect"]),
        "web",
        true,
        Some(&asked),
        View::Tree,
    )
    .into_string();
    assert!(!locked.contains("TZ=UTC"));
}

#[test]
fn a_deep_tree_ends_in_text() {
    let mut deep = json!("bottom");
    for _ in 0..20 {
        deep = json!({ "in": deep });
    }
    let shown = branch(&deep, 0).into_string();
    assert!(shown.contains("bottom"));
    assert!(shown.contains("<pre"));
}
