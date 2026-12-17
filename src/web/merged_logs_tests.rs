use super::*;
use ghostship_proto::LogLine;

fn line(at_s: i64, text: &str) -> LogLine {
    LogLine {
        at_ns: at_s * 1_000_000_000,
        error_stream: false,
        text: text.into(),
    }
}

#[test]
fn entries_merge_by_time_and_keep_the_newest() {
    let web = vec![line(1, "GET /"), line(3, "GET /shop")];
    let db = vec![line(2, "checkpoint"), line(4, "vacuum")];
    let all = merged(&[web.clone(), db.clone()], true, 10);
    let order: Vec<(usize, &str)> = all
        .iter()
        .map(|t| (t.source, t.entry.lines[0].as_str()))
        .collect();
    assert_eq!(
        order,
        vec![
            (0, "GET /"),
            (1, "checkpoint"),
            (0, "GET /shop"),
            (1, "vacuum")
        ]
    );
    let newest = merged(&[web, db], true, 2);
    assert_eq!(newest.len(), 2);
    assert_eq!(newest[0].entry.lines[0], "GET /shop");
}

#[test]
fn the_address_carries_each_container_up_to_the_limit() {
    let names: Vec<String> = (0..25).map(|n| format!("c{n}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let address = merged_address("m 1", &refs);
    assert!(address.starts_with("/machines/logs?id=m%201&c=c0&c=c1"));
    assert_eq!(address.matches("&c=").count(), MAX_MERGED);
}
