//! The processes inside a container (C5 Task 6), on its Stats tab: the
//! engine's `top`, hidden like log lines, sorted by any column and
//! searched, all by plain links and a form (no JavaScript).

use ghostship_proto::processes::{ProcessList, WORD};
use maud::{Markup, html};

use crate::machines::{self, Machine, words};
use crate::web::pages::common::CONTAINERS_ONE;
use crate::web::pages::container_page::{Tab, container_address};
use crate::web::ui::hidden_field;

/// How the list is asked to be shown: `?pq=` search, `?psort=` a column's
/// number, `?pdir=desc`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub search: String,
    pub sort: Option<usize>,
    pub descending: bool,
}

impl Shown {
    pub fn from_query(query: &crate::web::form::FormAnswers) -> Self {
        Self {
            search: query
                .get("pq")
                .unwrap_or("")
                .trim()
                .chars()
                .take(100)
                .collect(),
            sort: query.get("psort").and_then(|column| column.parse().ok()),
            descending: query.get("pdir") == Some("desc"),
        }
    }
}

/// Whether the machine shows processes at all.
pub fn offered(machine: &Machine) -> bool {
    machine.allowed.iter().any(|word| word == WORD)
        && machine
            .features
            .iter()
            .any(|feature| feature == ghostship_proto::processes::FEATURE_PROCESSES)
}

fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

/// The rows the search finds, in the order asked.
pub fn rows<'a>(list: &'a ProcessList, shown: &Shown) -> Vec<&'a Vec<String>> {
    let needle = shown.search.to_lowercase();
    let mut found: Vec<&Vec<String>> = list
        .rows
        .iter()
        .filter(|row| {
            needle.is_empty() || row.iter().any(|cell| cell.to_lowercase().contains(&needle))
        })
        .collect();
    if let Some(column) = shown.sort.filter(|column| *column < list.titles.len()) {
        found.sort_by(|a, b| {
            let order = compare(
                a.get(column).map_or("", String::as_str),
                b.get(column).map_or("", String::as_str),
            );
            if shown.descending {
                order.reverse()
            } else {
                order
            }
        });
    }
    found
}

fn sort_link(machine: &str, container: &str, shown: &Shown, column: usize) -> String {
    let mut link = container_address(machine, container, Some(Tab::Stats.key()));
    link.push_str("&psort=");
    link.push_str(&column.to_string());
    if shown.sort == Some(column) && !shown.descending {
        link.push_str("&pdir=desc");
    }
    if !shown.search.is_empty() {
        link.push_str("&pq=");
        link.push_str(&crate::web::form::percent_encode(&shown.search));
    }
    link.push_str("#processes-heading");
    link
}

/// The section. `running`: a stopped container has none and isn't asked.
pub fn section(
    machine: &Machine,
    container: &str,
    running: bool,
    asked: Option<&Result<ProcessList, machines::Answer>>,
    shown: &Shown,
) -> Markup {
    if !offered(machine) {
        return html! {};
    }
    html! {
        section.container-processes aria-labelledby="processes-heading" {
            h2 #processes-heading { (words::PROCESSES_HEADING) }
            @if !running {
                p { (words::PROCESSES_NOT_RUNNING) }
            } @else {
                @match asked {
                    None => {},
                    Some(Err(answer)) => p.notice.notice-important role="status" { (words::answer(answer).1) },
                    Some(Ok(list)) => (table(machine, container, list, shown)),
                }
            }
        }
    }
}

fn table(machine: &Machine, container: &str, list: &ProcessList, shown: &Shown) -> Markup {
    let found = rows(list, shown);
    html! {
        form.inline-form method="get" action=(CONTAINERS_ONE) role="search" {
            (hidden_field("id", &machine.id))
            (hidden_field("name", container))
            (hidden_field("tab", Tab::Stats.key()))
            label for="processes-search" { (words::PROCESSES_SEARCH) }
            input.text-input #processes-search type="search" name="pq" value=(shown.search) maxlength="100";
            button.button.button-secondary type="submit" { (words::PROCESSES_SEARCH_BUTTON) }
        }
        @if list.cut { p.notice { (words::PROCESSES_CUT) } }
        @if found.is_empty() {
            p { (words::PROCESSES_NONE_FOUND) }
        } @else {
            div.table-scroll {
                table.container-table.processes-table {
                    caption.visually-hidden { (words::processes_caption(found.len(), list.rows.len())) }
                    thead { tr {
                        @for (column, title) in list.titles.iter().enumerate() {
                            @let state = (shown.sort == Some(column)).then_some(if shown.descending { "descending" } else { "ascending" });
                            th scope="col" aria-sort=[state] {
                                a.sort-link href=(sort_link(&machine.id, container, shown, column)) {
                                    (title)
                                    (crate::web::pieces::list::sort_mark(state.map(|state| state == "ascending")))
                                }
                            }
                        }
                    } }
                    tbody {
                        @for row in &found {
                            tr { @for cell in row.iter() { td { code { (cell) } } } }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../container_processes_tests.rs"]
mod tests;
