#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::progress::Step;

fn at(step: Step) -> UpdateProgress {
    UpdateProgress {
        of: "app".to_string(),
        step,
        plan: vec![Step::Downloading],
        ..UpdateProgress::default()
    }
}

#[test]
fn a_step_goes_at_once_and_other_changes_once_a_second() {
    let first = at(Step::Downloading);
    let mut more = first.clone();
    more.all_listed = true;
    let short = Duration::from_millis(100);
    let long = Duration::from_millis(GAP_MILLIS);
    assert!(due(None, &first, short));
    assert!(due(Some(&first), &at(Step::Stopping), short));
    assert!(!due(Some(&first), &more, short));
    assert!(due(Some(&first), &more, long));
    assert!(!due(Some(&first), &first.clone(), long));
    assert!(due(Some(&first), &first.clone(), AGAIN));
}

#[test]
fn nothing_is_told_without_steps() {
    let mut none = at(Step::Checking);
    none.plan.clear();
    assert!(!due(None, &none, AGAIN));
}
