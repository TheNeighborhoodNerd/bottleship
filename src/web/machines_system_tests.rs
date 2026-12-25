#![allow(clippy::unwrap_used)]
use super::*;

const AT: i64 = 1_797_000_000;

fn query(text: &str) -> FormAnswers {
    FormAnswers::parse(text)
}

fn page() -> JournalPage {
    let line = |n: i64, level: u8, text: &str| JournalLine {
        at_us: (AT - n) * 1_000_000,
        level,
        who: "sshd".to_string(),
        unit: "ssh.service".to_string(),
        text: text.to_string(),
    };
    JournalPage {
        lines: vec![
            line(5, 3, "<b>broke</b>"),
            line(9, 6, "fine"),
            line(2 * 24 * 3600, 4, "old"),
        ],
        newest: "s=a;i=9".to_string(),
        oldest: "s=a;i=1".to_string(),
        more: true,
    }
}

fn machine() -> Machine {
    Machine {
        id: "m 1".to_string(),
        name: "Attic".to_string(),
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
fn the_address_says_what_is_asked() {
    let shown = Shown::from_query(&query("q=refused&least=errors&service=ssh&time=7d"));
    let filter = shown.filter(AT).unwrap();
    assert_eq!(filter.unit, "ssh.service");
    assert_eq!(filter.contains, "refused");
    assert_eq!(filter.least, Least::Errors);
    assert_eq!(filter.since, AT - 7 * 24 * 3600);
    assert_eq!(filter.refusal(AT), None);
    let plain = Shown::from_query(&query(""));
    assert_eq!(plain.filter(AT).unwrap().since, AT - 24 * 3600);
    assert_eq!(
        Shown::from_query(&query("service=Kernel")).unit().unwrap(),
        system::KERNEL
    );
    assert_eq!(Shown::from_query(&query("service=--file")).unit(), None);
}

#[test]
fn lines_are_text_and_grouped_by_day() {
    let shown = Shown::from_query(&query("q=x"));
    let html = logs(&machine(), &shown, &Ok(page()), AT, &TimeZone::UTC).into_string();
    assert!(html.contains("&lt;b&gt;broke"));
    assert!(!html.contains("<b>broke"));
    assert_eq!(html.matches("class=\"sys-day\"").count(), 2);
    assert!(html.contains("sys-level-error"));
    assert!(html.contains("service=ssh.service"));
    assert!(html.contains("before=s%3Da%3Bi%3D1"));
}

#[test]
fn a_refusal_shows_no_empty_list() {
    let shown = Shown::from_query(&query(""));
    let why = Err("the host said no".to_string());
    let html = logs(&machine(), &shown, &why, AT, &TimeZone::UTC).into_string();
    assert!(html.contains("the host said no"));
    assert!(!html.contains("sys-lines"));
}

#[test]
fn the_chart_says_when_it_counts_problems_only() {
    let shown = Shown::from_query(&query(""));
    let mut bars = Bars {
        since: AT - 3600,
        until: AT,
        bars: vec![
            system::Bar {
                all: 10,
                warnings: 1,
                errors: 2,
            },
            system::Bar::default(),
        ],
        ..Bars::default()
    };
    let html = chart(&shown, &bars, &TimeZone::UTC).into_string();
    assert!(html.contains("2 errors, 1 warning"));
    assert!(!html.contains(words::CHART_PROBLEMS_ONLY));
    bars.problems_only = true;
    let html = chart(&shown, &bars, &TimeZone::UTC).into_string();
    assert!(html.contains(words::CHART_PROBLEMS_ONLY));
}
