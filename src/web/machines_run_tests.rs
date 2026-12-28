#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use ghostship_proto::progress::{Part, PartState, Step, UpdateProgress};

use super::*;
use crate::machines::progress::Seen;

fn run(state: ItemState, told: Told) -> Run {
    Run {
        token: "t".into(),
        job: Job::Act(ghostship_proto::ContainerAction::Update),
        told: vec![told],
        back: None,
        items: vec![("m".into(), "web".into(), state)],
        names: HashMap::from([("m".to_string(), "media-box".to_string())]),
        started: 0,
    }
}

fn seen(step: Step, put_back: bool) -> Seen {
    Seen {
        progress: UpdateProgress {
            of: "web".into(),
            step,
            plan: vec![Step::Downloading, Step::Stopping, Step::Watching],
            parts: vec![
                Part {
                    id: "aaaaaaaaaaaa".into(),
                    state: PartState::Here,
                    ..Part::default()
                },
                Part {
                    id: "bbbbbbbbbbbb".into(),
                    state: PartState::Downloading,
                    got: 5_000_000,
                    total: 20_000_000,
                },
            ],
            all_listed: true,
            ..UpdateProgress::default()
        },
        rates: HashMap::from([("bbbbbbbbbbbb".to_string(), 5_000_000)]),
        reached: if put_back { Step::Watching } else { step },
        put_back,
    }
}

#[test]
fn a_download_is_drawn_from_what_the_engine_said() {
    let told = Told {
        seen: Some(seen(Step::Downloading, false)),
        ..Told::default()
    };
    let page = run_cards(&run(ItemState::Working, told)).into_string();
    assert!(
        page.contains("1 of 2 parts already here, 0 of 1 done"),
        "{page}"
    );
    assert!(page.contains("5.0 / 20 MB"), "{page}");
    assert!(page.contains("3 s left"), "{page}");
    assert!(
        page.contains("bbbbbbbbbbbb: Downloading 5.0 / 20 MB"),
        "{page}"
    );
    assert!(page.contains(" open"), "{page}");
}

#[test]
fn a_failed_one_keeps_its_details_and_marks_the_step() {
    let told = Told {
        seen: Some(seen(Step::PuttingBack, true)),
        ..Told::default()
    };
    let why = "stopped <again>".to_string();
    let page = run_cards(&run(ItemState::Refused(why), told)).into_string();
    assert!(page.contains("class=\"failed\""), "{page}");
    assert!(page.contains(words::BULK_DETAILS), "{page}");
    assert!(page.contains("stopped &lt;again&gt;"), "{page}");
    assert!(!page.contains("stopped <again>"), "{page}");
}

#[test]
fn a_reason_the_line_says_in_full_is_not_said_again() {
    let why = words::BULK_NO_ANSWER.to_string();
    let page = run_cards(&run(ItemState::Refused(why), Told::default())).into_string();
    assert!(page.contains(words::BULK_NO_ANSWER), "{page}");
    assert!(!page.contains("<details"), "{page}");
    assert!(!page.contains("run-problem"), "{page}");
}

#[test]
fn an_old_ghostship_is_named_with_nothing_to_open() {
    let told = Told {
        silent: true,
        ..Told::default()
    };
    let page = run_cards(&run(ItemState::Working, told)).into_string();
    assert!(page.contains("Update Ghostship on media-box"), "{page}");
    assert!(!page.contains("<details"), "{page}");
}

#[test]
fn only_a_result_that_needs_a_look_says_so() {
    use ghostship_proto::UpdateOutcome;
    for (outcome, word) in [
        (UpdateOutcome::Broken, words::RUN_BY_HAND),
        (UpdateOutcome::NotUpdated, words::RUN_NOT_UPDATED),
        (UpdateOutcome::PutBack, words::RUN_NOT_UPDATED),
    ] {
        let (answer, by_hand) = crate::machines::answered(outcome, "why".to_string());
        assert_eq!(
            answer,
            crate::machines::Answer::Refused("why".to_string()),
            "{outcome:?} is a failure"
        );
        let told = Told {
            seen: Some(seen(Step::Watching, false)),
            by_hand,
            ..Told::default()
        };
        let page = run_cards(&run(ItemState::Refused("why".to_string()), told)).into_string();
        assert!(page.contains(word), "{outcome:?}: {page}");
        let other = match by_hand {
            true => words::RUN_NOT_UPDATED,
            false => words::RUN_BY_HAND,
        };
        assert!(!page.contains(other), "{outcome:?}: {page}");
    }
}
