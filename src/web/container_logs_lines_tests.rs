use super::*;

fn line(at_ms: i64, text: &str) -> LogLine {
    LogLine {
        at_ns: at_ms * 1_000_000,
        error_stream: false,
        text: text.into(),
    }
}

#[test]
fn stack_trace_is_one_entry() {
    let shown = entries(
        &[
            line(0, "ERROR Unhandled exception in worker"),
            line(1, "java.lang.IllegalStateException: queue closed"),
            line(2, "\tat com.example.Queue.take(Queue.java:42)"),
            line(1000, "INFO next job"),
        ],
        false,
    );
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].lines.len(), 3);
    assert_eq!(shown[0].class(), "log-error");
    assert_eq!(shown[1].class(), "log-info");
}

#[test]
fn repeats_fold_with_count() {
    let lines: Vec<LogLine> = (0..12)
        .map(|n| line(n * 1000, "WARN slow query took 900ms"))
        .collect();
    let folded = entries(&lines, true);
    assert_eq!(folded.len(), 1);
    assert_eq!(folded[0].repeats, 12);
    assert_eq!(
        folded[0].at_ns,
        11_000 * 1_000_000,
        "the newest time is shown"
    );
    assert_eq!(entries(&lines, false).len(), 12);
}

#[test]
fn regex_tick_changes_matching() {
    let plain = search_marker("took \\d+ms", false).unwrap();
    let regex = search_marker("took \\d+ms", true).unwrap();
    assert!(!plain.is_match("took 900ms"));
    assert!(regex.is_match("took 900ms"));
    assert!(
        search_marker("Took", false).unwrap().is_match("Took")
            && !search_marker("Took", false).unwrap().is_match("took")
    );
    assert!(
        search_marker("(", true).is_none(),
        "a broken expression marks nothing"
    );
    let page = marked("a took 900ms b", Some(&regex)).into_string();
    assert_eq!(page, "a <mark>took 900ms</mark> b");
}

#[test]
fn json_line_reads_message_first_on_the_page() {
    let page =
        line_text(r#"{"level":"error","msg":"disk <full>","n":7}"#, true, None).into_string();
    assert!(
        page.starts_with(r#"<span class="log-message">disk &lt;full&gt;</span>"#),
        "{page}"
    );
    assert!(page.contains(r#"<span class="log-key">n=</span>7"#));
    let raw = line_text(r#"{"msg":"x"}"#, false, None).into_string();
    assert_eq!(raw, "{&quot;msg&quot;:&quot;x&quot;}");
}
