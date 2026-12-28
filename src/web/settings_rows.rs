//! Settings as rows (#524, task 1): a heading, then each setting with its
//! words on the left and its control right beside them, one hairline apart,
//! and one Save for the page. Replaces the boxed card and its Change link.
//!
//! - A switch is a real checkbox (`role="switch"`) with the words On or Off
//!   beside it, drawn from the checkbox's own state, so On or Off is never
//!   colour alone and it works without a script.
//! - Every switch sends its name in a hidden `shown` list. Only the switches
//!   in that list are changed, so a form that lacks one (made by hand, or an
//!   old tab) never turns it off by leaving it out.
//! - A locked switch is drawn but sends nothing.

use maud::{Markup, html};

use crate::web::form::FormAnswers;
use crate::web::text::Text;
use crate::web::ui::{Ui, field_problem};

/// A group of rows under one heading.
pub fn group(ui: &Ui, id: &str, heading: Text, rows: Markup) -> Markup {
    html! {
        section.setting-group aria-labelledby=(id) {
            h2 id=(id) { (ui.t(heading)) }
            div.setting-rows { (rows) }
        }
    }
}

/// What a row says about itself.
pub struct Row<'a> {
    /// The control's `id` (the label points at it).
    pub id: &'a str,
    pub label: Text,
    pub hint: Option<Text>,
    pub problem: Option<Text>,
}

/// One setting: its words, then its control.
pub fn row(ui: &Ui, row: &Row<'_>, control: &Markup) -> Markup {
    let hint_id = format!("{}-hint", row.id);
    let problem_id = format!("{}-problem", row.id);
    html! {
        div.setting-row.field-has-problem[row.problem.is_some()] {
            div.setting-words {
                label.label for=(row.id) { (ui.t(row.label)) }
                @if let Some(hint) = row.hint {
                    p.hint id=(hint_id) { (ui.t(hint)) }
                }
                @if let Some(problem) = row.problem {
                    (field_problem(ui, Some(&problem_id), problem))
                }
            }
            div.setting-control { (control) }
        }
    }
}

/// An On/Off switch. `name` is also its id.
pub fn switch(ui: &Ui, name: &str, on: bool, locked: bool) -> Markup {
    html! {
        span.switch {
            @if !locked {
                input type="hidden" name="shown" value=(name);
            }
            input type="checkbox" id=(name) name=(name) value="on" role="switch"
                checked[on] disabled[locked];
            (switch_words(ui, name))
        }
    }
}

/// A switch that is one of several ticks sent under one `name`, each with its
/// own `value`, in a [`row`] that has a hint. The form says in `shown` that
/// the set was on it.
pub fn switch_of(ui: &Ui, id: &str, name: &str, value: &str, on: bool) -> Markup {
    html! {
        span.switch {
            input type="checkbox" id=(id) name=(name) value=(value) role="switch"
                autocomplete="off" checked[on] aria-describedby={ (id) "-hint" };
            (switch_words(ui, id))
        }
    }
}

/// On or Off beside a switch, whichever its checkbox says.
fn switch_words(ui: &Ui, id: &str) -> Markup {
    html! {
        label.switch-words for=(id) {
            span.switch-on { (ui.t(Text::SwitchOn)) }
            span.switch-off { (ui.t(Text::SwitchOff)) }
        }
    }
}

/// Choices drawn as joined buttons (radios), for a short list of values.
pub fn pick(name: &str, choices: &[(String, Markup)], chosen: &str) -> Markup {
    html! {
        div.pick role="radiogroup" id=(name) {
            @for (value, label) in choices {
                @let id = format!("{name}-{value}");
                input type="radio" id=(id) name=(name) value=(value) checked[value == chosen];
                label for=(id) { (label) }
            }
        }
    }
}

/// The bar at the bottom: says when something isn't saved (with a script),
/// and always holds the Save button, so saving works without one.
pub fn save_bar(ui: &Ui, save: Text) -> Markup {
    html! {
        div.save-bar {
            p.save-bar-note role="status" hidden { (ui.t(Text::SettingsUnsaved)) }
            button.button.button-secondary.save-bar-undo type="reset" hidden { (ui.t(Text::SettingsUndo)) }
            button.button type="submit" { (ui.t(save)) }
        }
        script src=(crate::web::assets::SETTINGS_BAR_SCRIPT_PATH) defer {}
    }
}

/// A switch's value from a posted form: `None` when it wasn't on the form
/// (not in the `shown` list), else whether it was ticked.
pub fn switch_value(answers: &FormAnswers, name: &str) -> Option<bool> {
    answers
        .all("shown")
        .any(|shown| shown == name)
        .then(|| answers.get(name) == Some("on"))
}

#[cfg(test)]
#[path = "settings_rows_tests.rs"]
mod tests;
