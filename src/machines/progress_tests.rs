#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::progress::Part;

fn message(of: &str, step: Step, got: u64) -> UpdateProgress {
    UpdateProgress {
        of: of.to_string(),
        step,
        plan: vec![Step::Downloading],
        parts: vec![Part {
            id: "0123456789ab".to_string(),
            state: PartState::Downloading,
            got,
            total: u64::MAX,
        }],
        ..UpdateProgress::default()
    }
}

#[test]
fn only_what_was_asked_for_is_kept() {
    take("m-unasked", message("web", Step::Downloading, 1));
    assert_eq!(seen("m-unasked", "web", false), None);
    expect("m-asked", "web", false);
    take("m-asked", message("db", Step::Downloading, 1));
    take("m-other", message("web", Step::Downloading, 1));
    assert_eq!(seen("m-asked", "web", false), None);
    take("m-asked", message("web", Step::Downloading, 1));
    let kept = seen("m-asked", "web", false).unwrap();
    assert_eq!(kept.progress.parts[0].total, MOST_BYTES);
    assert_eq!(seen("m-asked", "web", true), None);
    assert!(finish("m-asked", "web", false).is_some());
    assert_eq!(seen("m-asked", "web", false), None);
}

#[test]
fn two_runs_share_a_watch_until_both_end() {
    expect("m-two", "web", false);
    expect("m-two", "web", false);
    take("m-two", message("web", Step::Downloading, 1));
    assert!(finish("m-two", "web", false).is_some());
    assert!(seen("m-two", "web", false).is_some());
    finish("m-two", "web", false);
    assert_eq!(seen("m-two", "web", false), None);
}

#[test]
fn speed_and_the_failed_step_follow_from_the_messages() {
    let rates = speeds(
        &message("web", Step::Downloading, 100),
        &message("web", Step::Downloading, 600),
        &HashMap::new(),
        Duration::from_millis(500),
    );
    assert_eq!(rates.get("0123456789ab"), Some(&1000));
    let watching = after(None, message("web", Step::Watching, 600), rates.clone());
    let back = after(
        Some(watching),
        message("web", Step::PuttingBack, 600),
        rates.clone(),
    );
    assert!(back.put_back);
    assert_eq!(back.reached, Step::Watching);
    let mut quick = message("web", Step::PuttingBack, 600);
    quick.failed = Some(Step::Starting);
    assert_eq!(after(None, quick, rates).reached, Step::Starting);
}

#[test]
fn a_part_that_stands_still_loses_its_speed() {
    expect("m-still", "web", false);
    take("m-still", message("web", Step::Downloading, 100));
    std::thread::sleep(GAP);
    take("m-still", message("web", Step::Downloading, 600));
    assert_eq!(seen("m-still", "web", false).unwrap().rates.len(), 1);
    if let Some(one) = watched().get_mut(&key("m-still", "web", false)) {
        for at in one.moved.values_mut() {
            *at = Instant::now().checked_sub(STILL).unwrap();
        }
    }
    // The same bytes said again, as Ghostship does while nothing moves.
    take("m-still", message("web", Step::Downloading, 600));
    assert!(seen("m-still", "web", false).unwrap().rates.is_empty());
    finish("m-still", "web", false);
}

#[test]
fn only_the_parts_last_named_are_followed() {
    expect("m-named", "web", false);
    for id in ["0000000000aa", "0000000000bb", "0000000000cc"] {
        let mut said = message("web", Step::Downloading, 1);
        said.parts[0].id = id.to_string();
        take("m-named", said);
    }
    assert_eq!(
        watched()
            .get(&key("m-named", "web", false))
            .map(|one| one.moved.len()),
        Some(1)
    );
    finish("m-named", "web", false);
}
