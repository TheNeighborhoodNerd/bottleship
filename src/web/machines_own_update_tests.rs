#![allow(clippy::unwrap_used)]
use super::*;
use ghostship_proto::self_update::{Blocked, Ended, RunsAs};

fn ended(end: End) -> OwnUpdate {
    OwnUpdate {
        id: 1,
        run: "run".into(),
        machine: "m1".into(),
        name: "attic".into(),
        asked_by: None,
        state: State::Ended(end),
        asked_at: Some(100),
        ended_at: Some(160),
        version_before: Some("0.0.7".into()),
        version_after: None,
        runs_as: RunsAs::RootQuadlet,
        unit: None,
        auto_update: true,
    }
}

fn host(version: &str) -> Machine {
    Machine {
        id: "m1".into(),
        name: "attic".into(),
        paired: true,
        hostname: "attic".into(),
        version: version.into(),
        os: "linux".into(),
        arch: "x86_64".into(),
        allowed: vec!["stats".into(), "logs".into()],
        made_at: 0,
        paired_at: Some(0),
        last_seen: Some(0),
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        containers_problem_facts: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: Vec::new(),
    }
}

#[test]
fn commands_show_only_when_someone_has_to_go_to_the_host() {
    let lost = help(&ended(End::Lost)).into_string();
    assert!(lost.contains(own::ON_THE_HOST), "{lost}");
    // It would only fetch the same one again when the old one is back.
    assert!(!lost.contains(own::AGAIN_BY_ITSELF), "{lost}");
    let back = help(&ended(End::Host(Ended::DidntReach))).into_string();
    assert!(back.contains(own::AGAIN_BY_ITSELF), "{back}");
    assert!(back.contains(own::AUTO_LINE), "{back}");
    for quiet in [
        End::Host(Ended::Updated),
        End::Host(Ended::AlreadyNewest),
        End::Refused(Blocked::Busy),
        End::NotAsked,
    ] {
        assert_eq!(help(&ended(quiet)).into_string(), "", "{quiet:?}");
    }
}

#[test]
fn a_failure_is_said_until_it_is_over_and_a_success_for_a_day() {
    let same = host("0.0.7");
    let newer = host("0.0.8");
    let back = ended(End::Host(Ended::DidntReach));
    assert!(still_worth_saying(&back, &same, true, 9_999_999));
    assert!(!still_worth_saying(&back, &newer, true, 200));
    let lost = ended(End::Lost);
    assert!(still_worth_saying(&lost, &same, false, 9_999_999));
    assert!(!still_worth_saying(&lost, &same, true, 200));
    let good = ended(End::Host(Ended::Updated));
    assert!(still_worth_saying(&good, &newer, true, 200));
    assert!(!still_worth_saying(
        &good,
        &newer,
        true,
        160 + SHOWN_SECONDS
    ));
}

#[test]
fn an_earlier_build_of_the_same_version_is_still_told_how_to_get_the_button() {
    assert!(!nothing_to_say(false, &Offer::TooOld));
    assert!(nothing_to_say(false, &Offer::Unknown));
    let page = too_old(&host(crate::VERSION)).into_string();
    assert!(page.contains(own::TOO_OLD), "{page}");
    assert!(!page.contains(&own::is_out(crate::VERSION)), "{page}");
}

#[test]
fn allowing_it_keeps_what_the_host_already_allows() {
    // What only the host's file sets is kept by the server, not by the form.
    let mut one = host("0.0.7");
    one.allowed.push("console".into());
    let form = allow_part(&one, None, true).into_string();
    assert!(!form.contains("console"), "{form}");
    for word in ["stats", "logs", WORD_UPDATE_GHOSTSHIP] {
        let field = ["name=\"allow\" value=\"", word, "\""].concat();
        assert_eq!(form.matches(&field).count(), 1, "{word}: {form}");
    }
    assert!(form.contains("name=\"code\""), "{form}");
    // No code set up: how to, and nothing to press.
    let none = allow_part(&host("0.0.7"), None, false).into_string();
    assert!(!none.contains("<form"), "{none}");
}

#[test]
fn a_co_admins_button_leaves_out_the_admins_hosts() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    db.execute_batch(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, owner, created_at)
         VALUES (1, 'Ada', 'ada', 'x', 'admin', 1, 1), (2, 'Sam', 'sam', 'x', 'admin', 0, 1);
         INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at, made_by)
         VALUES ('admins-host', 'a', 'a', '0.0.6', '', '', '', 1, 1),
                ('sams-host', 's', 's', '0.0.6', '', '', '', 1, 2);",
    )
    .unwrap();
    let hosts: Vec<Machine> = ["admins-host", "sams-host"]
        .into_iter()
        .map(|id| Machine {
            id: id.into(),
            ..host("0.0.6")
        })
        .collect();
    let left_out =
        |account| not_theirs(&db, Some(crate::auth::AccountId::new(account)), &hosts).unwrap();
    assert_eq!(left_out(2), ["admins-host"]);
    assert!(left_out(1).is_empty());
}

#[test]
fn a_press_for_the_most_hosts_leaves_room_for_the_confirmation() {
    // The password, the code and where Cancel goes, with some to spare.
    const { assert!(MOST_HOSTS + 6 <= crate::web::form::MAX_FIELDS) };
}

#[test]
fn hosts_a_stopped_run_never_got_to_are_not_counted_as_finished() {
    let done = ended(End::Host(Ended::DidntStart));
    let with = |state| OwnUpdate {
        state,
        ..done.clone()
    };
    let (never, waiting) = (with(State::NotStarted), with(State::Waiting));
    let stopped = own::count(&[done.clone(), never.clone(), never]);
    assert_eq!(stopped, "1 of 3 finished, 2 not started");
    let going = own::count(&[done.clone(), waiting]);
    assert_eq!(going, "1 of 2 finished");
    assert_eq!(own::count(&[done.clone(), done]), "2 of 2 finished");
}
