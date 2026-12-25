#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::reveal::FEATURE_REVEAL;

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-reveal".into(),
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

#[test]
fn show_value_needs_console_word_and_two_step() {
    assert!(offered(&machine(
        &[FEATURE_REVEAL],
        &["inspect", "console"]
    )));
    assert!(!offered(&machine(&[FEATURE_REVEAL], &["inspect"])));
    assert!(!offered(&machine(&[], &["inspect", "console"])));
    // The route is two_step_admin_post_with and the handler takes a
    // TwoStepAdminSession, so it can't run without the second step.
    let form = button("m1", "web", RevealKind::Env, "API_TOKEN").into_string();
    assert!(form.contains("method=\"post\""));
    assert!(form.contains(ADMIN_MACHINES_REVEAL));
}

#[test]
fn shown_value_is_logged_not_stored() {
    let value = ["hun", "ter", "-two"].concat();
    // The log names the variable only.
    let logged = words::reveal_log("API_TOKEN", "web", true);
    assert!(logged.contains("API_TOKEN"));
    assert!(!logged.contains(&value));
    // The page with the value is never kept by the browser.
    let page = shown_page("m1", "web", "API_TOKEN", &value);
    assert_eq!(
        page.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    // And the answer never prints it.
    let shown = machines::Revealed(value.clone());
    assert!(!format!("{shown:?}").contains(&value));
}
