#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn answer(status: u16, body: &str) -> Answer {
    Answer {
        status,
        body: body.to_string(),
        headers: Vec::new(),
    }
}

#[test]
fn a_query_is_one_line_and_a_panel_is_read_back() {
    assert_eq!(clean("  up{job=\"a  b\"}\n").unwrap(), "up{job=\"a  b\"}");
    assert_eq!(clean("a\nb").unwrap(), "a b");
    assert_eq!(clean(" \t"), None);
    assert_eq!(clean(&"a".repeat(MOST_QUERY + 1)), None);
    assert_eq!(
        panel_of(&panel_query("home-lab_1", 7)),
        Some(("home-lab_1", 7))
    );
    for wrong in ["up", "panel:../1", "panel:a/x", "panel:/1", "panel:a"] {
        assert_eq!(panel_of(wrong), None, "{wrong}");
    }
}

#[test]
fn lines_are_called_by_what_tells_them_apart() {
    // As Prometheus 3 answers.
    let two = json!({"status": "success", "data": {"resultType": "matrix", "result": [
        {"metric": {"__name__": "up", "instance": "nas", "job": "node"},
         "values": [[1_797_946_687, "1"], [1_797_946_717.5, "NaN"], [1_797_946_747, "0.5"]]},
        {"metric": {"__name__": "up", "instance": "desk", "job": "node"},
         "values": [[1_797_946_687, "0"]]},
        {"metric": {"__name__": "up", "instance": "gone", "job": "node"}, "values": []},
    ]}});
    let drawn = prometheus_lines(&two).unwrap();
    let labels: Vec<&str> = drawn.lines.iter().map(|line| line.label.as_str()).collect();
    assert_eq!(labels, ["desk", "nas"]);
    assert_eq!(drawn.found, 2);
    // What isn't a number is a gap.
    assert_eq!(
        drawn.lines[1].points,
        [(1_797_946_687, 1.0), (1_797_946_747, 0.5)]
    );
    // With nothing to tell it by, the graph's own name is used.
    let one = json!({"data": {"result": [{"metric": {}, "values": [[1, "2"]]}]}});
    assert_eq!(prometheus_lines(&one).unwrap().lines[0].label, "");
    assert_eq!(prometheus_lines(&json!({})), Err(Problem::Unreadable));
}

#[test]
fn only_the_highest_lines_are_kept() {
    let many: Vec<Value> = (0..30)
        .map(|n| json!({"metric": {"cpu": n.to_string()}, "values": [[1, n.to_string()]]}))
        .collect();
    let drawn = prometheus_lines(&json!({"data": {"result": many}})).unwrap();
    assert_eq!((drawn.lines.len(), drawn.found), (MOST_LINES, 30));
    assert!(drawn.lines.iter().all(|line| line.points[0].1 >= 18.0));
}

#[test]
fn grafanas_frames_become_lines_without_the_hidden_ones() {
    // As Grafana 13 answers, shortened.
    let frame = |name: &str, labels: Value, config: Value, values: Value| {
        json!({
            "schema": {"fields": [
                {"name": "Time", "type": "time"},
                {"name": name, "type": "number", "labels": labels, "config": config},
            ]},
            "data": {"values": [[1_797_946_700_000_i64, 1_797_946_720_000_i64], values]},
        })
    };
    let found = json!({"results": {
        "A": {"frames": [
            frame("Value", json!({"code": "200", "job": "p"}),
                  json!({"displayNameFromDS": "{code=\"200\", job=\"p\"}"}), json!([1, null])),
            frame("Value", json!({"code": "404", "job": "p"}),
                  json!({"displayNameFromDS": "not found"}), json!([2, 3])),
        ]},
        "B": {"frames": [frame("A-series", json!({}), json!({}), json!([4, 5]))]},
        "C": {"frames": [frame("secret", json!({}), json!({}), json!([6, 7]))]},
    }});
    let drawn = grafana_lines(&found, &["C".to_string()]).unwrap();
    let lines: Vec<(&str, usize)> = drawn
        .lines
        .iter()
        .map(|line| (line.label.as_str(), line.points.len()))
        .collect();
    assert_eq!(lines, [("200", 1), ("A-series", 2), ("not found", 2)]);
}

#[test]
fn what_an_app_says_is_shown_but_never_its_key() {
    let wrong = answer(
        400,
        r#"{"status":"error","error":"1:4: parse error:\nunexpected end"}"#,
    );
    assert_eq!(
        read(&wrong, ""),
        Err(Trouble::Said("1:4: parse error: unexpected end".into()))
    );
    let grafana = answer(400, r#"{"results":{"A":{"error":"bad_data","frames":[]}}}"#);
    assert_eq!(read(&grafana, "k"), Err(Trouble::Said("bad_data".into())));
    let leaking = answer(400, r#"{"message":"no user with glsa_abc"}"#);
    assert_eq!(
        read(&leaking, "glsa_abc"),
        Err(Trouble::App(Problem::Status(400)))
    );
    assert_eq!(
        read(&leaking, "me:glsa_abc"),
        Err(Trouble::App(Problem::Status(400)))
    );
    assert_eq!(
        read(&answer(401, "{}"), ""),
        Err(Trouble::App(Problem::Refused))
    );
    assert_eq!(
        read(&answer(200, "<html>"), ""),
        Err(Trouble::App(Problem::Unreadable))
    );
}

fn sources() -> Sources {
    Sources::read(&json!({
        "defaultDatasource": "Test data",
        "datasources": {
            "Home": {"uid": "homeprom", "type": "prometheus"},
            "Test data": {"uid": "testd", "type": "testdata"},
        },
    }))
}

#[test]
fn a_panels_queries_are_sent_with_the_saved_values_of_its_variables() {
    let dashboard = json!({"dashboard": {
        "templating": {"list": [
            {"name": "job", "current": {"value": "node"}},
            {"name": "host", "current": {"value": ["nas", "desk"]}},
            {"name": "every", "current": {"value": ["$__all"]}},
            {"name": "ds", "current": {"value": "homeprom"}},
        ]},
        "panels": [
            {"id": 1, "type": "row", "panels": [{
                "id": 2,
                "datasource": {"uid": "${ds}"},
                "targets": [
                    {"refId": "A", "expr": "x{job=\"$job\",h=~\"${host:regex}\",e=~\"[[every]]\"}[$__interval]"},
                    {"refId": "B", "datasource": {"uid": "gone"}, "expr": "y"},
                    {"refId": "C", "datasource": "Test data", "hide": true},
                    {"refId": "D", "datasource": {"uid": "__expr__"}, "expression": "$A + $jobs"},
                ],
            }]},
            {"id": 3, "type": "text"},
            {"id": 4, "targets": [{"scenarioId": "random_walk"}]},
        ],
    }});
    let (queries, hidden) = panel_queries(&dashboard, 2, &sources()).unwrap();
    assert_eq!(hidden, ["C"]);
    assert_eq!(queries.len(), 3, "one asks a data source that is gone");
    assert_eq!(
        queries[0]["expr"],
        "x{job=\"node\",h=~\"(nas|desk)\",e=~\".*\"}[$__interval]"
    );
    assert_eq!(queries[0]["datasource"]["uid"], "homeprom");
    assert_eq!(queries[0]["range"], true);
    assert_eq!(queries[1]["datasource"]["uid"], "testd");
    assert_eq!(queries[2]["expression"], "$A + $jobs");
    // No data source of its own: Grafana's default.
    let (queries, _) = panel_queries(&dashboard, 4, &sources()).unwrap();
    assert_eq!(queries[0]["datasource"]["uid"], "testd");
    assert!(panel_queries(&dashboard, 3, &sources()).is_none());
    assert!(panel_queries(&dashboard, 9, &sources()).is_none());
    let picks = panel_picks(&dashboard, "home");
    let asks: Vec<&str> = picks.iter().map(|one| one.query.as_str()).collect();
    assert_eq!(asks, ["panel:home/2", "panel:home/4"]);
    // A typed query goes to a Prometheus, whatever the default is.
    assert_eq!(sources().prometheus().unwrap().uid, "homeprom");
}

#[test]
fn a_picked_counter_is_drawn_as_how_fast_it_climbs() {
    let all = json!({"data": ["net_bytes_total", "mem_bytes", "up", "scrape_duration_seconds", "wait_seconds_count"]});
    let about = json!({"data": {"mem_bytes": [{"type": "gauge", "help": "Memory in use."}],
        "wait_seconds": [{"type": "histogram", "help": "Waiting."}]}});
    let picks = name_picks(&all, &about);
    let found: Vec<(&str, Shown)> = picks
        .iter()
        .map(|one| (one.query.as_str(), one.shown))
        .collect();
    assert_eq!(
        found,
        [
            ("rate(net_bytes_total[5m])", Shown::Speed),
            ("mem_bytes", Shown::Bytes),
            ("up", Shown::Number),
            ("scrape_duration_seconds", Shown::Seconds),
            ("rate(wait_seconds_count[5m])", Shown::Number),
        ]
    );
    assert_eq!(picks[1].about, "Memory in use.");
    assert_eq!(picks[4].about, "Waiting.");
}
