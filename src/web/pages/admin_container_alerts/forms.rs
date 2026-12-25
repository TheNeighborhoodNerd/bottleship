//! The three "add a rule" forms of the Container alerts page.

use maud::{Markup, html};

use ghostship_proto::alerts::{
    COOLDOWN_STOPS, EventName, LOG_COOLDOWN_STOPS, LogLevel, WINDOW_STOPS,
};

use super::{SAVE, words};
use crate::machines::alert_rules_form::{
    LEVELS, PICK_BY, event_key, event_words, level_words, seconds_words,
};
use crate::web::ui::hidden_field;

fn wait_select(field: &str, stops: &[u32], chosen: u32) -> Markup {
    html! {
        div.field {
            label.label for=(field) { (words::WAIT) }
            select.text-input id=(field) name="cooldown" {
                @for stop in stops {
                    option value=(stop) selected[*stop == chosen] { (seconds_words(*stop)) }
                }
            }
        }
    }
}

fn common_fields(kind: &str, machines: &[(String, String)]) -> Markup {
    let id = |name: &str| format!("{kind}-{name}");
    html! {
        (hidden_field("kind", kind))
        div.field {
            label.label for=(id("name")) { (words::NAME) }
            input.text-input type="text" id=(id("name")) name="name" maxlength="80" required;
        }
        div.field {
            label.label for=(id("pick")) { (words::PICK) }
            select.text-input id=(id("pick")) name="pick_by" {
                @for (key, shown) in PICK_BY {
                    option value=(key) { (shown) }
                }
            }
        }
        div.field {
            label.label for=(id("value")) { (words::PICK_VALUE) }
            p.hint id=(id("value-hint")) { (words::PICK_HINT) }
            input.text-input type="text" id=(id("value")) name="pick_value" maxlength="200"
                aria-describedby=(id("value-hint")) list=(id("machines"));
            datalist id=(id("machines")) {
                @for (_, name) in machines { option value=(name) {} }
            }
        }
    }
}

/// With no rules yet, the log form starts open: the page shows what a rule is.
pub(super) fn add_forms(machines: &[(String, String)], first: bool) -> Markup {
    html! {
        div.add-forms {
        details.add-form open[first] {
            summary { (words::ADD_LOG) }
            form method="post" action=(SAVE) novalidate {
                (hidden_field("do", "add"))
                (common_fields("log", machines))
                fieldset.field {
                    legend.label { (words::LEVELS) }
                    @for level in LEVELS {
                        label.checkbox {
                            input type="checkbox" name="level" value=(level.word()) checked[level == LogLevel::Error];
                            (super::words::SPACE) (level_words(level))
                        }
                    }
                }
                div.field {
                    label.label for="log-text" { (words::TEXT) }
                    p.hint id="log-text-hint" { (words::TEXT_HINT) }
                    input.text-input.code type="text" id="log-text" name="text" maxlength="200" aria-describedby="log-text-hint";
                    label.checkbox { input type="checkbox" name="regex" value="1"; (words::SPACE) (words::REGEX) }
                }
                div.field {
                    label.label for="log-stream" { (words::STREAM) }
                    select.text-input id="log-stream" name="stream" {
                        option value="" { (words::STREAM_ANY) }
                        option value="err" { (words::STREAM_ERR) }
                        option value="out" { (words::STREAM_OUT) }
                    }
                }
                (wait_select("log-wait", &LOG_COOLDOWN_STOPS, 60))
                button.button type="submit" { (words::ADD) }
            }
        }
        details.add-form {
            summary { (words::ADD_METRIC) }
            form method="post" action=(SAVE) novalidate {
                (hidden_field("do", "add"))
                (common_fields("metric", machines))
                div.field {
                    label.label for="metric-cpu" { (words::CPU) }
                    input.text-input type="text" inputmode="numeric" id="metric-cpu" name="cpu" value="80";
                }
                div.field {
                    label.label for="metric-memory" { (words::MEMORY) }
                    input.text-input type="text" inputmode="numeric" id="metric-memory" name="memory";
                }
                div.field {
                    label.label for="metric-window" { (words::WINDOW) }
                    select.text-input id="metric-window" name="window" {
                        @for stop in WINDOW_STOPS {
                            option value=(stop) { (seconds_words(stop)) }
                        }
                    }
                }
                (wait_select("metric-wait", &COOLDOWN_STOPS, 300))
                button.button type="submit" { (words::ADD) }
            }
        }
        details.add-form {
            summary { (words::ADD_EVENT) }
            form method="post" action=(SAVE) novalidate {
                (hidden_field("do", "add"))
                (common_fields("event", machines))
                fieldset.field {
                    legend.label { (words::EVENTS) }
                    @for event in EventName::ALL {
                        label.checkbox {
                            input type="checkbox" name="event" value=(event_key(event)) checked[event == EventName::Die];
                            (super::words::SPACE) (event_words(event))
                        }
                    }
                }
                (wait_select("event-wait", &COOLDOWN_STOPS, 0))
                button.button type="submit" { (words::ADD) }
            }
        }
        }
    }
}
