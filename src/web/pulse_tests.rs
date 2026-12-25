//! Tests for the pulse drawing (kept out of `web/pages`, whose quoted
//! words must all be `Text`).

#![allow(clippy::unwrap_used)]

use crate::uptime::Beat;

use crate::uptime::pulse::{items, overall};
use crate::web::pages::pulse::{bars, line, overall_line, overall_strip};
use crate::web::ui::Ui;

fn drawn(beats: &[Beat]) -> String {
    line(&Ui::default(), &items(beats, None), false, 1_000_000).into_string()
}

fn beat(at: i64, up: bool) -> Beat {
    Beat {
        at,
        up,
        ms: up.then_some(20),
    }
}

#[test]
fn all_up_is_one_path_of_spikes_with_a_sentence_for_screen_readers() {
    let beats: Vec<Beat> = (0..3).map(|n| beat(n * 60, true)).collect();
    let html = drawn(&beats);
    assert_eq!(html.matches("<path").count(), 1, "{html}");
    assert!(html.contains("class=\"pulse-spike\""));
    assert!(
        html.contains("aria-label=\"3 of the last 3 checks answered\""),
        "{html}"
    );
    assert!(!html.contains("pulse-word"), "up carries no word");
}

#[test]
fn down_is_a_flat_line_with_the_word_down_and_paused_is_dotted_with_its_word() {
    let beats = [beat(0, true), beat(60, false), beat(120, false)];
    let html = drawn(&beats);
    assert!(
        html.contains("pulse-bump") && html.contains("pulse-flat"),
        "{html}"
    );
    assert!(html.contains("pulse-word-down\">Down<"), "{html}");
    let paused = line(&Ui::default(), &items(&beats, None), true, 0).into_string();
    assert!(paused.contains("class=\"pulse-paused\""));
    assert!(paused.contains(">Paused<"), "{paused}");
    assert!(!paused.contains("pulse-spike"));
}

#[test]
fn no_results_is_a_gap_with_its_words_never_up_or_down() {
    let html = drawn(&[]);
    assert!(html.contains("Nothing recorded yet"), "{html}");
    assert!(!html.contains("<path"));
}

#[test]
fn a_gap_leaves_a_blank_and_starts_a_new_path() {
    let beats = [
        beat(0, true),
        beat(60, true),
        beat(120, true),
        beat(5000, true),
    ];
    let html = drawn(&beats);
    assert_eq!(html.matches("<path").count(), 2, "{html}");
}

#[test]
fn one_result_is_one_spike_and_a_newer_one_gets_the_glow() {
    let html = line(
        &Ui::default(),
        &items(&[beat(990_000, true)], None),
        false,
        990_030,
    )
    .into_string();
    assert!(html.contains("pulse-fresh"), "{html}");
    assert_eq!(html.matches("<path").count(), 1);
    let old = line(
        &Ui::default(),
        &items(&[beat(10, true)], None),
        false,
        990_030,
    )
    .into_string();
    assert!(!old.contains("pulse-fresh"));
}

#[test]
fn each_result_can_be_pointed_at_on_a_checks_own_page() {
    let beats = [beat(0, true), beat(60, true)];
    let html = bars(&Ui::default(), &items(&beats, Some(5))).into_string();
    assert_eq!(html.matches("<li ").count(), 2, "{html}");
    assert!(html.contains("20 ms"), "{html}");
}

#[test]
fn the_wide_line_flat_only_when_every_check_is_down_and_says_how_many_are_down() {
    let now = 100_000;
    let up = [beat(now - 20, true)];
    let down = [beat(now - 20, false)];
    let wide =
        |all: &[&[Beat]]| overall_line(&Ui::default(), &overall(all, now, 3), now).into_string();
    let some = wide(&[&up, &down, &down]);
    assert!(some.contains("2 down"), "{some}");
    assert!(
        some.contains("pulse-spike") && some.contains("pulse-dot"),
        "{some}"
    );
    let all = wide(&[&down, &down]);
    assert!(
        all.contains("pulse-flat") && !all.contains("pulse-spike"),
        "{all}"
    );
    let good = wide(&[&up]);
    assert!(good.contains("Everything is up"), "{good}");
    assert!(!good.contains("pulse-dot"));
    assert!(wide(&[]).contains("Nothing recorded yet"));
}

#[test]
fn the_wide_bar_is_one_bar_a_minute_and_says_how_many_are_down() {
    let now = 100_000;
    let up = [beat(now - 20, true)];
    let down = [beat(now - 20, false)];
    let wide = |all: &[&[Beat]]| overall_strip(&Ui::default(), &overall(all, now, 3)).into_string();
    let some = wide(&[&up, &down, &down]);
    assert_eq!(some.matches("<li ").count(), 3, "{some}");
    assert!(
        some.contains("2 down") && some.contains("beat-retry"),
        "{some}"
    );
    assert!(wide(&[&down]).contains("beat-down"));
    assert!(wide(&[&up]).contains("Everything is up"));
    assert!(wide(&[]).contains("beat-none"));
}
