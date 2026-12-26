use super::*;

fn machine(id: &str, features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: id.into(),
        name: format!("box-{id}"),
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

fn row(container: &str, state: UpdateState, can_update: bool) -> UpdateRow {
    UpdateRow {
        change: Default::default(),
        machine_id: "m1".into(),
        machine_name: "box-m1".into(),
        container: container.into(),
        image: format!("registry.example.com/{container}:1"),
        state,
        source: UpdateSource::Registry,
        can_update,
        why_not: (!can_update).then(|| "pinned to one exact image".to_string()),
        quadlet: false,
        volumes: Vec::new(),
        checked_at: 100,
    }
}

#[test]
fn show_choices_pick_their_rows() {
    let newer = row("web", UpdateState::Newer, true);
    let blocked = row("db", UpdateState::Newer, false);
    let pinned = row("cache", UpdateState::Pinned, false);
    let current = row("proxy", UpdateState::Current, false);
    assert!(UpdatesShow::Available.shows(&newer) && UpdatesShow::Available.shows(&blocked));
    assert!(!UpdatesShow::Available.shows(&current));
    assert!(UpdatesShow::Cant.shows(&blocked) && UpdatesShow::Cant.shows(&pinned));
    assert!(!UpdatesShow::Cant.shows(&newer));
    assert!(UpdatesShow::All.shows(&current));
    assert_eq!(UpdatesShow::from_key("nonsense"), UpdatesShow::Available);
}

#[test]
fn updates_tab_lists_newer_with_reasons() {
    let mut paperless = row("paperless", UpdateState::Newer, true);
    paperless.volumes = vec!["paperless_data".into()];
    let rows = vec![
        paperless,
        row("db", UpdateState::Newer, false),
        row("proxy", UpdateState::Current, false),
    ];
    let machines = vec![machine("m1", &[FEATURE_UPDATE_CHECK], &["update"])];
    let page = updates_tab(
        &rows,
        &machines,
        UpdatesShow::Available,
        "",
        &HashMap::new(),
        false,
    )
    .into_string();
    assert!(page.contains("paperless_data"), "{page}");
    assert_eq!(page.matches("keeps data in volume").count(), 1);
    assert!(page.contains("pinned to one exact image"));
    assert!(
        !page.contains(">proxy<"),
        "current rows are not shown by default"
    );
    assert!(page.contains(ADMIN_MACHINES_CHECK_UPDATES));
    assert!(page.contains(words::UPDATES_CHECK_NOW));
}

#[test]
fn nothing_newer_says_so() {
    let rows = vec![row("proxy", UpdateState::Current, false)];
    let machines = vec![machine("m1", &[FEATURE_UPDATE_CHECK], &["update"])];
    let page = updates_tab(
        &rows,
        &machines,
        UpdatesShow::Available,
        "",
        &HashMap::new(),
        false,
    )
    .into_string();
    assert!(page.contains(words::UPDATES_NONE));
    let searched = updates_tab(
        &rows,
        &machines,
        UpdatesShow::All,
        "nothing-like-it",
        &HashMap::new(),
        false,
    )
    .into_string();
    assert!(searched.contains(words::UPDATES_NOTHING_SHOWN));
}

#[test]
fn an_older_ghostship_gets_no_check_button() {
    let machines = vec![
        machine("m1", &[], &["update"]),
        machine("m2", &[FEATURE_UPDATE_CHECK], &["containers"]),
    ];
    let page = updates_tab(
        &[],
        &machines,
        UpdatesShow::Available,
        "",
        &HashMap::new(),
        false,
    )
    .into_string();
    assert!(page.contains(words::UPDATES_OLDER_GHOSTSHIP));
    assert!(!page.contains(ADMIN_MACHINES_CHECK_UPDATES));
    // A machine that doesn't allow update has no line at all.
    assert!(!page.contains("box-m2"));
}

#[test]
fn no_reports_yet_says_so() {
    let machines = vec![machine("m1", &[FEATURE_UPDATE_CHECK], &["update"])];
    let page =
        updates_tab(&[], &machines, UpdatesShow::All, "", &HashMap::new(), false).into_string();
    assert!(page.contains(words::UPDATES_NO_REPORTS));
    assert!(!page.contains(words::UPDATES_NOTHING_SHOWN));
}

#[test]
fn a_host_with_no_containers_is_not_waited_for() {
    let mut empty = machine("m2", &[FEATURE_UPDATE_CHECK], &["update"]);
    empty.containers_at = Some(1);
    let machines = vec![machine("m1", &[FEATURE_UPDATE_CHECK], &["update"]), empty];
    let rows = [row("web", UpdateState::Current, false)];
    let page = checks(&machines, &rows, &HashMap::new(), "/containers").into_string();
    assert!(!page.contains(words::UPDATES_SOME_UNCHECKED), "{page}");
    assert!(page.contains(words::UPDATES_NOTHING_TO_CHECK));
    // Kept fresh by the page, with the fold left as it was.
    assert!(page.contains("data-live=\"update-checks\""));
    assert!(page.contains("data-keep=\"update-checks\""));
}
