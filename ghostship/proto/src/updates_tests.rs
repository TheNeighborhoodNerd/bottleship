#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::Container;

fn item(n: usize, why: &str, volumes: usize) -> UpdateItem {
    UpdateItem {
        change: None,
        container: format!("app-{n:03}-{}", "x".repeat(40)),
        image: format!("registry.example.com/owner/app-{n:03}:1.2.3"),
        state: UpdateState::Newer,
        source: UpdateSource::Registry,
        can_update: false,
        why_not: Some(why.to_string()),
        quadlet: n.is_multiple_of(2),
        volumes: (0..volumes)
            .map(|v| format!("{v}-{}", "v".repeat(80)))
            .collect(),
        version: None,
    }
}

#[test]
fn report_fits_one_message() {
    let why = "w".repeat(400);
    let items = (0..220)
        .map(|n| item(n, &why, if n < 50 { 8 } else { 0 }))
        .collect();
    let report = fit(UpdateReport {
        at: 1,
        checked_at: 1,
        items,
        podman_error: Some("e".repeat(500)),
    });
    assert!(report.items.len() <= MAX_ITEMS);
    assert!(size(&report) <= REPORT_BUDGET);
    assert_eq!(
        report.podman_error.as_ref().map(|e| e.chars().count()),
        Some(MAX_PODMAN_ERROR)
    );
    assert!(report.items.iter().all(|i| {
        i.volumes.len() <= MAX_VOLUMES
            && i.volumes
                .iter()
                .all(|v| v.chars().count() <= MAX_VOLUME_NAME)
    }));
    // Volume names go from the last items first.
    let with_volumes: Vec<bool> = report
        .items
        .iter()
        .take(50)
        .map(|i| !i.volumes.is_empty())
        .collect();
    if let Some(first_empty) = with_volumes.iter().position(|has| !has) {
        assert!(with_volumes[first_empty..].iter().all(|has| !has));
    }
}

#[test]
fn a_small_report_is_kept_whole() {
    let report = UpdateReport {
        at: 1,
        checked_at: 1,
        items: vec![item(1, "busy", 2)],
        podman_error: None,
    };
    let fitted = fit(report.clone());
    assert_eq!(fitted.items[0].why_not.as_deref(), Some("busy"));
    assert_eq!(fitted.items[0].volumes.len(), 2);
    assert!(fitted.items[0].volumes[0].chars().count() <= MAX_VOLUME_NAME);
}

#[test]
fn states_are_snake_case_words() {
    let json = serde_json::to_string(&UpdateState::Newer).unwrap();
    assert_eq!(json, "\"newer\"");
    let json = serde_json::to_string(&UpdateSource::Podman).unwrap();
    assert_eq!(json, "\"podman\"");
}

#[test]
fn old_bottleship_reads_a_container_with_protected() {
    // An older Ghostship's container, without the field, still reads.
    let old = r#"{"name":"web","image":"nginx","state":"running","status":"Up","health":null,"ports":[]}"#;
    let read: Container = serde_json::from_str(old).unwrap();
    assert!(!read.protected);
    // A false field is not written, so an older Bottleship never sees it.
    let written = serde_json::to_string(&read).unwrap();
    assert!(!written.contains("protected"), "{written}");
    // The same for a pod, which an older Ghostship doesn't name.
    assert!(read.pod.is_none() && !written.contains("pod"), "{written}");
    let protected = Container {
        oom_killed: false,
        pod: None,
        protected: true,
        labels: Vec::new(),
        ..read
    };
    assert!(
        serde_json::to_string(&protected)
            .unwrap()
            .contains("\"protected\":true")
    );
}

#[test]
fn check_now_waits_ten_minutes() {
    assert!(!too_soon(None, 1_000));
    assert!(too_soon(Some(1_000), 1_000 + CHECK_GAP_SECONDS - 1));
    assert!(!too_soon(Some(1_000), 1_000 + CHECK_GAP_SECONDS));
    // A clock that went back doesn't lock it.
    assert!(!too_soon(Some(5_000), 1_000));
}

#[test]
fn the_requests_carry_their_time() {
    let wanted = crate::ToGhostship::UpdatesWanted(crate::Ping { at: 7 });
    assert_eq!((wanted.at(), wanted.id()), (7, None));
    let check = crate::ToGhostship::CheckUpdates(UpdateCheckRequest { id: 3, at: 9 });
    assert_eq!((check.at(), check.id()), (9, Some(3)));
}

#[test]
fn a_reason_with_the_label_to_add_is_not_cut() {
    // The longest usual reason is about 180 characters before the name.
    let why = "w".repeat(260);
    let report = UpdateReport {
        at: 1,
        checked_at: 1,
        items: vec![item(1, &why, 0)],
        podman_error: None,
    };
    assert_eq!(fit(report).items[0].why_not.as_deref(), Some(why.as_str()));
}
