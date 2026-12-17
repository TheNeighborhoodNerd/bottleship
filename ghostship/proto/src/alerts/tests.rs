#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

fn pick_name(name: &str) -> Pick {
    Pick {
        name_contains: Some(name.into()),
        ..Pick::default()
    }
}

fn subject<'a>(name: &'a str, image: &'a str, labels: &'a [(String, String)]) -> Subject<'a> {
    Subject {
        name,
        image,
        labels,
        stack: Some("shop"),
        machine: "m1",
    }
}

#[test]
fn pick_needs_one_field() {
    assert!(Pick::default().check().is_err());
    assert!(pick_name("api").check().is_ok());
    let both = Pick {
        all: true,
        ..pick_name("api")
    };
    assert!(both.check().is_err());
    assert!(
        Pick {
            all: true,
            ..Pick::default()
        }
        .check()
        .is_ok()
    );
    assert!(pick_name("  ").check().is_err());
}

#[test]
fn pick_matches_like_dozzles_examples() {
    let labels = vec![("env".to_string(), "prod".to_string())];
    let s = subject("shop-api", "docker.io/library/postgres:16", &labels);
    assert!(pick_name("API").matches(&s), "name contains, any case");
    let image = Pick {
        image_starts: Some("postgres".into()),
        ..Pick::default()
    };
    assert!(image.matches(&s), "registry and library/ are ignored");
    let label = Pick {
        label: Some(("env".into(), "prod".into())),
        ..Pick::default()
    };
    assert!(label.matches(&s));
    let wrong = Pick {
        label: Some(("env".into(), "dev".into())),
        ..pick_name("api")
    };
    assert!(!wrong.matches(&s), "every set field must match");
    let stack = Pick {
        stack: Some("shop".into()),
        machine: Some("m1".into()),
        ..Pick::default()
    };
    assert!(stack.matches(&s));
}

#[test]
fn smart_case_like_c1() {
    let lower = TextMatch {
        text: "disk".into(),
        regex: false,
    }
    .compile()
    .unwrap();
    assert!(lower.is_match("DISK nearly full"));
    let upper = TextMatch {
        text: "Disk".into(),
        regex: false,
    }
    .compile()
    .unwrap();
    assert!(upper.is_match("Disk full"));
    assert!(!upper.is_match("disk full"));
}

#[test]
fn regex_tick_changes_matching() {
    let re = TextMatch {
        text: r"took \d{3,}ms".into(),
        regex: true,
    }
    .compile()
    .unwrap();
    assert!(re.is_match("WARN slow query took 900ms"));
    assert!(!re.is_match("took 12ms"));
    let plain = TextMatch {
        text: r"took \d{3,}ms".into(),
        regex: false,
    }
    .compile()
    .unwrap();
    assert!(!plain.is_match("WARN slow query took 900ms"));
}

#[test]
fn bad_or_huge_regex_is_refused() {
    assert!(
        TextMatch {
            text: "(".into(),
            regex: true
        }
        .compile()
        .is_err()
    );
    let huge = TextMatch {
        text: "a{1000}{1000}".into(),
        regex: true,
    };
    assert!(huge.compile().is_err());
    assert!(
        TextMatch {
            text: "x".repeat(201),
            regex: false
        }
        .compile()
        .is_err()
    );
}

#[test]
fn ansi_is_stripped_before_matching() {
    assert_eq!(
        text::strip_ansi("\u{1b}[31mERROR\u{1b}[0m boom"),
        "ERROR boom"
    );
    assert_eq!(
        level::guess("\u{1b}[31mERROR\u{1b}[0m boom"),
        LogLevel::Error
    );
}

fn log_rule() -> LogRule {
    LogRule {
        id: 1,
        name: "chatter errors".into(),
        pick: pick_name("chatter"),
        levels: vec![LogLevel::Error],
        text: Some(TextMatch {
            text: "disk".into(),
            regex: false,
        }),
        stream: None,
        cooldown_s: 60,
    }
}

#[test]
fn level_and_text_both_apply() {
    let rule = log_rule();
    assert!(rule.check().is_ok());
    let m = rule.text.as_ref().unwrap().compile().unwrap();
    assert!(rule.line_matches(Some(&m), "disk nearly full", LogLevel::Error, Stream::Out));
    assert!(!rule.line_matches(Some(&m), "disk nearly full", LogLevel::Info, Stream::Out));
    assert!(!rule.line_matches(Some(&m), "timeout", LogLevel::Error, Stream::Out));
    let stderr_only = LogRule {
        levels: vec![],
        text: None,
        stream: Some(Stream::Err),
        ..log_rule()
    };
    assert!(stderr_only.line_matches(None, "anything", LogLevel::Unknown, Stream::Err));
    assert!(!stderr_only.line_matches(None, "anything", LogLevel::Unknown, Stream::Out));
}

#[test]
fn a_log_rule_needs_a_condition_and_an_offered_wait() {
    let empty = LogRule {
        levels: vec![],
        text: None,
        stream: None,
        ..log_rule()
    };
    assert!(empty.check().is_err());
    assert!(
        LogRule {
            cooldown_s: 61,
            ..log_rule()
        }
        .check()
        .is_err()
    );
    assert!(
        LogRule {
            cooldown_s: 21600,
            ..log_rule()
        }
        .check()
        .is_ok(),
        "6 hours, log rules only"
    );
}

#[test]
fn cooldown_holds_second_match() {
    let mut c = Cooldowns::default();
    assert!(c.allow(1, "chatter", 1000, 60));
    assert!(!c.allow(1, "chatter", 1014, 60), "14 s later: held");
    assert!(c.allow(1, "other", 1014, 60), "per container");
    assert!(c.allow(2, "chatter", 1014, 60), "per rule");
    assert!(c.allow(1, "chatter", 1060, 60));
    assert!(
        c.allow(3, "x", 5, 0) && c.allow(3, "x", 5, 0),
        "no cooldown"
    );
    c.forget(1);
    assert!(c.allow(1, "chatter", 1061, 60));
}

fn metric_rule() -> MetricRule {
    MetricRule {
        id: 2,
        name: "cpu hog".into(),
        pick: pick_name("cpuhog"),
        cpu_over: Some(50),
        memory_over: None,
        window_s: 15,
        cooldown_s: 300,
    }
}

#[test]
fn metric_rule_checks() {
    assert!(metric_rule().check().is_ok());
    assert!(
        MetricRule {
            cpu_over: None,
            ..metric_rule()
        }
        .check()
        .is_err()
    );
    assert!(
        MetricRule {
            memory_over: Some(101),
            ..metric_rule()
        }
        .check()
        .is_err()
    );
    assert!(
        MetricRule {
            cpu_over: Some(150),
            ..metric_rule()
        }
        .check()
        .is_ok(),
        "one and a half cores"
    );
    assert!(
        MetricRule {
            window_s: 16,
            ..metric_rule()
        }
        .check()
        .is_err()
    );
}

#[test]
fn either_limit_fires() {
    let rule = MetricRule {
        memory_over: Some(90),
        ..metric_rule()
    };
    assert!(rule.over(51.0, 0.0));
    assert!(rule.over(0.0, 91.0));
    assert!(!rule.over(50.0, 90.0), "at the limit is not over");
}

#[test]
fn window_must_fill_first() {
    let mut w = Window::new(5);
    for _ in 0..4 {
        assert!(!w.push(true));
    }
    assert!(w.push(true));
}

#[test]
fn eighty_percent_fires_seventy_does_not() {
    let mut w = Window::new(10);
    let mut fired = false;
    for i in 0..10 {
        fired = w.push(i >= 2); // 8 of 10 over
    }
    assert!(fired);
    let mut w = Window::new(10);
    for i in 0..10 {
        fired = w.push(i >= 3); // 7 of 10
    }
    assert!(!fired);
    assert!(
        Window::new(1).push(true),
        "a one-sample window answers at once"
    );
}

#[test]
fn exit_137_names_sigkill_not_memory() {
    assert_eq!(exit_words(137), "137 (SIGKILL)");
    assert_eq!(exit_words(143), "143 (SIGTERM)");
    assert_eq!(exit_words(1), "1");
}

#[test]
fn events_from_engine_words() {
    assert_eq!(EventName::from_engine("die"), Some(EventName::Die));
    assert_eq!(
        EventName::from_engine("health_status: unhealthy"),
        Some(EventName::Unhealthy)
    );
    assert_eq!(EventName::from_engine("exec_start: sh"), None);
    let rule = EventRule {
        id: 3,
        name: "deaths".into(),
        pick: Pick {
            all: true,
            ..Pick::default()
        },
        events: vec![],
        cooldown_s: 0,
    };
    assert!(rule.check().is_err());
}

#[test]
fn lines_are_cut() {
    let long = "x".repeat(400);
    let many: Vec<&str> = std::iter::repeat_n(long.as_str(), 30).collect();
    let cut = cut_lines(many);
    assert_eq!(cut.len(), MAX_MATCH_LINES);
    assert_eq!(cut[0].chars().count(), MAX_LINE + 1);
}

#[test]
fn old_bottleship_message_without_new_fields_parses() {
    let rule: LogRule = serde_json::from_str(r#"{"id":1,"name":"n","pick":{"all":true}}"#).unwrap();
    assert_eq!(rule.cooldown_s, 0);
    let rule: MetricRule =
        serde_json::from_str(r#"{"id":1,"name":"n","pick":{"all":true},"cpu_over":80}"#).unwrap();
    assert_eq!((rule.window_s, rule.cooldown_s), (15, 300));
}
