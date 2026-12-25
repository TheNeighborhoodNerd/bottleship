//! A container's Inspect tab (C5 Task 5): the engine's own inspect answer,
//! hidden by rule on the machine and again on arrival, as a tree of
//! folding sections (no JavaScript) or as indented text.

use maud::{Markup, html};
use serde_json::Value;

use crate::machines::{self, Machine, words};
use crate::web::pages::container_page::{Tab, container_address};

/// Deeper than this, the tree shows the rest as text.
const TREE_DEPTH: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Tree,
    Text,
}

impl View {
    pub fn from_query(key: &str) -> Self {
        if key == "text" {
            View::Text
        } else {
            View::Tree
        }
    }
}

/// The tab. `asked`: what the machine answered, `None` when not asked.
pub fn tab(
    machine: &Machine,
    container: &str,
    locked: bool,
    asked: Option<&Result<(Value, bool), machines::Answer>>,
    view: View,
) -> Markup {
    if locked {
        return html! { p.notice { (words::LOGS_OWNER_ONLY) } };
    }
    if !machine.allowed.iter().any(|word| word == "inspect") {
        return html! { p.notice { (words::DETAILS_OFF) } };
    }
    let Some(asked) = asked else {
        return html! { p.notice { (words::RAW_UPDATE) } };
    };
    let tree_link = container_address(&machine.id, container, Some(Tab::Inspect.key()));
    let text_link = [tree_link.as_str(), "&view=text"].concat();
    html! {
        p.hint { (words::RAW_INTRO) }
        @match asked {
            Err(answer) => p.notice.notice-important role="status" { (words::answer(answer).1) },
            Ok((tree, cut)) => {
                nav.raw-views aria-label=(words::RAW_VIEWS_NAV) {
                    @if view == View::Tree {
                        a href=(tree_link) aria-current="page" { (words::RAW_VIEW_TREE) }
                        a href=(text_link) { (words::RAW_VIEW_TEXT) }
                    } @else {
                        a href=(tree_link) { (words::RAW_VIEW_TREE) }
                        a href=(text_link) aria-current="page" { (words::RAW_VIEW_TEXT) }
                    }
                }
                @if *cut { p.notice { (words::RAW_CUT) } }
                @if view == View::Text {
                    pre.raw-text { code { (pretty(tree)) } }
                } @else {
                    div.raw-tree { (branch(tree, 0)) }
                }
            }
        }
    }
}

fn pretty(tree: &Value) -> String {
    serde_json::to_string_pretty(tree).unwrap_or_default()
}

fn leaf(value: &Value) -> Markup {
    match value {
        Value::String(text) if text.is_empty() => html! { span.muted { (words::RAW_EMPTY) } },
        Value::String(text) => html! { code { (text) } },
        Value::Null => html! { span.muted { "null" } },
        other => html! { code { (other.to_string()) } },
    }
}

fn is_branch(value: &Value) -> bool {
    match value {
        Value::Object(map) => !map.is_empty(),
        Value::Array(items) => !items.is_empty(),
        _ => false,
    }
}

/// One level: plain values as a list of name and value, objects and lists
/// as folding sections, the top level open.
fn branch(value: &Value, depth: usize) -> Markup {
    if depth >= TREE_DEPTH {
        return html! { pre.raw-text { code { (pretty(value)) } } };
    }
    let entries: Vec<(String, &Value)> = match value {
        Value::Object(map) => map
            .iter()
            .map(|(name, inner)| (name.clone(), inner))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, inner)| (index.to_string(), inner))
            .collect(),
        other => return leaf(other),
    };
    // The top level opens its first section only; the rest are one click, so the tab fits
    // the column.
    let first_branch = entries.iter().position(|(_, inner)| is_branch(inner));
    html! {
        dl.raw-level {
            @for (at, (name, inner)) in entries.iter().enumerate() {
                @if is_branch(inner) {
                    div.raw-entry {
                        dt.raw-branch {
                            details open[depth < 1 && first_branch == Some(at)] {
                                summary { (name) }
                                (branch(inner, depth + 1))
                            }
                        }
                    }
                } @else {
                    div.raw-entry { dt { (name) } dd { (leaf(inner)) } }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../container_raw_tests.rs"]
mod tests;
