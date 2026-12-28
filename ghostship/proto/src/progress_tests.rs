#![allow(clippy::unwrap_used)]

use super::*;

fn sample() -> UpdateProgress {
    UpdateProgress {
        of: "jellyfin".to_string(),
        stack: false,
        step: Step::PuttingBack,
        plan: vec![Step::Downloading, Step::Watching],
        parts: vec![Part {
            id: "0123456789ab".to_string(),
            state: PartState::Downloading,
            got: 5,
            total: 9,
        }],
        all_listed: true,
        failed: Some(Step::Watching),
    }
}

#[test]
fn a_message_reads_back_as_sent() {
    let text = serde_json::to_string(&sample()).unwrap();
    assert!(text.contains("\"putting_back\""), "{text}");
    assert_eq!(
        serde_json::from_str::<UpdateProgress>(&text).unwrap(),
        sample()
    );
}

#[test]
fn words_of_a_newer_sender_are_other() {
    let read: UpdateProgress = serde_json::from_str(
        r#"{"of":"a","step":"polishing","parts":[{"id":"0123456789ab","state":"folding"}]}"#,
    )
    .unwrap();
    assert_eq!(read.step, Step::Other);
    assert_eq!(
        read.parts.first().map(|part| part.state),
        Some(PartState::Other)
    );
}

#[test]
fn what_cannot_be_right_is_refused() {
    assert_eq!(sample().problem(), None);
    let mut bad = sample();
    bad.of = "a\nb".to_string();
    assert!(bad.problem().is_some());
    let mut bad = sample();
    bad.parts = vec![Part {
        id: "<script>0000".to_string(),
        ..Part::default()
    }];
    assert!(bad.problem().is_some());
    let mut bad = sample();
    bad.parts = vec![Part::default(); MAX_PARTS + 1];
    assert!(bad.problem().is_some());
}
