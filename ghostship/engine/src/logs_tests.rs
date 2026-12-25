#![allow(clippy::unwrap_used)]
use super::*;

fn line(at_ns: i64, text: String) -> LogLine {
    LogLine {
        at_ns,
        error_stream: false,
        text,
    }
}

#[test]
fn search_is_plain_text() {
    assert!(keep_line("ERROR: Disk full", "disk"));
    assert!(keep_line("a.b", "."));
    assert!(!keep_line("ab", "."));
    assert!(keep_line("anything", ""));
}

#[test]
fn capital_letters_match_case() {
    assert!(keep_line("Disk full", "Disk"));
    assert!(!keep_line("disk full", "Disk"));
    assert!(keep_line("DISK", "disk"));
}

#[test]
fn last_page_says_how_far_back() {
    let lines: Vec<LogLine> = (0..400).map(|n| line(n, "x".repeat(1000))).collect();
    let pages = log_pages(3, lines, 400, false, Some(-5));
    assert!(pages.len() > 1);
    for page in &pages[..pages.len() - 1] {
        assert_eq!(page.oldest_ns, None);
        assert!(!page.last);
    }
    let last = pages.last().unwrap();
    assert!(last.last);
    assert_eq!(last.oldest_ns, Some(-5));
    assert!(!last.cut);
    // In order: page by page, oldest first, newest at the very end.
    let all: Vec<i64> = pages
        .iter()
        .flat_map(|p| p.lines.iter().map(|l| l.at_ns))
        .collect();
    assert_eq!(all, (0..400).collect::<Vec<_>>());
}

#[test]
fn log_range_pages_fit() {
    let lines: Vec<LogLine> = (0..20_000).map(|n| line(n, "y".repeat(2048))).collect();
    let pages = log_pages(1, lines, 20_000, false, Some(0));
    assert!(pages.len() <= MAX_LOG_PAGES as usize);
    assert_eq!(pages.iter().filter(|p| p.last).count(), 1);
    for page in &pages {
        assert!(serde_json::to_vec(page).unwrap().len() <= PAGE_BUDGET);
        assert!(page.cut, "lines were dropped");
    }
    assert_eq!(
        pages.last().unwrap().lines.last().unwrap().at_ns,
        19_999,
        "newest kept"
    );
}

#[test]
fn no_lines_is_one_empty_last_page() {
    let pages = log_pages(1, Vec::new(), 12, false, Some(9));
    assert_eq!(pages.len(), 1);
    assert!(pages[0].last && pages[0].lines.is_empty());
    assert_eq!((pages[0].scanned, pages[0].oldest_ns), (12, Some(9)));
}

fn target(labels: &[(&str, &str)]) -> Target {
    Target {
        id: "0123456789abcdef".to_owned(),
        name: "web".to_owned(),
        images: vec!["docker.io/library/nginx:alpine".to_owned()],
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

fn asked(contains: &str, since_ns: i64, until_ns: i64) -> LogsRangeRequest {
    LogsRangeRequest {
        id: 1,
        at: 0,
        container: "web".to_owned(),
        since_ns,
        until_ns,
        contains: contains.to_owned(),
        most: 100,
        regex: false,
        bars: 0,
        invert: false,
        stream: 0,
    }
}

#[test]
fn range_uses_the_logs_rules() {
    let logs = vec!["logs".to_owned()];
    assert!(
        range_refusal(&target(&[]), &[], "", &asked("", 0, 1))
            .unwrap()
            .contains("\"logs\"")
    );
    let caddy = target(&[("ghostship.protected", "true")]);
    assert!(
        range_refusal(&caddy, &logs, "", &asked("", 0, 1))
            .unwrap()
            .contains("protected")
    );
    let opened = target(&[("ghostship.protected", "true"), ("ghostship.allow", "logs")]);
    assert_eq!(range_refusal(&opened, &logs, "", &asked("", 0, 1)), None);
    assert!(range_refusal(&target(&[]), &logs, "", &asked(&"a".repeat(201), 0, 1)).is_some());
    assert!(range_refusal(&target(&[]), &logs, "", &asked("", 5, 5)).is_some());
    // A regular expression: a broken one is refused in plain words, a good one is not.
    let mut broken = asked("took (\\d+", 0, 1);
    broken.regex = true;
    assert_eq!(
        range_refusal(&target(&[]), &logs, "", &broken).as_deref(),
        Some("That isn't a regular expression Bottleship can use.")
    );
    let mut good = asked("took \\d+ms", 0, 1);
    good.regex = true;
    assert_eq!(range_refusal(&target(&[]), &logs, "", &good), None);
    // Plain text with the same characters is never compiled.
    assert_eq!(
        range_refusal(&target(&[]), &logs, "", &asked("took (", 0, 1)),
        None
    );
}

/// Against a throwaway container that wrote `line N Even`/`line N odd`:
/// `GHOSTSHIP_REAL_SOCKET=... LIVE_CONTAINER=name cargo test -p ghostship-engine -- --ignored range_live`.
#[tokio::test]
#[ignore = "needs a real socket and a container with known lines"]
async fn range_live_search() {
    let socket = std::env::var("GHOSTSHIP_REAL_SOCKET").unwrap();
    let docker = crate::containers::connect(&socket).unwrap();
    let target = crate::containers::find(&docker, &std::env::var("LIVE_CONTAINER").unwrap())
        .await
        .unwrap();
    let now = jiff::Timestamp::now().as_nanosecond();
    let now = i64::try_from(now).unwrap();
    let mut asked = asked("even", now - 600_000_000_000, now);
    asked.most = 10;
    let pages = logs_range(&docker, &target, &asked).await.unwrap();
    let last = pages.last().unwrap();
    println!(
        "pages {} scanned {} cut {} oldest {:?}",
        pages.len(),
        last.scanned,
        last.cut,
        last.oldest_ns
    );
    let lines: Vec<&str> = pages
        .iter()
        .flat_map(|p| p.lines.iter().map(|l| l.text.as_str()))
        .collect();
    println!("{lines:?}");
    assert_eq!(lines.len(), 10);
    assert!(lines.iter().all(|l| l.ends_with("Even")));
    assert_eq!(lines.last().copied(), Some("line 200 Even"));
    assert!(last.cut && last.scanned == 200);
    asked.contains = "Odd".to_owned();
    let none = logs_range(&docker, &target, &asked).await.unwrap();
    assert!(
        none.iter().all(|p| p.lines.is_empty()),
        "capital O: case must match"
    );
}

fn kept(text: &str, error: bool, edit: impl Fn(&mut LogsRangeRequest)) -> bool {
    let mut request = asked("Fail", 0, 1);
    edit(&mut request);
    wanted(text, error, &request, None)
}

#[test]
fn the_filters_keep_or_hide_matches_and_pick_a_stream() {
    // Smart case: a capital means exact.
    assert!(kept("Fail now", false, |_| {}));
    assert!(!kept("fail now", false, |_| {}));
    // Hiding matches keeps the rest; with no search text nothing is hidden.
    assert!(!kept("Fail now", false, |r| r.invert = true));
    assert!(kept("all well", false, |r| r.invert = true));
    assert!(kept("anything", false, |r| {
        r.contains = String::new();
        r.invert = true;
    }));
    // One stream: the other's lines are never kept, matching or not.
    assert!(!kept("Fail", true, |r| r.stream =
        ghostship_proto::logs::STREAM_OUT));
    assert!(kept("Fail", false, |r| r.stream =
        ghostship_proto::logs::STREAM_OUT));
    assert!(kept("Fail", true, |r| r.stream =
        ghostship_proto::logs::STREAM_ERR));
    assert!(!kept("Fail", false, |r| r.stream =
        ghostship_proto::logs::STREAM_ERR));
    // Both together: error output that does not match.
    assert!(kept("fine", true, |r| {
        r.invert = true;
        r.stream = ghostship_proto::logs::STREAM_ERR;
    }));
}
