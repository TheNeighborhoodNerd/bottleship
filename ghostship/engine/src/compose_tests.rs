#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

#[test]
fn helper_is_locked_down() {
    let dir = Path::new("/srv/ghostship/compose/books");
    let config = helper_config(
        dir,
        "books",
        ComposeVerb::Up,
        Path::new("/var/run/docker.sock"),
        Some(998),
    );
    let host = config.host_config.clone().unwrap();
    assert_eq!(host.network_mode.as_deref(), Some("none"));
    assert_eq!(host.readonly_rootfs, Some(true));
    assert_eq!(host.cap_drop, Some(vec!["ALL".to_string()]));
    assert!(
        host.security_opt
            .unwrap()
            .iter()
            .any(|option| option == "no-new-privileges")
    );
    assert_eq!(host.group_add, Some(vec!["998".to_string()]));
    assert_eq!(host.pids_limit, Some(HELPER_PIDS));
    assert_eq!(host.memory, Some(HELPER_MEMORY_BYTES));
    let binds = host.binds.unwrap();
    // The stack folder at the same path, read-only.
    assert!(
        binds.contains(&"/srv/ghostship/compose/books:/srv/ghostship/compose/books:ro".to_string()),
        "{binds:?}"
    );
    assert!(
        binds.contains(&"/var/run/docker.sock:/var/run/docker.sock".to_string()),
        "{binds:?}"
    );
    assert_eq!(
        config
            .labels
            .unwrap()
            .get("ghostship.protected")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        config.cmd.unwrap(),
        [
            "compose",
            "--progress",
            "json",
            "--project-directory",
            "/srv/ghostship/compose/books",
            "-f",
            "/srv/ghostship/compose/books/compose.yaml",
            "-p",
            "books",
            "up",
            "-d",
            "--no-build",
            "--remove-orphans"
        ]
    );
    assert!(COMPOSE_HELPER.contains("@sha256:") && !COMPOSE_HELPER.contains(":latest"));
}

#[test]
fn down_never_removes_volumes() {
    let words = command(Path::new("/srv/a"), "a", ComposeVerb::Down);
    assert_eq!(words.last().map(String::as_str), Some("down"));
    assert!(!words.iter().any(|word| word == "-v" || word == "--volumes"));
}

#[test]
fn stop_and_down_reach_every_profile() {
    for (verb, word) in [(ComposeVerb::Stop, "stop"), (ComposeVerb::Down, "down")] {
        let words = command(Path::new("/srv/a"), "a", verb);
        assert_eq!(words[words.len() - 3..], ["--profile", "*", word]);
    }
    for verb in [ComposeVerb::Up, ComposeVerb::Restart] {
        let words = command(Path::new("/srv/a"), "a", verb);
        assert!(!words.iter().any(|word| word == "--profile"));
    }
}

#[test]
fn a_failed_stop_or_down_can_leave_the_other_profiles() {
    let made = |verb| {
        helper_config(
            Path::new("/srv/a"),
            "a",
            verb,
            Path::new("/var/run/docker.sock"),
            None,
        )
    };
    for (verb, word) in [(ComposeVerb::Stop, "stop"), (ComposeVerb::Down, "down")] {
        let plain = without_every_profile(&made(verb)).unwrap();
        let words = plain.cmd.unwrap();
        assert_eq!(words.last().map(String::as_str), Some(word));
        assert!(!words.iter().any(|word| word == "--profile" || word == "*"));
    }
    assert!(without_every_profile(&made(ComposeVerb::Up)).is_none());
}

#[test]
fn output_is_cut() {
    let lines: Vec<String> = (0..100)
        .map(|n| format!("{n:03}{}", "x".repeat(497)))
        .collect();
    let cut = cut_output(&lines);
    assert_eq!(cut.len(), MOST_LINES);
    assert!(
        cut.iter()
            .all(|line| line.chars().count() == MOST_LINE_CHARS)
    );
    assert!(cut[0].starts_with("060"));
}

#[test]
fn the_helper_runs_as_ghostship() {
    // Found in the Task 12 real check: as the image's root with every
    // capability dropped, the helper couldn't read the stack's files.
    let status =
        "Name:\tghostship\nUid:\t65532\t65532\t65532\t65532\nGid:\t65532\t65532\t65532\t65532\n";
    assert_eq!(ids_of(status).as_deref(), Some("65532:65532"));
    let mixed = "Uid:\t1000\t0\t0\t0\nGid:\t1000\t100\t100\t100\n";
    assert_eq!(ids_of(mixed).as_deref(), Some("0:100"));
    assert_eq!(ids_of("Name:\tx\n"), None);
}

#[test]
fn composes_json_lines_read_as_its_own_words() {
    let (plain, info, step) = plain_line(
        r#"{"id":"c6d93be100dd","parent_id":"Image x","status":"Working","text":"Downloading","details":"146.9kB","current":146858,"total":13802618,"percent":1}"#,
    );
    assert_eq!(plain, " c6d93be100dd Downloading");
    let detail = info.unwrap().progress_detail.unwrap();
    assert_eq!(
        (detail.current, detail.total),
        (Some(146_858), Some(13_802_618))
    );
    assert_eq!(step, None);
    let (plain, info, step) =
        plain_line(r#"{"id":"Container books-web-1","status":"Working","text":"Starting"}"#);
    assert_eq!(
        (plain.as_str(), info.is_none()),
        (" Container books-web-1 Starting", true)
    );
    assert_eq!(step, Some(ghostship_proto::progress::Step::Starting));
    assert_eq!(plain_line("no such image").0, "no such image");
    assert_eq!(
        plain_line(r#"{"level":"warning","msg":"X is not set","time":"t"}"#).0,
        "warning: X is not set"
    );
    assert_eq!(
        plain_line(r#"{"error":true,"message":"manifest unknown"}"#).0,
        "manifest unknown"
    );
}

#[test]
fn a_part_compose_repeats_is_written_once() {
    let mut seen = std::collections::HashSet::new();
    let raw = r#"{"id":"c6d93be100dd","text":"Downloading"}"#;
    let plain = plain_line(raw).0;
    assert!(first_time(raw, &plain, &mut seen));
    assert!(!first_time(raw, &plain, &mut seen));
    // What isn't one of compose's events is kept each time.
    assert!(first_time(" indented", " indented", &mut seen));
    assert!(first_time(" indented", " indented", &mut seen));
}

#[test]
fn only_an_ended_helper_of_ours_is_left_over() {
    let found = |state, name: &str, label: &str| ContainerSummary {
        state: Some(state),
        created: Some(100),
        names: Some(vec![name.to_string()]),
        labels: Some(HashMap::from([(label.to_string(), "books".to_string())])),
        ..ContainerSummary::default()
    };
    use ContainerSummaryStateEnum::{CREATED, DEAD, EXITED, RUNNING};
    let name = "/ghostship-compose-books-1";
    assert!(ended_helper(&found(EXITED, name, HELPER_LABEL), 101));
    assert!(ended_helper(&found(DEAD, name, HELPER_LABEL), 101));
    // Made and never started.
    assert!(ended_helper(&found(CREATED, name, HELPER_LABEL), 101));
    // One still at work.
    assert!(!ended_helper(&found(RUNNING, name, HELPER_LABEL), 101));
    // Not ours.
    assert!(!ended_helper(&found(EXITED, "/books", HELPER_LABEL), 101));
    assert!(!ended_helper(&found(EXITED, name, "com.example"), 101));
    // Made since this start: a change of now, just made or still to be read.
    assert!(!ended_helper(&found(CREATED, name, HELPER_LABEL), 100));
    assert!(!ended_helper(&found(EXITED, name, HELPER_LABEL), 100));
}
