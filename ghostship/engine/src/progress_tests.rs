#![allow(clippy::unwrap_used)]

use super::*;
use bollard::models::ProgressDetail;

fn line(id: &str, status: &str, current: i64, total: i64) -> CreateImageInfo {
    CreateImageInfo {
        id: Some(id.to_string()),
        status: Some(status.to_string()),
        progress_detail: Some(ProgressDetail {
            current: Some(current),
            total: Some(total),
        }),
        ..CreateImageInfo::default()
    }
}

#[test]
fn parts_follow_the_engines_lines() {
    let (tracker, seen) = Tracker::new("app", false);
    tracker.pulled(&line("latest", "Pulling from library/app", 0, 0));
    tracker.pulled(&line("aaaaaaaaaaaa", "Already exists", 0, 0));
    tracker.pulled(&line("bbbbbbbbbbbb", "Pulling fs layer", 0, 0));
    tracker.pulled(&line("bbbbbbbbbbbb", "Downloading", 4, 10));
    tracker.pulled(&line("cccccccccccc", "Waiting", 0, 0));
    let parts = seen.borrow().parts.clone();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].state, PartState::Here);
    assert_eq!(
        (parts[1].state, parts[1].got, parts[1].total),
        (PartState::Downloading, 4, 10)
    );
    assert_eq!(parts[2].state, PartState::Waiting);
    tracker.pull_done();
    let parts = seen.borrow().parts.clone();
    assert_eq!(parts[0].state, PartState::Here);
    assert_eq!((parts[1].state, parts[1].got), (PartState::Done, 10));
}

#[test]
fn a_done_part_stays_done_and_there_is_a_most() {
    let (tracker, seen) = Tracker::new("app", false);
    tracker.pulled(&line("aaaaaaaaaaaa", "Pull complete", 0, 0));
    tracker.pulled(&line("aaaaaaaaaaaa", "Downloading", 1, 2));
    assert_eq!(seen.borrow().parts[0].state, PartState::Done);
    for n in 0..MAX_PARTS + 9 {
        tracker.pulled(&line(&format!("{n:012x}"), "Waiting", 0, 0));
    }
    assert_eq!(seen.borrow().parts.len(), MAX_PARTS);
    assert_eq!(seen.borrow().problem(), None);
}

#[test]
fn a_silent_tracker_takes_everything() {
    let tracker = Tracker::silent();
    tracker.step(Step::Stopping);
    tracker.pulled(&line("aaaaaaaaaaaa", "Waiting", 0, 0));
}
