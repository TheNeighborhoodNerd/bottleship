#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use std::cell::Cell;

/// The shape `podman auto-update --dry-run --format json` gave on Podman
/// 5.4.2 in the study (names and ids made up here).
const SAMPLE: &str = r#"[
  {"Unit":"ststudy-au-reg.service","Container":"0123456789ab (ststudy-au-reg)","ContainerName":"ststudy-au-reg","ContainerID":"0123456789abcdef","Image":"registry.example.com/app:1","Policy":"registry","Updated":"false"},
  {"Unit":"ststudy-au-local.service","Container":"abcdef012345 (ststudy-au-local)","ContainerName":"ststudy-au-local","ContainerID":"abcdef0123456789","Image":"localhost/app:1","Policy":"local","Updated":"pending"},
  {"Unit":"ststudy-au-old.service","Container":"fedcba987654 (ststudy-au-old)","ContainerID":"fedcba9876543210","Image":"registry.example.com/old:1","Policy":"registry","Updated":"false","Extra":"ignored"}
]"#;

fn container(name: &str, image: &str) -> Container {
    Container {
        oom_killed: false,
        name: name.into(),
        image: image.into(),
        state: "running".into(),
        status: "Up".into(),
        health: None,
        ports: Vec::new(),
        protected: false,
        labels: Vec::new(),
    }
}

#[test]
fn podman_dry_run_file_is_read() {
    let states = podman_json(SAMPLE.as_bytes()).unwrap();
    assert_eq!(states.get("ststudy-au-reg"), Some(&UpdateState::Current));
    assert_eq!(states.get("ststudy-au-local"), Some(&UpdateState::Newer));
    // No ContainerName: the name comes from "<id> (<name>)".
    assert_eq!(states.get("ststudy-au-old"), Some(&UpdateState::Current));
    let now = 1_000_000;
    assert_eq!(
        podman_file(SAMPLE.as_bytes(), now, now - 3600),
        Some(states)
    );
}

#[test]
fn stale_or_big_or_odd_file_is_ignored() {
    let now = 1_000_000;
    assert_eq!(
        podman_file(SAMPLE.as_bytes(), now, now - FRESH_SECONDS - 1),
        None
    );
    assert_eq!(podman_file(SAMPLE.as_bytes(), now, now + 3600), None);
    let big = vec![b' '; usize::try_from(MAX_FILE_BYTES).unwrap() + 1];
    assert_eq!(podman_file(&big, now, now), None);
    assert_eq!(podman_file(br#"{"not":"a list"}"#, now, now), None);
    assert_eq!(podman_file(b"nonsense", now, now), None);
}

#[test]
fn real_run_words_are_unknown() {
    for word in ["true", "failed", "rolled back"] {
        let json = format!(r#"[{{"ContainerName":"web","Updated":"{word}"}}]"#);
        let states = podman_json(json.as_bytes()).unwrap();
        assert_eq!(states.get("web"), Some(&UpdateState::Unknown), "{word}");
    }
}

#[test]
fn autoupdate_from_the_socket_when_it_exists() {
    let body = format!(r#"{{"Reports":{SAMPLE},"Errors":[]}}"#);
    let socket = socket_answer(200, body.as_bytes());
    assert!(matches!(socket, SocketCheck::Report(_)));
    let read = Cell::new(false);
    let (states, error) = podman_states(socket, || {
        read.set(true);
        None
    });
    assert!(!read.get(), "the file is not read");
    assert_eq!(
        states.unwrap().get("ststudy-au-local"),
        Some(&UpdateState::Newer)
    );
    assert_eq!(error, None);
}

#[test]
fn autoupdate_404_falls_back_to_the_file() {
    let socket = socket_answer(404, br#"{"message":"page not found"}"#);
    assert_eq!(socket, SocketCheck::NotThere);
    let (states, error) = podman_states(socket, || podman_json(SAMPLE.as_bytes()).ok());
    assert_eq!(states.unwrap().len(), 3);
    assert_eq!(error, None);
}

#[test]
fn podman_check_error_keeps_the_digest_results() {
    let socket = socket_answer(
        200,
        br#"{"Reports":null,"Errors":["no PODMAN_SYSTEMD_UNIT label found"]}"#,
    );
    let (states, error) = podman_states(socket, || None);
    assert_eq!(states, None);
    assert_eq!(error.as_deref(), Some("no PODMAN_SYSTEMD_UNIT label found"));
    let containers = [container("web", "nginx:1"), container("db", "postgres:16")];
    let registry = |tag: &str| match tag {
        "nginx:1" => Some(true),
        "postgres:16" => Some(false),
        _ => None,
    };
    let items = merge(&containers, &registry, states.as_ref());
    assert_eq!(items[0].state, UpdateState::Newer);
    assert_eq!(items[1].state, UpdateState::Current);
    assert!(
        items
            .iter()
            .all(|item| item.source == UpdateSource::Registry)
    );
}

#[test]
fn a_failed_answer_keeps_podmans_words_short() {
    let long = format!(r#"{{"message":"{}"}}"#, "x".repeat(1000));
    let words = match socket_answer(500, long.as_bytes()) {
        SocketCheck::Failed(words) => words,
        other => format!("{other:?}"),
    };
    assert_eq!(words.chars().count(), MAX_PODMAN_ERROR);
}

#[test]
fn podman_wins_over_the_registry() {
    let containers = [container("web", "nginx:1")];
    let podman = HashMap::from([("web".to_string(), UpdateState::Newer)]);
    let items = merge(&containers, &|_| Some(false), Some(&podman));
    assert_eq!(
        (items[0].state, items[0].source),
        (UpdateState::Newer, UpdateSource::Podman)
    );
}

#[test]
fn pinned_images_are_pinned() {
    let containers = [
        container("a", &format!("nginx@sha256:{}", "a".repeat(64))),
        container("b", &"b".repeat(64)),
        container("c", "nginx"),
    ];
    let items = merge(&containers, &|_| Some(true), None);
    assert_eq!(items[0].state, UpdateState::Pinned);
    assert_eq!(items[1].state, UpdateState::Pinned);
    // A bare name is its :latest tag, asked of the registry.
    assert_eq!(items[2].state, UpdateState::Newer);
}

#[test]
fn check_now_takes_turns() {
    assert!(take_turn(5_000_000).is_ok());
    assert!(take_turn(5_000_010).is_err());
    assert!(take_turn(5_000_000 + ghostship_proto::updates::CHECK_GAP_SECONDS).is_ok());
}
