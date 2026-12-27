use super::*;
use ghostship_proto::inspect::{EnvVar, Health};
use ghostship_proto::storage::{ImageUse, StoragePage, StoragePart};

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-m".into(),
        name: "box".into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
        made_at: 0,
        paired_at: Some(0),
        last_seen: None,
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        containers_problem_facts: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: features.iter().map(|word| (*word).to_string()).collect(),
    }
}

#[test]
fn an_older_ghostship_is_refused_before_anything_is_sent() {
    let old = machine(&[], &["inspect", "containers"]);
    assert_eq!(
        refusal(&old, FEATURE_INSPECT, "inspect"),
        Some(words::UPDATE_GHOSTSHIP.to_string())
    );
    let new = machine(&[FEATURE_INSPECT], &["containers"]);
    assert_eq!(
        refusal(&new, FEATURE_INSPECT, "inspect"),
        Some(words::not_allowed("inspect"))
    );
    let allowed = machine(&[FEATURE_INSPECT], &["inspect"]);
    assert_eq!(refusal(&allowed, FEATURE_INSPECT, "inspect"), None);
    let mut unpaired = allowed;
    unpaired.paired = false;
    assert!(refusal(&unpaired, FEATURE_INSPECT, "inspect").is_some());
}

#[test]
fn check_again_is_never_sent_to_a_ghostship_that_did_not_list_it() {
    use ghostship_proto::trouble::{ContainersNowRequest, FEATURE_CONTAINERS_NOW};
    let ask = ToGhostship::ContainersNow(ContainersNowRequest { id: 1, at: 0 });
    // The delivery loop drops a request whose feature the Hello didn't list.
    assert_eq!(feature_for(&ask), Some(FEATURE_CONTAINERS_NOW));
    // The page's own path refuses it first: an older Ghostship, no allow word.
    let older = machine(&[], &["containers"]);
    assert_eq!(
        refusal(&older, FEATURE_CONTAINERS_NOW, "containers"),
        Some(words::UPDATE_GHOSTSHIP.to_string())
    );
    let not_allowed = machine(&[FEATURE_CONTAINERS_NOW], &[]);
    assert_eq!(
        refusal(&not_allowed, FEATURE_CONTAINERS_NOW, "containers"),
        Some(words::not_allowed("containers"))
    );
    let fine = machine(&[FEATURE_CONTAINERS_NOW], &["containers"]);
    assert_eq!(refusal(&fine, FEATURE_CONTAINERS_NOW, "containers"), None);
}

#[test]
fn every_new_request_names_its_feature() {
    let at = 0;
    let checks = [
        (
            ToGhostship::Inspect(ghostship_proto::inspect::InspectRequest {
                id: 1,
                at,
                container: "web".into(),
            }),
            Some(FEATURE_INSPECT),
        ),
        (
            ToGhostship::Storage(ghostship_proto::storage::StorageRequest {
                id: 1,
                at,
                container_sizes: false,
            }),
            Some(FEATURE_STORAGE),
        ),
        (
            ToGhostship::Pods(ghostship_proto::podman::PodsRequest { id: 1, at }),
            Some(FEATURE_PODS),
        ),
        (ToGhostship::Forget(ghostship_proto::Ping { at }), None),
        (
            ToGhostship::ContainersNow(ghostship_proto::trouble::ContainersNowRequest {
                id: 1,
                at,
            }),
            Some(ghostship_proto::trouble::FEATURE_CONTAINERS_NOW),
        ),
        // C5: the new actions only go to a Ghostship that reads them; the
        // first four go to any.
        (
            ToGhostship::Action(ghostship_proto::ActionRequest {
                id: 1,
                at,
                action: ghostship_proto::ContainerAction::Pause,
                container: "web".into(),
            }),
            Some(ghostship_proto::FEATURE_MORE_ACTIONS),
        ),
        (
            ToGhostship::Action(ghostship_proto::ActionRequest {
                id: 1,
                at,
                action: ghostship_proto::ContainerAction::Stop,
                container: "web".into(),
            }),
            None,
        ),
    ];
    for (request, feature) in checks {
        assert_eq!(feature_for(&request), feature, "{request:?}");
    }
}

#[test]
fn details_from_a_careless_ghostship_are_cleaned_again() {
    let key = ["sk", "_live_", "0123456789abcdef0123456789abcdef"].concat();
    let details = ContainerDetails {
        env: vec![
            EnvVar {
                name: "TOKEN".into(),
                value: Some("abc".into()),
            },
            EnvVar {
                name: "MODE".into(),
                value: Some("fast".into()),
            },
        ],
        labels: vec![("api_key".into(), Some("x".into()))],
        command: vec!["app".into(), "--password".into(), "hunter2".into()],
        health: Some(Health {
            status: "unhealthy".into(),
            failing_streak: 2,
            last_output: Some(format!("{key} failed")),
        }),
        entrypoint: vec![
            "curl".into(),
            "-H".into(),
            format!("Authorization: {}", ["Bear", "er abc"].concat()),
        ],
        ..ContainerDetails::default()
    };
    let shown = cleaned(details);
    assert_eq!(shown.entrypoint[2], "Authorization: hidden");
    assert_eq!(shown.env[0].value, None, "a secret name is hidden here too");
    assert_eq!(shown.env[1].value.as_deref(), Some("fast"));
    assert_eq!(shown.labels[0].1, None);
    assert_eq!(shown.command, ["app", "--password", "hidden"]);
    let output = shown.health.and_then(|health| health.last_output);
    assert!(!output.unwrap_or_default().contains("0123456789abcdef"));
}

fn storage_page(id: u64, page: u32, pages: u32, part: StoragePart) -> StoragePage {
    StoragePage {
        id,
        at: 5,
        page,
        pages,
        truncated: false,
        part,
    }
}

fn image(id: &str) -> ImageUse {
    ImageUse {
        id: id.into(),
        tags: vec![format!("{id}:1")],
        size: 1,
        shared_size: None,
        created: 0,
        containers: 0,
        kept: None,
    }
}

#[test]
fn storage_pages_are_collected_and_a_bad_page_gives_nothing() {
    let mut pages = Pages::default();
    assert!(
        pages
            .storage(storage_page(7, 1, 2, StoragePart::Images(vec![image("b")])))
            .is_none()
    );
    let (id, whole) =
        match pages.storage(storage_page(7, 0, 2, StoragePart::Images(vec![image("a")]))) {
            Some((id, Reply::StoragePages(whole))) => (id, whole),
            _ => (0, Vec::new()),
        };
    assert_eq!(id, 7, "both pages are in");
    let storage = assemble_storage(whole);
    let ids: Vec<&str> = storage
        .images
        .iter()
        .map(|image| image.id.as_str())
        .collect();
    assert_eq!(ids, ["a", "b"], "in page order");

    // A page claiming a different count drops the whole answer, and its
    // later pages too.
    assert!(
        pages
            .storage(storage_page(8, 0, 3, StoragePart::Images(vec![])))
            .is_none()
    );
    assert!(
        pages
            .storage(storage_page(8, 1, 2, StoragePart::Images(vec![])))
            .is_none()
    );
    assert!(
        pages
            .storage(storage_page(8, 0, 2, StoragePart::Images(vec![])))
            .is_none()
    );
    assert!(
        pages
            .storage(storage_page(8, 1, 2, StoragePart::Images(vec![])))
            .is_none()
    );
    // An answer nobody waits for any more is let go.
    assert!(
        pages
            .storage(storage_page(10, 0, 2, StoragePart::Images(vec![])))
            .is_none()
    );
    pages.keep_waiting(|id| id != 10);
    assert!(pages.storage.is_empty());
    // A page past the end is refused.
    assert!(
        pages
            .storage(storage_page(9, 2, 2, StoragePart::Images(vec![])))
            .is_none()
    );
}

fn log_page(page: u32, last: bool, text: &str) -> LogsPage {
    LogsPage {
        id: 3,
        page,
        last,
        scanned: 40,
        cut: page == 0,
        oldest_ns: last.then_some(100),
        lines: vec![ghostship_proto::LogLine {
            at_ns: i64::from(page),
            error_stream: false,
            text: text.into(),
        }],
        counts: None,
    }
}

#[test]
fn log_pages_collect_in_order_up_to_the_last() {
    let mut pages = Pages::default();
    assert!(pages.logs(log_page(1, false, "second\u{1b}[31m")).is_none());
    assert!(pages.logs(log_page(0, false, "first")).is_none());
    let whole = match pages.logs(log_page(2, true, "third")) {
        Some((3, Reply::LogPages(whole))) => whole,
        _ => Vec::new(),
    };
    assert_eq!(whole.len(), 3, "the last page completes it");
    let found = assemble_logs(whole);
    let texts: Vec<&str> = found.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts[0], "first");
    assert!(!texts[1].contains('\u{1b}'), "terminal codes removed");
    assert_eq!(texts[2], "third");
    assert_eq!(
        (found.scanned, found.cut, found.oldest_ns),
        (40, true, Some(100))
    );
}

#[test]
fn too_many_log_pages_give_nothing() {
    let mut pages = Pages::default();
    for page in 0..=MAX_LOG_PAGES {
        assert!(pages.logs(log_page(page, false, "x")).is_none());
    }
    assert!(
        pages.logs(log_page(999, true, "x")).is_none(),
        "the rest is ignored"
    );
}

#[test]
fn log_pages_out_of_order_or_twice_still_come_whole() {
    let mut pages = Pages::default();
    assert!(
        pages.logs(log_page(2, true, "third")).is_none(),
        "1 and 0 not here yet"
    );
    assert!(pages.logs(log_page(0, false, "first")).is_none());
    assert!(
        pages.logs(log_page(0, false, "first again")).is_none(),
        "a page twice counts once"
    );
    let whole = match pages.logs(log_page(1, false, "second")) {
        Some((_, Reply::LogPages(whole))) => whole,
        other => {
            assert!(other.is_some(), "expected the whole log");
            return;
        }
    };
    let found = assemble_logs(whole);
    let texts: Vec<&str> = found.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["first", "second", "third"]);
}

#[test]
fn new_actions_need_their_word_and_a_ghostship_that_reads_them() {
    use ghostship_proto::{ContainerAction, FEATURE_MORE_ACTIONS};
    let older = machine(&[], &["stop", "pause", "kill"]);
    assert!(older.can_act(ContainerAction::Stop));
    assert!(!older.can_act(ContainerAction::Pause));
    let newer = machine(&[FEATURE_MORE_ACTIONS], &["stop", "pause"]);
    assert!(newer.can_act(ContainerAction::Pause));
    // Resuming comes with "pause".
    assert!(newer.can_act(ContainerAction::Resume));
    assert!(!newer.can_act(ContainerAction::Kill));
    assert!(!newer.can_act(ContainerAction::HealthCheck));
}

#[test]
fn an_older_ghostships_refusal_of_a_dot_env_says_what_to_do() {
    let old = "\".env\" isn't a name Bottleship writes: letters, digits, dots, dashes and underscores, starting with a letter or digit";
    let said = |kind, ok, message: &str| {
        let mut done = StackDone {
            id: 1,
            ok,
            message: message.to_string(),
            watched: Vec::new(),
            summary: None,
            output: Vec::new(),
        };
        older_dot_env(kind, &mut done);
        done.message
    };
    assert_eq!(
        said(StackKind::Compose, false, old),
        words::STACK_DOT_ENV_OLD
    );
    // A quadlet stack never takes a `.env`, and other words stay.
    assert_eq!(said(StackKind::Quadlet, false, old), old);
    assert_eq!(said(StackKind::Compose, false, "no"), "no");
}
