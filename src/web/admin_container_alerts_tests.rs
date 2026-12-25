use super::*;
use ghostship_proto::alerts::{LogLevel, LogRule, Pick, TextMatch};

fn saved(enabled: bool) -> Saved {
    Saved {
        id: 4,
        enabled,
        rule: alert_rules::Rule::Log(LogRule {
            id: 0,
            name: "DB errors".into(),
            pick: Pick {
                name_contains: Some("db".into()),
                ..Pick::default()
            },
            levels: vec![LogLevel::Error],
            text: Some(TextMatch {
                text: "deadlock".into(),
                regex: false,
            }),
            stream: None,
            cooldown_s: 300,
        }),
        made_by: None,
        made_at: 0,
        fired: 3,
        containers: 1,
        last: Some((1_800_000_000, "ERROR deadlock detected".into())),
        held_until: None,
    }
}

#[test]
fn a_rule_reads_as_a_sentence_with_its_counts_and_a_try_link() {
    let ui = Ui::current();
    let page = render(&ui, &[saved(true)], &[], "all", None, None, None).into_string();
    assert!(page.contains("Alert on log lines at level error, containing “deadlock”, in containers whose name contains “db”, then wait 5 minutes."), "{page}");
    assert!(
        page.contains(r#"<span class="rule-count">3</span> in 1 container · "#),
        "{page}"
    );
    assert!(page.contains(r#"<table class="stack alert-rules">"#));
    assert!(page.contains(r#"<nav class="tabs""#));
    assert!(page.contains("ERROR deadlock detected"));
    assert!(page.contains("?preview=4#tried-4"));
    assert!(page.contains(words::WATCHING_NONE));
    for form in [words::ADD_LOG, words::ADD_METRIC, words::ADD_EVENT] {
        assert!(page.contains(form));
    }
    assert!(!page.contains("command"), "no command lines anywhere");
}

#[test]
fn tabs_filter_and_a_tried_rule_shows_its_lines() {
    let ui = Ui::current();
    let paused = render(&ui, &[saved(false)], &[], "on", None, None, None).into_string();
    assert!(paused.contains(words::NONE_HERE));
    let empty = render(&ui, &[], &[], "all", None, None, None).into_string();
    assert!(empty.contains(words::NONE));
    assert!(
        !empty.contains(r#"<nav class="tabs""#),
        "no tabs before the first rule"
    );
    assert!(
        empty.contains("<details class=\"add-form\" open>"),
        "the first form starts open"
    );
    let tried = Tried {
        rule: 4,
        said: "2 matching entries".into(),
        samples: vec!["db: ERROR deadlock".into()],
    };
    let page = render(
        &ui,
        &[saved(false)],
        &[],
        "paused",
        None,
        None,
        Some(&tried),
    )
    .into_string();
    assert!(page.contains(words::PAUSED_TAG));
    assert!(page.contains("2 matching entries"));
    assert!(page.contains("db: ERROR deadlock"));
    assert!(
        !page.contains("?preview=4"),
        "the link gives way to the result"
    );
}
