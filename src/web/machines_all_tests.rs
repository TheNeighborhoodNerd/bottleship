#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn machine(name: &str) -> crate::machines::Machine {
    crate::machines::Machine {
        id: "machine-0001".into(),
        name: name.into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: Vec::new(),
        made_at: 0,
        paired_at: None,
        last_seen: None,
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
fn an_unknown_part_is_the_machines_tab() {
    assert_eq!(Top::from_key("nonsense"), Top::Machines);
    for top in Top::ALL {
        assert_eq!(Top::from_key(top.key()), top);
    }
}

#[test]
fn the_busiest_three_hours_may_wrap_past_midnight() {
    let mut times = vec![Some(5.0); 24];
    times[23] = Some(90.0);
    times[0] = Some(95.0);
    times[1] = Some(80.0);
    assert_eq!(busiest_window(&times), Some(23));
}

#[test]
fn too_few_hours_say_nothing() {
    let mut times = vec![None; 24];
    times[3] = Some(50.0);
    assert_eq!(busiest_window(&times), None);
}

#[test]
fn hours_are_read_in_the_sites_own_time_zone() {
    let reading = |at| crate::machines::Reading {
        at,
        cpu: 50.0,
        memory_used: 0,
        memory_total: 0,
        load1: 0.0,
        load5: None,
        load15: None,
        memory_cache: None,
        uptime: 0,
        disks: Vec::new(),
        temperatures: Vec::new(),
        gpus: Vec::new(),
        drives: Vec::new(),
        drives_read: None,
        swap_used: 0,
        swap_total: 0,
        network: Vec::new(),
        disk_io: Vec::new(),
        container_usage: Vec::new(),
        cpu_cores: Vec::new(),
        fans: Vec::new(),
        batteries: Vec::new(),
        pools: Vec::new(),
        checks: Vec::new(),
        updates: None,
        totals: None,
    };
    // 03:00 UTC is 20:00 the evening before in Los Angeles (UTC-7 or -8).
    let at = 1_800_000_000 - 1_800_000_000 % 86_400 + 3 * 3600;
    let utc = hour_of_day(&[reading(at)], &jiff::tz::TimeZone::UTC);
    assert!(utc[3].is_some());
    let la = hour_of_day(
        &[reading(at)],
        &jiff::tz::TimeZone::get("America/Los_Angeles").unwrap(),
    );
    assert!(la[3].is_none() && (la[19].is_some() || la[20].is_some()));
}

#[test]
fn search_finds_by_name_image_or_machine_ignoring_case() {
    let container = ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: "Jellyfin".into(),
        image: "ghcr.io/jellyfin/jellyfin".into(),
        state: "running".into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
    };
    let media = machine("Media box");
    assert!(matches("JELLY", &media, &container, None));
    assert!(matches("ghcr", &media, &container, None));
    assert!(matches("media", &media, &container, None));
    assert!(matches("  ", &media, &container, None));
    assert!(!matches("sonarr", &media, &container, None));
    // The stack (compose project) is searched too.
    assert!(matches("arr", &media, &container, Some("arr-stack")));
}

#[test]
fn the_words_for_a_full_disk_are_plain() {
    assert_eq!(words::full_in(0), "full now");
    assert_eq!(words::full_in(9), "full in about 9 days");
    assert_eq!(words::full_in(35), "full in about 5 weeks");
    assert_eq!(words::clock_hour(0), "12 AM");
    assert_eq!(words::clock_hour(19), "7 PM");
    assert_eq!(words::busy_window(19), "Busiest around 7 PM to 10 PM");
}

#[test]
fn a_state_pill_says_its_word_and_looks_like_what_it_means() {
    // The exit code is part of the word, and a failing one looks down.
    assert_eq!(
        words::state_pill_words("exited", "Exited (137) 2 hours ago", None),
        "exited (137)"
    );
    assert_eq!(
        words::state_pill_look("exited", "Exited (1) 2 hours ago", None, false),
        "down"
    );
    // 137 is a stop on purpose, unless the engine says it ran out of memory.
    assert_eq!(
        words::state_pill_look("exited", "Exited (137) 2 hours ago", None, false),
        "quiet"
    );
    assert_eq!(
        words::state_pill_look("exited", "Exited (137) 2 hours ago", None, true),
        "down"
    );
    // Stopped on purpose is quiet, not an alarm.
    assert_eq!(
        words::state_pill_look("exited", "Exited (0) 2 hours ago", None, false),
        "quiet"
    );
    assert_eq!(
        words::state_pill_look("running", "Up 3 hours", None, false),
        "up"
    );
    assert_eq!(
        words::state_pill_look("running", "Up 3 hours", Some("unhealthy"), false),
        "down"
    );
    assert_eq!(
        words::state_pill_words("running", "Up 3 hours", Some("healthy")),
        "running (healthy)"
    );
    assert_eq!(words::state_pill_look("created", "", None, false), "quiet");
}

#[test]
fn ports_are_shown_in_few_words() {
    assert_eq!(words::port_short("0.0.0.0:8585->8585/tcp"), ":8585");
    assert_eq!(words::port_short("0.0.0.0:8080->80/tcp"), ":8080->80");
    assert_eq!(
        words::port_short("10.0.0.5:8586->8586/tcp"),
        "10.0.0.5:8586"
    );
    assert_eq!(words::port_short("[::]:7000->7000/tcp"), ":7000");
    assert_eq!(words::port_short("8080/tcp"), "8080");
}

#[test]
fn a_rack_plate_covers_its_units_from_the_bottom() {
    // Unit 1 is the bottom of a 12 unit rack, so it is the last grid row.
    assert_eq!(words::rack_rows(12, 1, 1), "rack-at-12 rack-span-1");
    // Units 1 and 2 are the bottom two rows: they start on row 11.
    assert_eq!(words::rack_rows(12, 1, 2), "rack-at-11 rack-span-2");
    assert_eq!(words::rack_rows(12, 12, 1), "rack-at-1 rack-span-1");
}

#[test]
fn rows_without_a_stack_sort_last_both_ways() {
    let host = machine("Media box");
    let one = |name: &str| ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: name.into(),
        image: String::new(),
        state: "running".into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
    };
    let (a, b, none) = (one("a"), one("b"), one("none"));
    let mut extra = TableExtra::default();
    extra
        .stack
        .insert((host.id.clone(), "a".into()), "alpha".into());
    extra
        .stack
        .insert((host.id.clone(), "b".into()), "beta".into());
    for descending in [false, true] {
        let mut rows: Vec<Row<'_>> = vec![
            (&host, &none, None, None),
            (&host, &a, None, None),
            (&host, &b, None, None),
        ];
        let arrange = Arrange {
            column: Column::Stack,
            descending,
        };
        sorted(&mut rows, &extra, arrange);
        assert_eq!(rows[2].1.name, "none", "descending {descending}");
        assert_eq!(rows[0].1.name, if descending { "b" } else { "a" });
    }
}

#[test]
fn a_port_on_ipv4_and_ipv6_is_said_once() {
    let ports = [
        "0.0.0.0:8096->8096/tcp".to_string(),
        ":::8096->8096/tcp".to_string(),
    ];
    assert_eq!(words::ports_short(&ports), [":8096"]);
}

#[test]
fn sorting_by_state_puts_unhealthy_containers_first_and_together() {
    let host = machine("Box");
    let made = |name: &str, state: &str, health: Option<&str>| ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: name.into(),
        image: String::new(),
        state: state.into(),
        status: String::new(),
        health: health.map(str::to_string),
        ports: Vec::new(),
    };
    let list = [
        made("a", "running", Some("healthy")),
        made("b", "running", None),
        made("c", "running", Some("unhealthy")),
        made("d", "exited", None),
        made("e", "running", Some("starting")),
        made("f", "running", Some("unhealthy")),
        made("g", "running", Some("healthy")),
    ];
    let order = |descending| -> String {
        let mut rows: Vec<Row<'_>> = list.iter().map(|c| (&host, c, None, None)).collect();
        let arrange = Arrange {
            column: Column::State,
            descending,
        };
        sorted(&mut rows, &TableExtra::default(), arrange);
        rows.iter().map(|row| row.1.name.as_str()).collect()
    };
    // Unhealthy, starting, stopped, running without a check, healthy.
    assert_eq!(order(false), "cfedbag");
    // The other way round, names stay A to Z within a state.
    assert_eq!(order(true), "agbdecf");
}

/// A container that runs, in a pod or not.
fn in_pod(name: &str, pod: Option<&str>) -> ghostship_proto::Container {
    ghostship_proto::Container {
        oom_killed: false,
        pod: pod.map(str::to_string),
        protected: false,
        labels: Vec::new(),
        name: name.into(),
        image: "registry.example.com/app:1".into(),
        state: "running".into(),
        status: "Up 2 hours".into(),
        health: None,
        ports: Vec::new(),
    }
}

/// The list as its page draws it.
fn drawn(
    containers: Vec<ghostship_proto::Container>,
    show: Show,
    search: &str,
    per: &str,
) -> String {
    let mut host = machine("Box");
    host.containers = containers;
    let view = crate::web::pieces::list::View::read("/containers?part=containers", |key| {
        (key == "per").then(|| per.to_string())
    });
    let place = Place {
        path: "/containers",
        field: "part",
        host: None,
        back: "/containers?part=containers",
        view: &view,
    };
    let arrange = Arrange {
        column: Column::Name,
        descending: false,
    };
    containers_page(place, host, show, search, arrange)
}

fn containers_page(
    place: Place<'_>,
    host: crate::machines::Machine,
    show: Show,
    search: &str,
    arrange: Arrange,
) -> String {
    let extra = TableExtra::default();
    containers(
        place,
        &[(host, None)],
        &|_, _| false,
        show,
        search,
        arrange,
        false,
        &extra,
        html! {},
    )
    .into_string()
}

#[test]
fn a_pods_containers_are_under_its_own_row() {
    let page = drawn(
        vec![
            in_pod("cinema", None),
            in_pod("blog-web", Some("weblog")),
            in_pod("arcade", None),
            in_pod("blog-db", Some("weblog")),
        ],
        Show::All,
        "",
        "25",
    );
    // The pod stands at its own name's place, its containers right under it.
    let at = |what: &str| {
        page.find(what)
            .unwrap_or_else(|| panic!("no {what} in {page}"))
    };
    let places = [
        at("title=\"arcade\""),
        at("title=\"cinema\""),
        at("data-pod=\"machine-0001/weblog\""),
        at("title=\"blog-db\""),
        at("title=\"blog-web\""),
    ];
    assert!(places.is_sorted(), "{places:?}");
    assert!(page.contains(&words::pod_note(2, 2)));
    // Shut, and said so on a real button; its rows are there to be ticked.
    assert!(page.contains("aria-expanded=\"false\""));
    assert_eq!(page.matches("pod-shut").count(), 2);
    assert_eq!(page.matches("name=\"pick\"").count(), 4);
    // The pod's own box sends nothing.
    assert_eq!(page.matches("data-pod-pick=").count(), 1);
    assert!(!page.contains("value=\"machine-0001/weblog\""));
}

#[test]
fn a_list_without_pods_is_as_it_was() {
    let page = drawn(vec![in_pod("cinema", None)], Show::All, "", "25");
    assert!(!page.contains("pod-"), "{page}");
    assert!(!page.contains("data-in-pod"), "{page}");
}

#[test]
fn a_hit_inside_opens_the_pod_with_only_the_hits() {
    let list = || {
        vec![
            in_pod("blog-web", Some("weblog")),
            in_pod("blog-cache", Some("weblog")),
            in_pod("cinema", None),
        ]
    };
    let page = drawn(list(), Show::All, "Cache", "25");
    assert!(page.contains("aria-expanded=\"true\"") && !page.contains("pod-shut"));
    assert!(page.contains(&words::pod_note(1, 2)));
    assert!(page.contains("blog-<mark>cache</mark>"), "{page}");
    assert!(!page.contains("title=\"blog-web\"") && !page.contains("title=\"cinema\""));
    // Found by its own name: the whole pod, shut.
    let page = drawn(list(), Show::All, "weblog", "25");
    assert!(page.contains("aria-expanded=\"false\""));
    assert!(page.contains(&words::pod_note(2, 2)));
    // A state filter with nothing of the pod in it leaves the pod out.
    let page = drawn(list(), Show::Stopped, "", "25");
    assert!(page.contains(words::NO_MATCH) && !page.contains("weblog"));
}

#[test]
fn a_pod_is_never_cut_in_two_by_a_page() {
    let view = |page: usize, size: usize| {
        let mut view = crate::web::pieces::list::View::read("/containers", |_| None);
        view.page = page;
        view.size = size;
        view
    };
    // Entries of 4, 8 (a pod), 1, 10 (a pod) and 3 containers, 10 a page.
    let lengths = [4, 8, 1, 10, 3];
    let shown = |page| {
        let cut = cut(&lengths, &view(page, 10));
        (
            cut.items,
            cut.first,
            cut.last,
            cut.page.page,
            cut.page.pages,
        )
    };
    assert_eq!(shown(1), (0..2, 1, 12, 1, 3));
    assert_eq!(shown(2), (2..4, 13, 23, 2, 3));
    assert_eq!(shown(3), (4..5, 24, 26, 3, 3));
    // Past the end is the last page.
    assert_eq!(shown(9), shown(3));
    assert_eq!(cut(&lengths, &view(1, 10)).page.size, 10);
    // Every row on one page.
    let all = cut(&lengths, &view(1, usize::MAX));
    assert_eq!((all.items, all.last, all.page.pages), (0..5, 26, 1));
    // Containers without pods: as ever.
    let plain = cut(&[1; 26], &view(2, 25));
    assert_eq!((plain.items, plain.first, plain.last), (25..26, 26, 26));
    assert_eq!(cut(&[1; 25], &view(1, 25)).page.pages, 1);
    assert_eq!(cut(&[], &view(1, 25)).items, 0..0);
}

#[test]
fn a_pod_says_the_worst_state_inside_it() {
    let with = |name: &str, state: &str, status: &str, health: Option<&str>| {
        let mut one = in_pod(name, Some("weblog"));
        one.state = state.into();
        one.status = status.into();
        one.health = health.map(str::to_string);
        one
    };
    let good = with("web", "running", "Up 2 hours", Some("healthy"));
    let plain = with("cache", "running", "Up 2 hours", None);
    let sick = with("db", "running", "Up 2 hours", Some("unhealthy"));
    let failed = with("jobs", "exited", "Exited (1) 2 hours ago", None);
    let off = with("mail", "exited", "Exited (0) 2 hours ago", None);
    let said = |all: &[&ghostship_proto::Container]| {
        let state = pod_state(all);
        (state.state, state.words, state.names)
    };
    assert_eq!(
        said(&[&good, &plain]),
        (State::Good, words::STATE_RUNNING.into(), String::new())
    );
    assert_eq!(
        said(&[&good, &failed, &sick]),
        (State::Problem, "1 of 3 unhealthy".into(), "db".into())
    );
    assert_eq!(
        said(&[&good, &off, &failed]),
        (State::Warning, "1 of 3 failed".into(), "jobs".into())
    );
    assert_eq!(
        said(&[&off]),
        (State::Stopped, words::STATE_STOPPED.into(), "mail".into())
    );
    // Sorted by state, the pod stands where its worst container would.
    let host = machine("Box");
    let loose = in_pod("arcade", None);
    let rows: Vec<Row<'_>> = [&good, &loose, &sick]
        .into_iter()
        .map(|one| (&host, one, None, None))
        .collect();
    for (descending, first) in [(false, "weblog"), (true, "arcade")] {
        let items = items_of(
            &rows,
            Arrange {
                column: Column::State,
                descending,
            },
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name(), first, "descending {descending}");
    }
}

#[test]
fn a_pod_nothing_in_can_be_ticked_has_a_lock() {
    let mut one = in_pod("ghostship", Some("tools"));
    one.protected = true;
    let page = drawn(vec![one.clone()], Show::All, "", "25");
    assert!(!page.contains("data-pod-pick"), "{page}");
    assert!(page.contains(words::POD_PROTECTED));
    let page = drawn(vec![one, in_pod("web", Some("tools"))], Show::All, "", "25");
    assert!(page.contains("data-pod-pick"));
    assert_eq!(page.matches("name=\"pick\"").count(), 1);
}

#[test]
fn pods_of_the_same_name_on_two_hosts_stay_apart() {
    let (one, mut two) = (machine("Box"), machine("Attic"));
    two.id = "machine-0002".into();
    let (a, b) = (in_pod("web", Some("weblog")), in_pod("web", Some("weblog")));
    let rows: Vec<Row<'_>> = vec![(&one, &a, None, None), (&two, &b, None, None)];
    let items = items_of(
        &rows,
        Arrange {
            column: Column::Name,
            descending: false,
        },
    );
    assert_eq!(items.len(), 2);
}

#[test]
fn update_all_is_offered_only_when_something_can_be_updated() {
    let mut host = machine("Box");
    host.containers = vec![ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: "web".into(),
        image: String::new(),
        state: "running".into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
    }];
    let key = (host.id.clone(), "web".to_string());
    let view = crate::web::pieces::list::View::read("/containers?part=containers", |_| None);
    let place = Place {
        path: "/containers",
        field: "part",
        host: None,
        back: "/containers?part=containers",
        view: &view,
    };
    let arrange = Arrange {
        column: Column::Name,
        descending: false,
    };
    let shown = [(host, None)];
    let mut extra = TableExtra::default();
    extra.newer.insert(key.clone());
    let buttons = |extra: &TableExtra| {
        update_buttons(place, &shown, extra, Show::All, "", arrange).into_string()
    };
    assert!(buttons(&extra).contains(words::CT_UPDATE_ALL));
    extra.held.insert(key, "not from here".into());
    let held = buttons(&extra);
    assert!(!held.contains(words::CT_UPDATE_ALL), "{held}");
    assert!(held.contains(words::CT_NEEDS_UPDATE), "{held}");
    // A host that is away: no "Update all" either, but nothing that "Can't be
    // updated" lists.
    let host = &shown[0].0;
    let key = (host.id.clone(), "web".to_string());
    let lists = |extra: &TableExtra| Show::Cant.lists(host, &host.containers[0], extra);
    assert!(lists(&extra));
    extra.held.clear();
    extra.away.insert(key);
    let away = buttons(&extra);
    assert!(!away.contains(words::CT_UPDATE_ALL), "{away}");
    assert!(!lists(&extra));
    assert!(words::changes_intro(3, 0).contains("none can be updated here"));
}
