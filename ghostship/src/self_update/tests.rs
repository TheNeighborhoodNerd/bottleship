#![allow(clippy::unwrap_used)]

use super::*;

fn found<'a>(running: &'a str, new: &'a str) -> Found<'a> {
    Found {
        same_image: false,
        refused: false,
        running,
        own: "0.0.7",
        new: Some(new),
        bottleship: "0.0.8",
    }
}

#[test]
fn nothing_older_or_newer_than_bottleship_is_taken() {
    let nightly = |time: &str| format!("0.0.8-nightly.{time}.gabc");
    assert_eq!(decide(&found("0.0.7", "0.0.8")), None);
    // A release built again under its number.
    assert_eq!(decide(&found("0.0.7", "0.0.7")), None);
    assert_eq!(decide(&found("0.0.7", "0.0.6")), Some(Ended::ImageOlder));
    assert_eq!(
        decide(&found("0.0.7", "0.0.9")),
        Some(Ended::BottleshipOlder)
    );
    assert_eq!(
        decide(&found(&nightly("202612251200"), &nightly("202612261100"))),
        None
    );
    assert_eq!(
        decide(&found(&nightly("202612261100"), &nightly("202612251200"))),
        Some(Ended::ImageOlder)
    );
    assert_eq!(
        decide(&found(&nightly("202612261100"), &nightly("202612261100"))),
        Some(Ended::AlreadyNewest)
    );
    // A release is newer than its nightlies, not the other way round.
    assert_eq!(decide(&found(&nightly("202612261100"), "0.0.8")), None);
    assert_eq!(
        decide(&found("0.0.8", &nightly("202612261100"))),
        Some(Ended::ImageOlder)
    );
    // An older nightly's label has no number.
    assert_eq!(decide(&found("nightly-d95744b6", "0.0.7")), None);
    assert_eq!(
        decide(&found("nightly-d95744b6", "0.0.6")),
        Some(Ended::ImageOlder)
    );
    for unread in ["", "latest", "nightly-d95744b6"] {
        assert_eq!(decide(&found("0.0.7", unread)), Some(Ended::NoVersion));
    }
    let same = Found {
        same_image: true,
        ..found("0.0.7", "0.0.7")
    };
    assert_eq!(decide(&same), Some(Ended::AlreadyNewest));
    let again = Found {
        refused: true,
        ..found("0.0.7", "0.0.8")
    };
    assert_eq!(decide(&again), Some(Ended::PutBackBefore));
}

#[test]
fn only_a_new_one_that_heard_bottleship_has_arrived() {
    let beat = crate::health::Beat {
        at: 130,
        started: 110,
        paired: true,
        connected: true,
        heard: 120,
    };
    assert!(arrived(&beat));
    // The old one's last heartbeat lies in the same folder, and goes before the
    // new one is started.
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("health.json"), "{}").unwrap();
    forget_beat(data.path()).unwrap();
    assert!(!data.path().join("health.json").exists());
    forget_beat(data.path()).unwrap();
    for not in [
        crate::health::Beat {
            connected: false,
            ..beat
        },
        crate::health::Beat { heard: 0, ..beat },
        crate::health::Beat { heard: 109, ..beat },
    ] {
        assert!(!arrived(&not), "{not:?}");
    }
}

fn paired(last_code_step: i64) -> Paired {
    Paired {
        bottleship: "http://bottleship.invalid".to_string(),
        machine: "m".to_string(),
        bottleship_key: [1; ghostship_proto::KEY_LEN],
        own_private: [2; ghostship_proto::KEY_LEN],
        own_public: [3; ghostship_proto::KEY_LEN],
        totp_secret: ["ABCD"; 8].concat(),
        paired_at: 1,
        allowed: None,
        code_on: Vec::new(),
        code_off: Vec::new(),
        unlocked_until: Some(5_000),
        wrong_codes: Vec::new(),
        codes_refused: false,
        last_code_step: Some(last_code_step),
        qr_shown: true,
    }
}

#[test]
fn a_put_back_state_gives_nothing_used_up_back() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    let file = data.join("ghostship.json");
    paired(10).save(&file).unwrap();
    std::fs::write(data.join("passkey-once"), "old").unwrap();
    copy_state(data).unwrap();

    // The new version used a later code and rewrote its state.
    let mut later = paired(20_000);
    later.codes_refused = true;
    later.machine = "changed".to_string();
    later.save(&file).unwrap();

    restore_state(data, 900_000).unwrap();
    let back = Paired::load(&file).unwrap();
    assert_eq!(back.machine, "m");
    assert_eq!(back.unlocked_until, None);
    assert_eq!(back.last_code_step, Some(30_000));
    assert!(back.codes_refused);
    assert!(!data.join("passkey-once").exists());
}

fn journal_for(run: u64) -> Journal {
    Journal {
        run,
        started: 1,
        bottleship: "0.0.7".to_string(),
        socket: "/run/podman/podman.sock".to_string(),
        systemd: None,
        name: "ghostship".to_string(),
        old_id: "a".to_string(),
        old_image: "b".to_string(),
        reference: "ghcr.io/example/ghostship:latest".to_string(),
        runs: Runs::Container,
        userns: None,
        restart_policy: None,
        restart_retries: None,
        stage: Stage::Fetch,
        new_image: None,
        new_id: None,
        to: None,
        from: "0.0.7".to_string(),
        swapped: 0,
        arrived: false,
        left: false,
        before_previous: None,
        failed: None,
        tries: 0,
        starts: 0,
    }
}

#[tokio::test]
async fn the_new_one_is_never_removed_when_there_is_no_old_one() {
    // The engine knows no container: the old one went when the new one arrived.
    let (_folder, docker, removed) = engine(404, 404);
    assert!(
        helper::new_gone(&docker, &journal_for(7), false)
            .await
            .is_err()
    );
    assert!(removed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_engine_that_cannot_say_keeps_the_new_one_too() {
    let (_folder, docker, removed) = engine(500, 500);
    assert!(
        helper::new_gone(&docker, &journal_for(7), false)
            .await
            .is_err()
    );
    assert!(removed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_wrecked_new_one_does_not_hold_up_the_last_try() {
    // The new one can't be described, the old one can. A 503 isn't a wreck,
    // so nothing clears it away first.
    let (_folder, docker, removed) = engine(503, 200);
    let journal = Journal {
        name: "ghostship-update".to_string(),
        ..journal_for(7)
    };
    assert!(helper::new_gone(&docker, &journal, false).await.is_err());
    assert!(helper::new_gone(&docker, &journal, true).await.is_ok());
    assert!(removed.lock().unwrap().is_empty());
}

#[test]
fn only_the_helper_of_a_run_is_left_out_of_host_watch() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    assert!(!helper_of_a_run(data, 100, "ghostship-update", true));
    write(data, &journal_for(7)).unwrap();
    assert!(helper_of_a_run(data, 100, "ghostship-update", true));
    assert!(!helper_of_a_run(data, 100, "ghostship-update", false));
    assert!(!helper_of_a_run(data, 100, "something", true));
}

#[test]
fn a_closed_run_leaves_only_its_outcome() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    std::fs::write(data.join("registries.json"), "{}").unwrap();
    let going = journal_for(7);
    write(data, &going).unwrap();
    copy_state(data).unwrap();
    assert!(open(data));
    assert_eq!(journal(data), Some(going.clone()));
    tidy(data);
    assert!(folder(data).join("state/registries.json").exists());

    assert!(started_by_update(data, 50));
    close(data, &going, Ended::DidntReach, 50);
    assert!(!open(data) && !folder(data).join("state").exists());
    assert!(started_by_update(data, 60));
    assert!(!started_by_update(data, 500));
    let (said, had) = outcome(data).unwrap();
    assert_eq!(
        (said.run, said.ended, said.result),
        (7, 50, Ended::DidntReach)
    );
    assert!(!had);
    kept(data, 6);
    assert!(!outcome(data).unwrap().1);
    kept(data, 7);
    assert!(outcome(data).unwrap().1);
}

#[test]
fn what_is_taken_away_during_a_run_stays_away_after_a_put_back() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    let names = ["ghostship.json", "passkeys", "watch.json"];
    for name in names {
        std::fs::write(data.join(name), "{}").unwrap();
    }
    copy_state(data).unwrap();
    crate::config::Paired::forget(&data.join("ghostship.json")).unwrap();
    crate::approve::forget(data).unwrap();
    crate::watch::forget(data);
    restore_state(data, 1000).unwrap();
    for name in names {
        assert!(!data.join(name).exists(), "{name}");
    }
}

#[test]
fn a_journal_that_cant_be_read_just_now_is_left() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    assert!(no_run(data));
    std::fs::write(data.join("registries.json"), "{}").unwrap();
    copy_state(data).unwrap();
    // A folder in its place can't be read, and says nothing of a run.
    std::fs::create_dir(journal_file(data)).unwrap();
    assert!(!no_run(data));
    tidy(data);
    assert!(folder(data).join("state/registries.json").exists());
    std::fs::remove_dir(journal_file(data)).unwrap();
    std::fs::write(journal_file(data), "not a journal").unwrap();
    assert!(no_run(data));
    tidy(data);
    assert!(!open(data) && !folder(data).join("state").exists());
}

/// An engine that answers an inspect of the helper with `status`, of anything
/// else with `own`, and any removal with "done"; it notes the removals.
fn engine(
    status: u16,
    own: u16,
) -> (
    tempfile::TempDir,
    bollard::Docker,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("engine.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let removed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let noted = removed.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let noted = noted.clone();
            tokio::spawn(async move {
                let mut request = vec![0; 4096];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let (status, body) = if request.starts_with("DELETE") {
                    noted.lock().unwrap().push(request.clone());
                    (204, "")
                } else if request.contains("/ghostship-update/") {
                    (status, r#"{"message":"said so"}"#)
                } else {
                    (own, r#"{"message":"said so"}"#)
                };
                let answer = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                     connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    let docker = bollard::Docker::connect_with_unix(
        &socket.to_string_lossy(),
        30,
        bollard::API_DEFAULT_VERSION,
    )
    .unwrap();
    (folder, docker, removed)
}

#[tokio::test]
async fn only_a_name_with_nothing_usable_behind_it_is_freed() {
    // Half-made: the engine can't describe it, or has no container to show.
    for status in [500, 404] {
        let (_folder, docker, removed) = engine(status, 200);
        host::clear_wreck(&docker, "ghostship-update").await;
        assert_eq!(removed.lock().unwrap().len(), 1, "{status}");
    }
    // One it can describe, one it is only busy about, and an engine that
    // can't describe anything: all left.
    for (status, own) in [(200, 200), (503, 200), (500, 500)] {
        let (_folder, docker, removed) = engine(status, own);
        host::clear_wreck(&docker, "ghostship-update").await;
        assert!(removed.lock().unwrap().is_empty(), "{status} {own}");
    }
}
