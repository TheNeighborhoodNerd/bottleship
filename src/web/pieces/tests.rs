#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::chips::{self, Level, Needs, State};
use super::tabs::{self, Choice, Out, Strip, Tab};

fn strip_of(current: usize, out: Vec<Out<'static>>) -> String {
    let tabs = ["Overview", "Services", "Drives"]
        .iter()
        .enumerate()
        .map(|(at, label)| Tab {
            href: format!("/one?tab={at}"),
            label,
            count: if at == 2 { Some(3) } else { Some(0) },
            current: at == current,
        })
        .collect();
    tabs::strip(&Strip {
        label: "Parts of this host",
        tabs,
        out,
        out_label: "Elsewhere",
        live: Some("tabs"),
    })
    .into_string()
}

#[test]
fn the_current_tab_says_so_and_counts_show_only_above_zero() {
    let html = strip_of(1, Vec::new());
    assert_eq!(html.matches("aria-current=\"page\"").count(), 1, "{html}");
    assert!(
        html.contains("href=\"/one?tab=1\" aria-current=\"page\""),
        "{html}"
    );
    assert!(
        html.contains("Drives <span class=\"tab-count\">3</span>"),
        "{html}"
    );
    assert!(!html.contains(">0<"), "{html}");
    assert!(html.contains("aria-label=\"Parts of this host\""), "{html}");
    assert!(html.contains("data-live=\"tabs\""), "{html}");
    assert!(
        !html.contains("section-tabs-out"),
        "no links out, no list: {html}"
    );
}

#[test]
fn links_out_are_set_apart_and_say_they_leave() {
    let html = strip_of(
        0,
        vec![Out {
            href: "/containers?host=a".into(),
            label: "Containers",
            count: Some(4),
            title: "Opens the container list",
        }],
    );
    assert!(html.contains("section-tabs-out"), "{html}");
    assert!(html.contains("aria-label=\"Elsewhere\""), "{html}");
    assert!(html.contains("(opens another section)"), "{html}");
    assert!(
        html.contains("title=\"Opens the container list\""),
        "{html}"
    );
}

#[test]
fn a_choice_marks_the_chosen_one() {
    let html = tabs::choice(
        "Show",
        &[
            Choice {
                href: "?show=all".into(),
                label: "All",
                count: Some(5),
                chosen: true,
            },
            Choice {
                href: "?show=up".into(),
                label: "Up",
                count: Some(3),
                chosen: false,
            },
        ],
    )
    .into_string();
    assert_eq!(html.matches("aria-current=\"true\"").count(), 1, "{html}");
    assert!(
        html.contains("All <span class=\"choice-count\">5</span>"),
        "{html}"
    );
}

#[test]
fn every_state_has_its_own_shape() {
    let all = [
        State::Good,
        State::Warning,
        State::Problem,
        State::Stopped,
        State::Unknown,
        State::Paused,
    ];
    let mut shapes: Vec<&str> = all.iter().map(|s| s.shape()).collect();
    shapes.sort_unstable();
    shapes.dedup();
    assert_eq!(shapes.len(), all.len());
    let html = chips::state(State::Problem, "Down").into_string();
    assert!(
        html.contains("chip-problem") && html.contains("Down"),
        "{html}"
    );
    let dot = chips::dot(State::Good, "Up").into_string();
    assert!(
        dot.contains("visually-hidden") && dot.contains("title=\"Up\""),
        "{dot}"
    );
}

#[test]
fn a_bar_says_its_level_in_words() {
    assert_eq!(chips::level_of(50.0, 80.0, 90.0), None);
    assert_eq!(chips::level_of(80.0, 80.0, 90.0), Some(Level::Warning));
    assert_eq!(chips::level_of(95.0, 80.0, 90.0), Some(Level::Critical));
    let html = chips::bar(95.0, "95 %", Some(Level::Critical)).into_string();
    assert!(
        html.contains("95 % (critical)") && html.contains("bar-critical"),
        "{html}"
    );
    let over = chips::bar(140.0, "140 %", None).into_string();
    assert!(over.contains("value=\"100\""), "{over}");
}

#[test]
fn ghostship_wording_is_one_for_all() {
    let allow = chips::needs_ghostship(Needs::Allow("drives")).into_string();
    assert!(
        allow.contains("GHOSTSHIP_ALLOW") && allow.contains("drives"),
        "{allow}"
    );
    let old = chips::needs_ghostship(Needs::Update).into_string();
    assert!(old.contains("Update Ghostship"), "{old}");
    let empty = chips::empty("No drives yet.", "").into_string();
    assert!(!empty.contains("empty-how"), "{empty}");
}

use super::chart::{self, Chart, Series, Top, Unit};

fn sample(points: Vec<(i64, f64)>, second: bool) -> Chart<'static> {
    let mut series = vec![Series {
        label: "In",
        points: points.clone(),
    }];
    if second {
        series.push(Series {
            label: "Out",
            points: points.iter().map(|(t, v)| (*t, v / 2.0)).collect(),
        });
    }
    Chart {
        title: "Network",
        subtitle: "in and out",
        unit: Unit::Speed,
        series,
        from: 0,
        to: 3_600,
        top: Top::AtLeast(1024.0),
        low: false,
    }
}

#[test]
fn a_chart_draws_its_lines_and_says_them_in_words() {
    let points: Vec<(i64, f64)> = (0..=60)
        .map(|m| (m * 60, f64::from(m as i32) * 100.0))
        .collect();
    let html = chart::card(&sample(points, true)).into_string();
    assert!(
        html.contains("chart-area chart-s1"),
        "first line is filled: {html}"
    );
    assert!(html.contains("M0,160 L"), "down to zero: {html}");
    assert_eq!(html.matches("chart-line ").count(), 2, "{html}");
    assert!(html.contains("chart-legend"), "two lines, a legend: {html}");
    assert!(html.contains("aria-label=\"Network. In: average"), "{html}");
    assert!(html.contains("-1 h") && html.contains("now"), "{html}");
    assert!(html.contains("data-unit=\"speed\""), "{html}");
}

#[test]
fn a_long_gap_breaks_the_line_and_too_few_points_say_so() {
    let mut points: Vec<(i64, f64)> = (0..10).map(|m| (m * 60, 5.0)).collect();
    points.extend((40..50).map(|m| (m * 60, 5.0)));
    let html = chart::card(&sample(points, false)).into_string();
    assert_eq!(html.matches("chart-line ").count(), 2, "two runs: {html}");
    assert!(!html.contains("chart-legend"), "{html}");
    let empty = chart::card(&sample(vec![(0, 1.0)], false)).into_string();
    assert!(empty.contains("Not enough readings yet"), "{empty}");
}

#[test]
fn units_read_as_words() {
    assert_eq!(Unit::Percent.say(42.4), "42 %");
    assert_eq!(Unit::Speed.say(1_258_291.0), "1.2 MB/s");
    assert_eq!(Unit::Bytes.say(512.0), "512 B");
    assert_eq!(super::words::tick(0), "now");
    assert_eq!(super::words::tick(6 * 3_600), "-6 h");
    assert_eq!(super::words::tick(1_800), "-30 min");
    assert_eq!(super::words::tick(7 * 86_400), "-7 d");
}

use super::list::{self, Page, View};

fn view_of(pairs: &[(&str, &str)]) -> View {
    View::read("/containers?part=all", |key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_string())
    })
}

#[test]
fn a_list_reads_its_place_and_writes_it_back() {
    let view = view_of(&[
        ("q", "web db"),
        ("sort", "cpu"),
        ("dir", "down"),
        ("page", "3"),
        ("per", "50"),
    ]);
    assert_eq!(view.sort, Some(("cpu".to_string(), false)));
    assert_eq!(
        view.page_link(2),
        "/containers?part=all&q=web%20db&sort=cpu&dir=down&page=2&per=50"
    );
    // A head turns up, then down, then off; always from page one.
    assert!(
        view.sort_link("cpu").ends_with("q=web%20db&per=50"),
        "{}",
        view.sort_link("cpu")
    );
    assert!(view.sort_link("name").contains("sort=name&dir=up"));
    // A size not offered is the default.
    assert_eq!(view_of(&[("per", "7")]).size, list::DEFAULT_SIZE);
}

#[test]
fn pages_clamp_and_slice_and_number_with_gaps() {
    let view = view_of(&[("page", "99"), ("per", "10")]);
    let page = Page::of(95, &view);
    assert_eq!((page.page, page.pages), (10, 10));
    let all: Vec<usize> = (0..95).collect();
    assert_eq!(page.rows(&all), &all[90..95]);
    assert_eq!(
        list::numbers(5, 10),
        vec![
            Some(1),
            None,
            Some(3),
            Some(4),
            Some(5),
            Some(6),
            Some(7),
            None,
            Some(10)
        ]
    );
    let html = list::pager(&view, &page).into_string();
    assert!(html.contains("Showing 91–95 of 95"), "{html}");
    assert!(
        html.contains("rel=\"prev\"") && !html.contains("rel=\"next\""),
        "{html}"
    );
    let one = list::pager(&view_of(&[]), &Page::of(3, &view_of(&[]))).into_string();
    assert!(
        one.contains("3 in all") && !one.contains("list-pages"),
        "{one}"
    );
}

#[test]
fn columns_toggle_from_the_lists_own_pick_and_heads_say_their_order() {
    let own = ["name", "cpu", "memory"];
    let view = view_of(&[]);
    assert!(
        view.toggle_link(&own, "memory")
            .ends_with("cols=name%2Ccpu"),
        "{}",
        view.toggle_link(&own, "memory")
    );
    let picked = view_of(&[("cols", "name,disk")]);
    assert_eq!(picked.shown(&own), vec!["name", "disk"]);
    let head = list::sort_head(&view_of(&[("sort", "cpu")]), "cpu", "CPU").into_string();
    assert!(
        head.contains("aria-sort=\"ascending\"") && head.contains("dir=down"),
        "{head}"
    );
    let bar = list::bar(
        &view,
        &list::Bar {
            choices: None,
            search: Some(list::Search {
                label: "Search hosts",
                keep: vec![("part", "all".to_string())],
            }),
            columns: vec![
                list::Column {
                    key: "name",
                    label: "Name",
                    fixed: true,
                },
                list::Column {
                    key: "disk",
                    label: "Disk",
                    fixed: false,
                },
            ],
            own_columns: &own,
            actions: maud::html! {},
        },
    )
    .into_string();
    assert!(
        bar.contains("action=\"/containers\"") && bar.contains("name=\"part\" value=\"all\""),
        "{bar}"
    );
    assert!(bar.contains("aria-pressed=\"false\""), "{bar}");
}

#[test]
fn thinned_readings_close_at_a_slice_edge_keep_one_line() {
    // One point every 180 s, but two of them 30 s apart.
    let mut points: Vec<(i64, f64)> = (0..20).map(|m| (m * 180, 5.0)).collect();
    points.insert(5, (5 * 180 - 30, 5.0));
    let html = chart::card(&sample(points, false)).into_string();
    assert_eq!(
        html.matches("chart-line ").count(),
        1,
        "one unbroken line: {html}"
    );
}

#[test]
fn time_ticks_are_even_whole_steps_and_never_repeat() {
    for (span, want) in [
        (
            180,
            vec![
                "-3 min", "-2.5 min", "-2 min", "-1.5 min", "-1 min", "-30 s", "now",
            ],
        ),
        (40, vec!["-40 s", "-30 s", "-20 s", "-10 s", "now"]),
        (
            6 * 3_600,
            vec!["-6 h", "-5 h", "-4 h", "-3 h", "-2 h", "-1 h", "now"],
        ),
        (187, vec!["-3 min", "-2.5 min", "-1.5 min", "-47 s", "now"]),
        // Past a day an axis counts in days only.
        (
            7 * 86_400,
            vec![
                "-7 d", "-6 d", "-5 d", "-4 d", "-3 d", "-2 d", "-1 d", "now",
            ],
        ),
    ] {
        let points = vec![(1_000, 1.0), (1_000 + span, 2.0)];
        let mut chart = sample(points, false);
        chart.from = 1_000;
        chart.to = 1_000 + span;
        let html = chart::card(&chart).into_string();
        let ticks: Vec<&str> = html
            .split("chart-x")
            .nth(1)
            .unwrap()
            .split("<span>")
            .skip(1)
            .map(|part| part.split("</span>").next().unwrap())
            .collect();
        assert_eq!(ticks, want, "{span} s");
    }
}

#[test]
fn all_shows_every_row_and_says_so_in_the_address() {
    let view = view_of(&[("per", "all"), ("page", "4")]);
    assert_eq!(view.size, list::ALL);
    let rows: Vec<usize> = (0..640).collect();
    let page = Page::of(rows.len(), &view);
    assert_eq!((page.page, page.pages), (1, 1));
    assert_eq!(page.rows(&rows), rows.as_slice());
    let html = list::pager(&view, &page).into_string();
    assert!(html.contains("640 in all"), "{html}");
    assert!(
        view.page_link(1).ends_with("per=all"),
        "{}",
        view.page_link(1)
    );
    // An empty list is one empty page, not a sum that runs over.
    assert!(Page::of(0, &view).rows::<usize>(&[]).is_empty());
}

#[test]
fn a_list_that_keeps_all_out_holds_to_its_limit_and_does_not_offer_it() {
    let view = View::read_usually("/admin/monitor", 100, |key| {
        (key == "per").then(|| "all".to_string())
    })
    .without_all(100);
    assert_eq!((view.size, view.usual), (100, 100));
    assert_eq!(view.page_link(2), "/admin/monitor?page=2");
    let page = Page::of(640, &view);
    let html = list::pager_without_all(&view, &page, 1, 100).into_string();
    assert!(!html.contains("per=all"), "{html}");
    assert!(html.contains("per=50"), "{html}");
}

#[test]
fn a_lists_own_rows_a_page_is_left_out_of_its_addresses() {
    let view = View::read_usually("/admin/monitor", 100, |_| None);
    assert_eq!((view.size, view.usual), (100, 100));
    assert_eq!(view.page_link(2), "/admin/monitor?page=2");
    let other = View::read_usually("/admin/monitor", 100, |key| {
        (key == "per").then(|| "25".to_string())
    });
    assert_eq!(other.page_link(2), "/admin/monitor?page=2&per=25");
}
