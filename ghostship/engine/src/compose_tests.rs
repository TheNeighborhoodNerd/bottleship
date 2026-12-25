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
