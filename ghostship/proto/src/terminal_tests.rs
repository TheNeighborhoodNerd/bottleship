#![allow(clippy::unwrap_used)]

use super::*;

fn open(kind: TerminalKind, command: &[&str], user: &str) -> TerminalOpen {
    TerminalOpen {
        id: 1,
        at: 0,
        session: "0123456789abcdef0123456789abcdef".into(),
        container: "web".into(),
        kind,
        command: command.iter().map(|word| (*word).to_string()).collect(),
        user: user.into(),
        rows: 24,
        cols: 80,
    }
}

#[test]
fn open_requests_are_checked() {
    assert_eq!(problem(&open(TerminalKind::Exec, &["/bin/sh"], "")), None);
    assert_eq!(
        problem(&open(TerminalKind::Exec, &["/bin/sh"], "1000:1000")),
        None
    );
    assert!(problem(&open(TerminalKind::Exec, &[], "")).is_some());
    assert!(problem(&open(TerminalKind::Exec, &["sh\u{7}"], "")).is_some());
    assert!(problem(&open(TerminalKind::Exec, &["sh"], "-root")).is_some());
    assert!(problem(&open(TerminalKind::Attach, &["sh"], "")).is_some());
    assert_eq!(problem(&open(TerminalKind::Attach, &[], "")), None);
    let mut bad = open(TerminalKind::Attach, &[], "");
    bad.session = "short".into();
    assert!(problem(&bad).is_some());
    bad = open(TerminalKind::Attach, &[], "");
    bad.container = "../web".into();
    assert!(problem(&bad).is_some());
}

#[test]
fn pages_round_trip_and_are_capped() {
    let bytes: Vec<u8> = (0..=255).collect();
    assert_eq!(decode(&encode(&bytes), MAX_INPUT).unwrap(), bytes);
    assert!(decode(&encode(&vec![b'a'; MAX_INPUT + 1]), MAX_INPUT).is_none());
    assert!(decode("not base64!", MAX_INPUT).is_none());
    // A full page of output fits in one message.
    let page = encode(&vec![0xff; MAX_CHUNK]);
    assert!(page.len() + 200 < crate::MAX_MESSAGE);
}

#[test]
fn idle_console_closes_after_15_minutes() {
    assert!(!idle(100, 100 + IDLE_SECONDS - 1));
    assert!(idle(100, 100 + IDLE_SECONDS));
    assert_eq!(IDLE_SECONDS, 900);
}

#[test]
fn odd_sizes_become_the_default() {
    assert_eq!(size(0, 0), (DEFAULT_ROWS, DEFAULT_COLS));
    assert_eq!(size(40, 160), (40, 160));
    assert_eq!(size(u16::MAX, 5), (DEFAULT_ROWS, DEFAULT_COLS));
}

#[test]
fn terminal_messages_refuse_unknown_fields() {
    let text = r#"{"kind":"TerminalInput","body":{"at":0,"session":"x","data":"","log":true}}"#;
    assert!(serde_json::from_str::<crate::ToGhostship>(text).is_err());
}
