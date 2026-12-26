#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

const HOSTS: [&str; 3] = ["machine-aa", "machine-bb", "machine-cc"];

fn db() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    for host in HOSTS {
        db.execute(
            "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
             VALUES (?1, ?1, 'h', '0.0.7', 'linux', 'x86_64', '', 1)",
            [host],
        )
        .unwrap();
    }
    db
}

fn hosts(count: usize) -> Vec<(String, Status)> {
    HOSTS
        .iter()
        .take(count)
        .map(|host| ((*host).to_owned(), Status::default()))
        .collect()
}

fn states(db: &Connection, run: &str) -> Vec<State> {
    of_run(db, run)
        .unwrap()
        .into_iter()
        .map(|one| one.state)
        .collect()
}

fn first(db: &Connection) -> OwnUpdate {
    newest(db, HOSTS[0]).unwrap().unwrap()
}

/// Asks the next host of a run.
fn ask_next(db: &Connection, now: i64) -> OwnUpdate {
    let one = next(db, "run", now).unwrap().unwrap();
    assert!(asked(db, &one, now).unwrap());
    one
}

fn report(run: u64, result: Ended) -> Outcome {
    Outcome {
        run,
        from: "0.0.7".to_owned(),
        to: Some("0.0.8".to_owned()),
        result,
        ..Outcome::default()
    }
}

#[test]
fn hosts_go_one_at_a_time_and_stop_at_the_first_that_fails() {
    let db = db();
    assert!(begin(&db, "run", &hosts(3), None, 100).unwrap());
    let one = ask_next(&db, 100);
    assert_eq!(one.machine, HOSTS[0]);
    assert_eq!(one.version_before.as_deref(), Some("0.0.7"));
    assert!(!asked(&db, &one, 101).unwrap(), "asked once");
    assert_eq!(next(&db, "run", 101).unwrap(), None, "still going");
    reported(&db, HOSTS[0], report(one.id, Ended::AlreadyNewest), 110).unwrap();
    let two = ask_next(&db, 120);
    assert_eq!(two.machine, HOSTS[1]);
    reported(&db, HOSTS[1], report(two.id, Ended::DidntReach), 130).unwrap();
    assert_eq!(next(&db, "run", 130).unwrap(), None);
    assert_eq!(
        states(&db, "run"),
        [
            State::Ended(End::Host(Ended::AlreadyNewest)),
            State::Ended(End::Host(Ended::DidntReach)),
            State::NotStarted,
        ]
    );
}

#[test]
fn a_host_has_one_update_open_however_often_it_is_asked() {
    let db = db();
    assert!(begin(&db, "run", &hosts(1), None, 100).unwrap());
    assert!(!begin(&db, "again", &hosts(1), None, 100).unwrap());
    // The others of a later run still get theirs.
    assert!(begin(&db, "more", &hosts(3), None, 100).unwrap());
    assert_eq!(of_run(&db, "more").unwrap().len(), 2);
    let gone = [("machine-gone".to_owned(), Status::default())];
    assert!(!begin(&db, "none", &gone, None, 100).unwrap());
    let one = ask_next(&db, 100);
    end(&db, &one, End::Refused(Blocked::Busy), None, 101).unwrap();
    assert_eq!(first(&db).state, State::Ended(End::Refused(Blocked::Busy)));
    assert!(begin(&db, "later", &hosts(1), None, 200).unwrap());
}

#[test]
fn only_the_host_that_was_asked_says_how_it_ended_and_only_once() {
    let db = db();
    begin(&db, "run", &hosts(2), None, 100).unwrap();
    let waiting = next(&db, "run", 100).unwrap().unwrap();
    let says = |host: &str, run: u64, ended: Ended| {
        reported(&db, host, report(run, ended), 110)
            .unwrap()
            .is_some()
    };
    assert!(!says(HOSTS[0], waiting.id, Ended::Updated), "never asked");
    let one = ask_next(&db, 100);
    assert!(!says(HOSTS[1], one.id, Ended::Updated), "another host");
    assert!(!says(HOSTS[0], one.id ^ 1, Ended::Updated), "another run");
    assert!(!says(HOSTS[0], u64::MAX, Ended::Updated), "too big");
    assert_eq!(first(&db).state, State::Going);
    assert!(says(HOSTS[0], one.id, Ended::DidntReach));
    assert!(!says(HOSTS[0], one.id, Ended::Updated));
    assert!(!end(&db, &one, End::Lost, None, 120).unwrap());
    assert_eq!(first(&db).state, State::Ended(End::Host(Ended::DidntReach)));
}

#[test]
fn a_host_that_stays_away_is_lost_until_it_reports_after_all() {
    let db = db();
    begin(&db, "run", &hosts(2), None, 100).unwrap();
    let one = ask_next(&db, 100);
    // A slow download with the host on the line isn't silence.
    assert!(look(&db, |_| true, 1000).unwrap().is_empty());
    let away = |now| look(&db, |_| false, now).unwrap().len();
    assert_eq!(away(1000 + AWAY_SECONDS - 1), 0);
    let late = 1000 + AWAY_SECONDS;
    assert_eq!(away(late), 1);
    assert_eq!(away(late), 0, "told once");
    assert_eq!(first(&db).state, State::Ended(End::Lost));
    assert_eq!(next(&db, "run", late).unwrap(), None);
    let back = reported(&db, HOSTS[0], report(one.id, Ended::Updated), late + 60).unwrap();
    assert_eq!(back.unwrap().version_after.as_deref(), Some("0.0.8"));
    assert_eq!(
        states(&db, "run"),
        [State::Ended(End::Host(Ended::Updated)), State::NotStarted]
    );
}

#[test]
fn no_update_goes_on_for_ever_even_with_its_host_on_the_line() {
    let db = db();
    begin(&db, "run", &hosts(1), None, 100).unwrap();
    ask_next(&db, 100);
    assert!(look(&db, |_| true, 99 + MOST_SECONDS).unwrap().is_empty());
    assert_eq!(look(&db, |_| true, 100 + MOST_SECONDS).unwrap().len(), 1);
}

#[test]
fn after_a_restart_nothing_waits_and_what_was_going_still_reports() {
    let db = db();
    begin(&db, "run", &hosts(3), None, 100).unwrap();
    let one = ask_next(&db, 100);
    // Bottleship was off for longer than a host may be away.
    let started = 200 + AWAY_SECONDS;
    after_a_start(&db, started).unwrap();
    assert_eq!(
        states(&db, "run"),
        [State::Going, State::NotStarted, State::NotStarted]
    );
    assert!(look(&db, |_| false, started + 60).unwrap().is_empty());
    assert!(
        reported(&db, HOSTS[0], report(one.id, Ended::Updated), started + 61)
            .unwrap()
            .is_some()
    );
    assert_eq!(next(&db, "run", started + 62).unwrap(), None);
}

#[test]
fn old_ones_go_and_a_removed_hosts_go_with_it() {
    let db = db();
    begin(&db, "run", &hosts(3), None, 100).unwrap();
    let one = ask_next(&db, 100);
    end(&db, &one, End::Lost, None, 100).unwrap();
    let month = 100 + KEPT_DAYS * 24 * 60 * 60;
    tidy(&db, month).unwrap();
    assert_eq!(of_run(&db, "run").unwrap().len(), 3);
    tidy(&db, month + 1).unwrap();
    assert_eq!(of_run(&db, "run").unwrap().len(), 2, "waiting isn't old");
    db.execute("DELETE FROM machines WHERE id = ?1", [HOSTS[1]])
        .unwrap();
    assert_eq!(of_run(&db, "run").unwrap().len(), 1);
}

#[test]
fn every_end_is_read_back_as_it_was_kept() {
    let ends = [
        End::Lost,
        End::NotAsked,
        End::Refused(Blocked::TooSoon),
        End::Refused(Blocked::Pinned),
        End::Host(Ended::Updated),
        End::Host(Ended::PutBackBefore),
        End::Host(Ended::Stuck),
        End::Host(Ended::Other),
    ];
    for end in ends {
        let (outcome, refused) = end.words();
        assert_eq!(End::from_words(&outcome, refused), end);
        assert_eq!(end.went_well(), end == End::Host(Ended::Updated));
    }
}

#[test]
fn how_a_host_runs_it_is_kept_only_as_plain_names() {
    let db = db();
    let status = |name: &str| Status {
        runs_as: RunsAs::UserQuadlet,
        name: Some(name.to_owned()),
        auto_update: true,
        ..Status::default()
    };
    let hosts = [
        (HOSTS[0].to_owned(), status("ghostship.service")),
        (HOSTS[1].to_owned(), status("ghostship; reboot")),
    ];
    begin(&db, "run", &hosts, None, 100).unwrap();
    let kept = of_run(&db, "run").unwrap();
    assert_eq!(kept[0].runs_as, RunsAs::UserQuadlet);
    assert!(kept[0].auto_update);
    assert_eq!(kept[0].unit.as_deref(), Some("ghostship.service"));
    assert_eq!(kept[1].unit, None);
}

#[test]
fn the_steps_say_how_far_it_is() {
    use Mark::{Done, Failed, Now as At, Todo};
    let db = db();
    begin(&db, "run", &hosts(1), None, 100).unwrap();
    assert_eq!(
        first(&db).marks(Now::Checking),
        None,
        "its turn hasn't come"
    );
    let one = ask_next(&db, 100);
    let marks = |told, connected| first(&db).marks(Now::of(told, connected));
    assert_eq!(marks(None, true), Some([At, Todo, Todo, Todo]));
    assert_eq!(
        marks(Some(Step::Restarting), true),
        Some([Done, At, Todo, Todo])
    );
    assert_eq!(
        marks(Some(Step::Restarting), false),
        Some([Done, Done, At, Todo])
    );
    reported(&db, HOSTS[0], report(one.id, Ended::DidntReach), 110).unwrap();
    assert_eq!(marks(None, true), Some([Done, Done, Failed, Todo]));
}
