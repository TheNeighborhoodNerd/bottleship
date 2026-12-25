#![allow(clippy::unwrap_used)]
use super::*;

fn address(text: &str) -> IpAddr {
    text.parse().unwrap()
}

#[test]
fn the_same_address_and_browser_count_once() {
    let mut unique = Unique::new("2026-12-13".into(), false);
    for _ in 0..5 {
        unique.add(address("192.0.2.10"), "Firefox/140");
    }
    assert_eq!(unique.estimate(), 1);
}

#[test]
fn the_same_address_with_two_browsers_counts_twice() {
    let mut unique = Unique::new("2026-12-13".into(), false);
    unique.add(address("192.0.2.10"), "Firefox/140");
    unique.add(address("192.0.2.10"), "Safari/18");
    assert_eq!(unique.estimate(), 2);
}

#[test]
fn a_member_at_two_addresses_counts_once() {
    let mut unique = Unique::new("2026-12-13".into(), false);
    unique.add_member(7);
    unique.add_member(7);
    unique.add_member(8);
    assert_eq!(unique.estimate(), 2);
}

#[test]
fn one_ipv6_block_with_one_browser_is_one_visitor() {
    // Phones change the last half of an IPv6 address often; the /64 stays.
    let mut unique = Unique::new("2026-12-13".into(), false);
    unique.add(address("2001:db8:1:2::10"), "Firefox/140");
    unique.add(address("2001:db8:1:2::99"), "Firefox/140");
    assert_eq!(unique.estimate(), 1);
}

#[test]
fn ten_thousand_visitors_are_within_two_percent() {
    // Fixed keys, so the test gives the same answer each run; several, so
    // one lucky key can't hide a bad estimator.
    for seed in 1u8..=8 {
        let mut unique = Unique::with_key_for_test("2026-12-13", [seed; 32]);
        for n in 0u32..10_000 {
            let [_, b, c, d] = n.to_be_bytes();
            let address = IpAddr::from([10, b, c, d]);
            // Twice each: repeats don't add.
            unique.add(address, "Firefox/140");
            unique.add(address, "Firefox/140");
        }
        let estimate = unique.estimate() as f64;
        let error = (estimate - 10_000.0).abs() / 10_000.0;
        assert!(error <= 0.02, "key {seed}: estimate {estimate}");
    }
}

#[test]
fn midnight_gives_the_number_and_a_new_key() {
    let mut unique = Unique::new("2026-12-13".into(), false);
    unique.add(address("192.0.2.10"), "Firefox/140");
    unique.add(address("192.0.2.11"), "Firefox/140");
    let before = unique.key_for_test();
    let code_before = unique.code_for_test(address("192.0.2.10"), "Firefox/140");
    assert_eq!(unique.roll("2026-12-13"), None, "same day: nothing closes");
    assert_eq!(unique.key_for_test(), before);
    let closed = unique.roll("2026-12-14").unwrap();
    assert_eq!(
        closed,
        DayCount {
            day: "2026-12-13".into(),
            visitors: 2,
            partial: false,
        }
    );
    assert_ne!(unique.key_for_test(), before);
    // The same visitor gets another code the next day.
    assert_ne!(
        unique.code_for_test(address("192.0.2.10"), "Firefox/140"),
        code_before
    );
    assert_eq!(unique.estimate(), 0);
    assert_eq!(unique.day(), "2026-12-14");
}

#[test]
fn the_first_day_after_a_start_is_partial_and_the_next_is_not() {
    // Bottleship starts with an unnamed day; the first roll names it.
    let mut unique = Unique::new(String::new(), true);
    assert_eq!(unique.roll("2026-12-13"), None);
    unique.add(address("192.0.2.10"), "Firefox/140");
    let first = unique.roll("2026-12-14").unwrap();
    assert!(first.partial);
    assert_eq!(first.day, "2026-12-13");
    let second = unique.roll("2026-12-15").unwrap();
    assert!(!second.partial);
}

#[test]
fn a_day_the_switch_changed_is_partial() {
    let mut unique = Unique::new("2026-12-13".into(), false);
    unique.mark_partial();
    assert!(unique.roll("2026-12-14").unwrap().partial);
}

#[test]
fn closing_early_is_partial_and_keeps_counting() {
    let mut unique = Unique::new("2026-12-13".into(), false);
    unique.add(address("192.0.2.10"), "Firefox/140");
    let early = unique.close_early();
    assert_eq!(
        early,
        DayCount {
            day: "2026-12-13".into(),
            visitors: 1,
            partial: true,
        }
    );
}

#[test]
fn under_five_shows_fewer_than_five() {
    assert_eq!(shown(0), Shown::FewerThanFive);
    assert_eq!(shown(4), Shown::FewerThanFive);
    assert_eq!(shown(5), Shown::About(5));
    assert_eq!(shown(1234), Shown::About(1234));
}

#[test]
fn debug_output_never_holds_the_key() {
    let mut unique = Unique::new("2026-12-13".into(), true);
    unique.add(address("192.0.2.10"), "Firefox/140");
    let key = unique.key_for_test();
    let shown = format!("{unique:?} {unique:#?}");
    assert!(shown.contains("2026-12-13"));
    let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
    assert!(!shown.contains(&hex));
    assert!(!shown.contains(&format!("{key:?}")));
    assert!(!shown.contains("192.0.2.10"));
}
