use super::*;

fn query(pairs: &[(&str, &str)]) -> FormAnswers {
    let encoded: String = pairs
        .iter()
        .map(|(name, value)| format!("{name}={}", crate::web::form::percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    FormAnswers::parse(&encoded)
}

#[test]
fn a_bare_address_follows_with_wrap_and_times_on() {
    let ask = LogsAsk::parse(&query(&[]));
    assert!(!ask.is_range());
    assert!(ask.wrap && ask.times);
    assert_eq!(ask.lines, 200);
    assert_eq!(list_class(&ask), "log-lines log-lines-wrap");
}

#[test]
fn unticked_boxes_turn_wrap_and_times_off() {
    let ask = LogsAsk::parse(&query(&[("set", "1")]));
    assert!(!ask.wrap && !ask.times);
    assert_eq!(list_class(&ask), "log-lines log-lines-no-times");
}

#[test]
fn a_custom_range_reads_seconds_and_steps_back_and_forth() {
    let ask = LogsAsk::parse(&query(&[
        ("set", "1"),
        ("window", "custom"),
        ("from", "1765620000"),
        ("to", "1765623600"),
        ("search", "disk"),
    ]));
    assert_eq!(ask.custom, Some((1_765_620_000, Some(1_765_623_600))));
    assert!(ask.is_range());
    assert_eq!(
        ask.span_ns(0),
        (1_765_620_000_000_000_000, 1_765_623_600_000_000_000)
    );
    assert!(
        ask.query()
            .contains("&window=custom&from=1765620000&to=1765623600")
    );
    let steps = steps("/c?id=m", &ask, 1_765_700_000).into_string();
    assert!(
        steps.contains("from=1765616400&amp;to=1765620000"),
        "{steps}"
    );
    assert!(
        steps.contains("from=1765623600&amp;to=1765627200"),
        "{steps}"
    );
    // A To before From is dropped (up to now); a form's local time reads in the zone (UTC here).
    let ask = LogsAsk::parse(&query(&[
        ("window", "custom"),
        ("from", "2025-12-13T10:00"),
        ("to", "2025-12-13T09:00"),
    ]));
    assert_eq!(ask.custom, Some((1_765_620_000, None)));
    // Without window=custom the boxes are ignored.
    let ask = LogsAsk::parse(&query(&[("window", "1h"), ("from", "1765620000")]));
    assert_eq!(ask.custom, None);
}

#[test]
fn the_chart_draws_one_linked_bar_per_count() {
    let ask = LogsAsk::parse(&query(&[("window", "1h")]));
    let counts = ghostship_proto::logs::LogCounts {
        start_ns: 1_765_620_000_000_000_000,
        width_s: 60,
        bars: vec![[4, 1], [0, 0], [2, 0]],
    };
    let page = chart("/c?id=m", &ask, &counts, &jiff::tz::TimeZone::UTC).into_string();
    assert_eq!(page.matches("<a href=").count(), 3);
    assert!(page.contains("from=1765620060&amp;to=1765620120"), "{page}");
    assert!(page.contains("6 matching lines over the range, 1 of them errors"));
}

#[test]
fn new_choices_default_to_readable_and_folded() {
    let ask = LogsAsk::parse(&query(&[]));
    assert!(!ask.raw && ask.fold && !ask.regex);
    let ask = LogsAsk::parse(&query(&[
        ("set", "1"),
        ("style", "raw"),
        ("regex", "1"),
        ("search", "a+"),
    ]));
    assert!(ask.raw && !ask.fold && ask.regex);
}

#[test]
fn choices_are_checked() {
    let long = "x".repeat(500);
    let ask = LogsAsk::parse(&query(&[
        ("search", &long),
        ("lines", "7"),
        ("window", "1y"),
    ]));
    assert_eq!(ask.search.len(), MAX_CONTAINS);
    assert_eq!(ask.lines, 200);
    assert_eq!(ask.window, None);
    let ask = LogsAsk::parse(&query(&[
        ("search", "disk"),
        ("window", "6h"),
        ("lines", "1000"),
    ]));
    assert!(ask.is_range());
    assert_eq!((ask.window, ask.lines), (Some(Window::Hours6), 1000));
    assert_eq!(ask.query(), "&search=disk&window=6h&lines=1000");
}

#[test]
fn windows_reach_back_in_nanoseconds() {
    let now_ns = 10_000 * 1_000_000_000;
    assert_eq!(
        Window::Hour.since_ns(now_ns),
        (10_000 - 3600) * 1_000_000_000
    );
    assert_eq!(Window::All.since_ns(now_ns), 0);
    assert_eq!(Window::Hour.in_words(), "the last hour");
}

#[test]
fn matches_are_marked_smart_case() {
    let mark = |text: &str, search: &str| {
        line_text(text, false, search_marker(search, false).as_ref()).into_string()
    };
    assert_eq!(
        mark("Disk full, disk gone", "disk"),
        "<mark>Disk</mark> full, <mark>disk</mark> gone"
    );
    assert_eq!(
        mark("Disk full, disk gone", "Disk"),
        "<mark>Disk</mark> full, disk gone"
    );
    assert_eq!(
        mark("<b>disk</b>", "disk"),
        "&lt;b&gt;<mark>disk</mark>&lt;/b&gt;"
    );
    // A search with regular-expression characters is plain text unless ticked.
    assert_eq!(mark("a.b axb", "a.b"), "<mark>a.b</mark> axb");
}

#[test]
fn error_lines_are_marked_with_a_word() {
    let line = LogLine {
        at_ns: 0,
        error_stream: true,
        text: "boom".into(),
    };
    let ask = LogsAsk::parse(&query(&[]));
    let entry = &entries(&[line], ask.fold)[0];
    let shown = entry_item(entry, None, &ask, None, false, &[]).into_string();
    assert!(shown.contains(">err<"), "{shown}");
    assert!(shown.contains(r#"class="log-warning""#), "{shown}");
}

#[test]
fn the_file_name_is_safe() {
    assert_eq!(
        file_name("pi box", "jelly/fin", 1_797_163_200),
        "pi-box-jelly-fin-20261213T120000Z.log"
    );
}

#[test]
fn the_download_body_has_times_marks_and_no_secrets() {
    let secret = ["s3cr", "et-v4", "lue"].concat();
    let lines = vec![
        ghostship_proto::LogLine {
            at_ns: 1_767_225_600_000_000_000,
            error_stream: false,
            text: "started on port 8096".into(),
        },
        ghostship_proto::LogLine {
            at_ns: 1_767_225_660_000_000_000,
            error_stream: true,
            text: format!("GET /login?user=robot&api_token={secret} 401"),
        },
    ];
    let body = file_body("Jellyfin log, search disk", &lines);
    let rows: Vec<&str> = body.lines().collect();
    assert_eq!(rows.len(), 3, "{body}");
    assert_eq!(rows[0], "Jellyfin log, search disk");
    assert!(rows[1].contains("started on port 8096"));
    assert!(rows[1].contains("2026-01-01"), "{body}");
    assert!(rows[2].contains(words::LOGS_ERR));
    assert!(!body.contains(&secret), "{body}");
}

#[test]
fn the_download_hides_plain_named_secrets_too() {
    let secret = ["pl", "ain-", "va1ue"].concat();
    let lines = vec![ghostship_proto::LogLine {
        at_ns: 1_767_225_600_000_000_000,
        error_stream: false,
        text: format!("DB_PASSWORD={secret} connecting"),
    }];
    let body = file_body("head", &lines);
    assert!(!body.contains(&secret), "{body}");
    assert!(body.contains("connecting"));
}
