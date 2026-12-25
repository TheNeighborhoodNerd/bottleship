#![allow(clippy::unwrap_used)]
use super::*;
use crate::web::text::Text;

fn ui() -> Ui {
    Ui::current()
}

fn form(text: &str) -> FormAnswers {
    FormAnswers::parse(text)
}

#[test]
fn a_row_ties_its_label_and_hint_to_its_control() {
    let html = row(
        &ui(),
        &Row {
            id: "zone",
            label: Text::TimeZoneLabel,
            hint: Some(Text::TimeZoneHint),
            problem: None,
        },
        &html! { input id="zone" name="zone"; },
    )
    .into_string();
    assert!(html.contains("for=\"zone\""), "{html}");
    assert!(html.contains("id=\"zone-hint\""), "{html}");
    assert!(html.contains("setting-control"), "{html}");
}

#[test]
fn a_switch_says_on_or_off_in_words_and_is_a_real_switch() {
    let on = switch(&ui(), "whats_new", true, false).into_string();
    assert!(
        on.contains("role=\"switch\"") && on.contains("checked"),
        "{on}"
    );
    assert!(
        on.contains(">On<") && on.contains(">Off<"),
        "both words are drawn; CSS shows the one that is true: {on}"
    );
    assert!(on.contains("name=\"shown\" value=\"whats_new\""), "{on}");
}

#[test]
fn a_locked_switch_is_disabled_and_sends_nothing() {
    let locked = switch(&ui(), "prometheus", false, true).into_string();
    assert!(locked.contains("disabled"), "{locked}");
    assert!(!locked.contains("name=\"shown\""), "{locked}");
}

#[test]
fn a_switch_not_on_the_form_is_none_and_an_unticked_one_is_off() {
    assert_eq!(switch_value(&form("shown=a&a=on"), "a"), Some(true));
    assert_eq!(
        switch_value(&form("shown=a&shown=b&a=on"), "b"),
        Some(false)
    );
    assert_eq!(
        switch_value(&form("shown=a"), "b"),
        None,
        "a missing switch is not 'off'"
    );
    assert_eq!(
        switch_value(&form("b=on"), "b"),
        None,
        "a tick without being shown is ignored"
    );
}

#[test]
fn the_save_button_is_always_there_for_a_browser_without_a_script() {
    let bar = save_bar(&ui(), Text::SaveSettingsButton).into_string();
    assert!(bar.contains("type=\"submit\""), "{bar}");
    // The note and Undo start hidden; the script shows them on a change.
    assert!(
        bar.contains("save-bar-note") && bar.contains("hidden"),
        "{bar}"
    );
}

#[test]
fn a_pick_marks_the_chosen_value() {
    let html = pick(
        "days",
        &[
            ("7".into(), html! { "7 days" }),
            ("30".into(), html! { "30 days" }),
        ],
        "30",
    )
    .into_string();
    assert!(
        html.contains("id=\"days-30\" name=\"days\" value=\"30\" checked"),
        "{html}"
    );
    assert!(!html.contains("value=\"7\" checked"), "{html}");
}
