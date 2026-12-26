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
        pod: None,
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
fn a_newer_image_says_which_one_it_is() {
    let containers = [container("web", "nginx"), container("db", "postgres:16")];
    let mut items = merge(&containers, &|tag| Some(tag != "postgres:16"), None);
    // Kept under the whole reference, as the registry was asked.
    name_versions(&mut items, &|tag| {
        (tag != "nginx").then(|| "0123456789abcdef".to_string())
    });
    assert_eq!(items[0].version.as_deref(), Some("0123456789abcdef"));
    assert_eq!(items[1].version, None, "nothing newer");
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

#[test]
fn an_updated_container_no_longer_says_a_newer_image_waits() {
    let mut items = merge(
        &[
            container("web", "docker.io/library/web:1"),
            container("db", "docker.io/library/db:1"),
        ],
        &|_| Some(true),
        None,
    );
    assert!(settle(&mut items, &|name| name == "web"));
    assert!(!settle(&mut items, &|name| name == "web"));
    assert_eq!(items[0].state, UpdateState::Current);
    assert_eq!(items[1].state, UpdateState::Newer);

    let done = HashMap::from([("web".to_string(), 100)]);
    assert!(updated_since(Some(&done), "web", 100));
    assert!(!updated_since(Some(&done), "web", 101));
    assert!(!updated_since(Some(&done), "db", 0));
}

#[test]
fn a_container_behind_its_own_tag_still_has_a_newer_image() {
    let ran = |behind, made| Ran {
        behind,
        made,
        answered: true,
        ..Ran::default()
    };
    let mut items = merge(
        &[
            container("updated", "docker.io/library/web:1"),
            container("left", "docker.io/library/web:1"),
        ],
        &|_| Some(false),
        None,
    );
    let engine = HashMap::from([
        ("updated".to_string(), ran(false, 0)),
        ("left".to_string(), ran(true, 0)),
    ]);
    mark_behind(&mut items, &engine);
    assert_eq!(items[0].state, UpdateState::Current);
    assert_eq!(items[1].state, UpdateState::Newer);
}

#[test]
fn podmans_timer_file_says_nothing_of_a_container_made_since() {
    let ran = |behind, made| Ran {
        behind,
        made,
        answered: true,
        ..Ran::default()
    };
    let mut states = PodmanStates::from([
        ("updated".to_string(), UpdateState::Newer),
        ("put-back".to_string(), UpdateState::Current),
        ("restarted".to_string(), UpdateState::Current),
        ("untouched".to_string(), UpdateState::Newer),
    ]);
    let engine = HashMap::from([
        ("updated".to_string(), ran(false, 200)),
        ("put-back".to_string(), ran(true, 200)),
        ("restarted".to_string(), ran(false, 200)),
        ("untouched".to_string(), ran(false, 50)),
    ]);
    forget_remade(&mut states, 100, &engine);
    let mut kept: Vec<&str> = states.keys().map(String::as_str).collect();
    kept.sort_unstable();
    assert_eq!(kept, ["restarted", "untouched"]);

    // Made again where the registry can't be asked: the file's word stays.
    let mut states = PodmanStates::from([("private".to_string(), UpdateState::Newer)]);
    let unasked = Ran {
        behind: false,
        made: 200,
        answered: false,
        ..Ran::default()
    };
    forget_remade(
        &mut states,
        100,
        &HashMap::from([("private".to_string(), unasked)]),
    );
    assert_eq!(states.get("private"), Some(&UpdateState::Newer));
}

#[test]
fn a_recreate_keeps_the_mark_only_while_something_newer_waits() {
    // (download, another image now, the registry saw a newer one)
    assert_eq!(after_recreate(true, true, true), (false, false));
    assert_eq!(after_recreate(false, false, false), (true, false));
    // Moved to what was downloaded on its own: ask about the tag again.
    assert_eq!(after_recreate(false, true, true), (true, true));
    assert_eq!(after_recreate(false, true, false), (false, false));
}

#[test]
fn a_tag_holding_another_processors_image_leaves_nobody_behind() {
    let (amd, arm) = (Some("amd64"), Some("arm64"));
    assert!(left_behind(("sha256:a", amd), ("sha256:b", amd)));
    assert!(left_behind(("sha256:a", None), ("sha256:b", amd)));
    assert!(!left_behind(("sha256:a", arm), ("sha256:b", amd)));
    assert!(!left_behind(("a", amd), ("sha256:a", amd)));
}

#[test]
fn a_newer_of_the_timer_file_ends_when_the_image_changes() {
    let ran = |made, runs: &str| {
        let seen = Ran {
            made,
            runs: runs.to_string(),
            ..Ran::default()
        };
        HashMap::from([("web".to_string(), seen)])
    };
    let file = || PodmanStates::from([("web".to_string(), UpdateState::Newer)]);
    let mut notes = Notes::new();
    let mut read = |written, ran: HashMap<String, Ran>| {
        let mut states = file();
        note_runs(&mut notes, &ran, 1000);
        drop_updated(&mut states, written, &ran, &notes);
        states.contains_key("web")
    };
    // Running "old" when the file of 100 is read.
    assert!(read(100, ran(50, "old")));
    // Made again on the same image: still waiting.
    assert!(read(100, ran(200, "old")));
    // Made again on another: updated.
    assert!(!read(100, ran(300, "new")));
    // A later file is about what runs then.
    assert!(read(400, ran(300, "new")));
    assert!(read(400, ran(500, "new")));
    // No list from the engine: what was noted stays.
    assert!(read(400, HashMap::new()));
    assert!(!read(400, ran(600, "newest")));
    // Podman updated it after the next file, before any check read that file.
    assert!(!read(700, ran(800, "latest")));
    // Made again on the same image after a later file: still waiting.
    assert!(read(900, ran(1000, "latest")));
}

#[test]
fn a_name_without_a_tag_is_the_same_as_its_latest() {
    let counted = |name: &str| counted_name(name.to_string());
    assert_eq!(counted("nginx"), counted("nginx:latest"));
    assert_ne!(counted("nginx:1.27"), counted("nginx:latest"));
    assert_eq!(counted("sha256:ab"), "sha256:ab");
}

/// What the engine says at one check: (container, made, image, name).
fn seen(all: &[(&str, i64, &str, &str)]) -> HashMap<String, Ran> {
    all.iter()
        .map(|(container, made, runs, name)| {
            let ran = Ran {
                made: *made,
                runs: runs.to_string(),
                name: name.to_string(),
                ..Ran::default()
            };
            (container.to_string(), ran)
        })
        .collect()
}

/// One check: notes what runs, then reads a timer file that says "newer"
/// of "web", written at `written` (`None`: it can't be read).
fn check_at(
    data: &Path,
    now: i64,
    written: Option<i64>,
    ran: &HashMap<String, Ran>,
) -> Option<UpdateState> {
    let notes = change_notes(data, |notes| note_runs(notes, ran, now));
    let mut states = PodmanStates::from([("web".to_string(), UpdateState::Newer)]);
    drop_updated(&mut states, written?, ran, &notes);
    states.get("web").copied()
}

#[test]
fn the_notes_outlive_a_restart_and_a_timer_file_that_cant_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let old = seen(&[("web", 50, "old", "web:1")]);
    // Nothing is kept in memory between these: each reads the file again.
    assert_eq!(check_at(data, 60, None, &old), None);
    // Updated by Podman at 200, after the file of 100, with no check that
    // could read a file before it.
    let new = seen(&[("web", 200, "new", "web:1")]);
    assert_eq!(check_at(data, 210, Some(100), &new), None);
    // A file that was unreadable meanwhile is judged by what ran then.
    let again = seen(&[("web", 400, "new", "web:1")]);
    assert_eq!(check_at(data, 350, None, &new), None);
    assert_eq!(
        check_at(data, 410, Some(300), &again),
        Some(UpdateState::Newer)
    );
    // Only its owner can read what is noted.
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(data.join(NOTES)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o077, 0);
}

#[test]
fn an_update_that_ended_well_is_noted_for_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let web = seen(&[("web", 50, "same", "web:1")]);
    assert_eq!(
        check_at(data, 110, Some(100), &web),
        Some(UpdateState::Newer)
    );
    // "Already up to date": not made again.
    updated(data, "web", None, 150);
    assert_eq!(
        check_at(data, 160, Some(100), &web),
        Some(UpdateState::Current)
    );
    // On Docker only this is noted: it goes once no file that old counts.
    updated(data, "on-docker", None, 160);
    updated(data, "web", None, 161 + FRESH_SECONDS);
    let kept = read_notes(data);
    assert!(kept.contains_key("web") && !kept.contains_key("on-docker"));
}

#[test]
fn a_timer_file_written_after_an_update_counts_again() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let web = seen(&[("web", 50, "same", "web:1")]);
    updated(data, "web", None, 150);
    assert_eq!(
        check_at(data, 210, Some(200), &web),
        Some(UpdateState::Newer)
    );
}

#[test]
fn another_tag_of_the_same_image_ends_what_was_said_of_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let latest = seen(&[("web", 50, "same", "web:latest")]);
    assert!(check_at(data, 110, Some(100), &latest).is_some());
    let pinned = seen(&[("web", 200, "same", "web:1.2")]);
    assert_eq!(check_at(data, 210, Some(100), &pinned), None);
    // Listed by its id only: the name says nothing either way.
    let unnamed = seen(&[("web", 200, "same", "")]);
    assert_eq!(
        check_at(data, 220, Some(100), &unnamed),
        Some(UpdateState::Newer)
    );
}

#[test]
fn a_stopped_quadlets_notes_wait_for_it_as_long_as_a_file_counts() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let both = seen(&[("web", 50, "old", "web:1"), ("db", 50, "db", "db:1")]);
    let one = seen(&[("db", 50, "db", "db:1")]);
    check_at(data, 60, None, &both);
    // Stopped: systemd removed its container. Started again, updated.
    check_at(data, 70, None, &one);
    let back = seen(&[("web", 200, "new", "web:1"), ("db", 50, "db", "db:1")]);
    assert_eq!(check_at(data, 210, Some(100), &back), None);
    // Gone for longer than a file is believed: forgotten.
    check_at(data, 210 + FRESH_SECONDS, None, &one);
    assert!(read_notes(data).contains_key("web"));
    check_at(data, 211 + FRESH_SECONDS, None, &one);
    assert!(!read_notes(data).contains_key("web"));
    // An engine that lists nothing didn't answer.
    check_at(data, 1000 + 2 * FRESH_SECONDS, None, &HashMap::new());
    assert!(read_notes(data).contains_key("db"));
}

#[test]
fn a_check_during_an_update_that_is_put_back_mixes_nothing_up() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let old = seen(&[("web", 50, "old", "web:1")]);
    check_at(data, 60, None, &old);
    // A check while the new one is tried; then the old one is back.
    check_at(data, 210, None, &seen(&[("web", 200, "new", "web:1")]));
    for now in [220, 230, 240] {
        check_at(data, now, None, &old);
    }
    let noted: Vec<String> = read_notes(data)["web"]
        .runs
        .iter()
        .map(|seen| seen.image.clone())
        .collect();
    assert_eq!(noted, ["old", "new", "old"]);
    // Made again on the old image after the next file: still waiting.
    let again = seen(&[("web", 400, "old", "web:1")]);
    assert_eq!(
        check_at(data, 410, Some(300), &again),
        Some(UpdateState::Newer)
    );
    // And updated for good: over.
    let new = seen(&[("web", 500, "new", "web:1")]);
    assert_eq!(check_at(data, 510, Some(300), &new), None);
}

#[test]
fn a_container_never_noted_keeps_the_files_word() {
    let dir = tempfile::tempdir().unwrap();
    let web = seen(&[("web", 200, "any", "web:1")]);
    assert_eq!(
        check_at(dir.path(), 210, Some(100), &web),
        Some(UpdateState::Newer)
    );
}

#[test]
fn the_notes_of_0_0_6_are_read_and_a_broken_file_is_as_good_as_none() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let write = |text: &str| std::fs::write(data.join(NOTES), text).unwrap();
    // Noted by 0.0.6: the file of 100 is about "old".
    write(r#"{"web":{"ran":"old","file":100,"about":"old"}}"#);
    let new = seen(&[("web", 200, "new", "web:1")]);
    assert_eq!(check_at(data, 210, Some(100), &new), None);
    write(r#"{"web":{"ran":"old","file":100,"about":"old"}}"#);
    let same = seen(&[("web", 200, "old", "web:1")]);
    assert_eq!(
        check_at(data, 210, Some(100), &same),
        Some(UpdateState::Newer)
    );
    // The layout before that, and half a file.
    for broken in [r#"{"web":[100,"old"]}"#, r#"{"web":{"ru"#, ""] {
        write(broken);
        assert!(read_notes(data).is_empty(), "{broken}");
        check_at(data, 220, None, &new);
        assert_eq!(read_notes(data)["web"].runs.len(), 1, "{broken}");
    }
}

#[test]
fn only_the_last_images_of_a_container_are_noted() {
    let mut notes = Notes::new();
    for made in 1..=20 {
        let image = format!("image{made}");
        note_runs(&mut notes, &seen(&[("web", made, &image, "web:1")]), made);
    }
    let runs = &notes["web"].runs;
    assert_eq!(runs.len(), MAX_SEEN);
    assert_eq!(runs.last().map(|seen| seen.made), Some(20));
}
