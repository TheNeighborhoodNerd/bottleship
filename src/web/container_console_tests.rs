#![allow(clippy::unwrap_used)]

use super::*;
use crate::web::form::FormAnswers;
use crate::web::pages::container_console_socket::{
    MOST_SECONDS, first_from, same_origin, size_from,
};
use axum::http::HeaderMap;

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-console".into(),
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

fn container(state: &str, protected: bool) -> ghostship_proto::Container {
    ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        name: "web".into(),
        image: "nginx:1".into(),
        state: state.into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
        protected,
        labels: Vec::new(),
    }
}

#[test]
fn console_needs_the_machine_only_word() {
    let running = container("running", false);
    assert_eq!(
        offered(
            &machine(&[FEATURE_CONSOLE], &["containers", "inspect"]),
            &running
        ),
        Err(words::CONSOLE_OFF)
    );
    assert_eq!(
        offered(&machine(&[], &["console"]), &running),
        Err(words::CONSOLE_OFF)
    );
    let on = machine(&[FEATURE_CONSOLE], &["console"]);
    assert_eq!(offered(&on, &running), Ok(()));
    assert_eq!(
        offered(&on, &container("exited", false)),
        Err(words::CONSOLE_NOT_RUNNING)
    );
    assert_eq!(
        offered(&on, &container("running", true)),
        Err(words::CONSOLE_PROTECTED)
    );
    assert!(
        button(&on, &running)
            .into_string()
            .contains(ADMIN_MACHINES_CONSOLE)
    );
    assert!(
        button(&on, &container("running", true))
            .into_string()
            .is_empty()
    );
    // Only someone on the machine can give the word.
    assert!(ghostship_proto::HOST_ONLY_WORDS.contains(&"console"));
}

#[test]
fn the_form_reads_shells_commands_and_users() {
    let account = AccountId::new(1);
    let read = |body: &str| asked_from(account, "m1", "web", &FormAnswers::parse(body));
    let shell = read("kind=exec&shell=%2Fbin%2Fbash").unwrap();
    assert_eq!(shell.command, ["/bin/bash"]);
    let other =
        read("kind=exec&shell=%2Fbin%2Fsh&other=psql+-U+%22app+user%22&user=1000%3A1000").unwrap();
    assert_eq!(other.command, ["psql", "-U", "app user"]);
    assert_eq!(other.user, "1000:1000");
    let attach = read("kind=attach&shell=%2Fbin%2Fsh&user=root").unwrap();
    assert_eq!(attach.kind, TerminalKind::Attach);
    assert!(attach.command.is_empty() && attach.user.is_empty());
    assert!(read("kind=exec&shell=%2Fusr%2Fbin%2Fpython").is_none());
    assert!(read("kind=exec&shell=%2Fbin%2Fsh&user=-u0").is_none());
}

#[test]
fn keystrokes_are_never_logged() {
    // The log's words are built from the container alone: no input
    // reaches them (the relay never passes typing to the log).
    assert_eq!(
        words::console_log("web", false, true),
        "open a console in web"
    );
    assert_eq!(
        words::console_log("web", true, true),
        "attach a console to web"
    );
    assert_eq!(
        words::console_log("web", false, false),
        "close the console in web"
    );
    let source = include_str!("pages/container_console.rs");
    let logged: Vec<&str> = source
        .lines()
        .filter(|line| line.contains("console_log("))
        .collect();
    assert!(
        logged
            .iter()
            .all(|line| !line.contains("typed") && !line.contains("shown"))
    );
}

#[test]
fn sockets_only_from_our_own_page() {
    let mut headers = HeaderMap::new();
    assert!(!same_origin(&headers, Some("bottleship.example:8585")));
    headers.insert(
        axum::http::header::ORIGIN,
        "https://evil.example".parse().unwrap(),
    );
    assert!(!same_origin(&headers, Some("bottleship.example:8585")));
    headers.insert(
        axum::http::header::ORIGIN,
        "http://bottleship.example:8585".parse().unwrap(),
    );
    assert!(same_origin(&headers, Some("bottleship.example:8585")));
    assert!(!same_origin(&headers, None));
}

#[test]
fn sizes_are_read_and_kept_sane() {
    assert_eq!(size_from(r#"{"rows":40,"cols":120}"#), Some((40, 120)));
    assert_eq!(size_from(r#"{"rows":0,"cols":0}"#), Some((24, 80)));
    assert_eq!(size_from("typed text"), None);
}

// console_closes_when_two_step_expires: the relay asks
// `still_signed_in` every 30 seconds, and a sign-in that ended (signed
// out, expired, or no longer two-step) closes it. That needs a real
// sign-in and a connected Ghostship: it is in Task 16's live check. Here,
// the part without them: a ticket is only good for the admin it was made
// for, so a socket without that sign-in gets no console.
#[test]
fn a_ticket_needs_its_own_sign_in() {
    let asked = Asked {
        account: AccountId::new(41),
        machine: "m1".into(),
        container: "web".into(),
        kind: TerminalKind::Exec,
        command: vec!["/bin/sh".into()],
        user: String::new(),
    };
    let ticket = consoles::issue(asked).unwrap();
    assert!(consoles::take(&ticket, AccountId::new(42)).is_none());
    assert!(consoles::take("not-a-ticket", AccountId::new(41)).is_none());
}

// The ticket comes as the socket's first message, never in its address
// (review L5), and a console has a hard limit as well as the idle one (L3).
#[test]
fn the_ticket_comes_as_the_first_message() {
    let first = first_from(r#"{"ticket":"abc","rows":24,"cols":80}"#).unwrap();
    assert_eq!(
        (first.ticket.as_str(), first.rows, first.cols),
        ("abc", 24, 80)
    );
    assert!(first_from(r#"{"rows":24,"cols":80}"#).is_none());
    assert!(first_from("abc").is_none());
    const _: () = assert!(MOST_SECONDS > ghostship_proto::terminal::IDLE_SECONDS);
    assert!(!ADMIN_MACHINES_CONSOLE_SOCKET.contains('?'));
}
