//! Hosts > Services: every host's system services in one list, failed ones
//! first. Read only: starting and stopping stay on each host's own page.

use std::collections::HashMap;

use maud::{Markup, html};

use crate::machines::{Machine, units, words};
use crate::web::pages::common::MACHINES;
use crate::web::pages::machines_tabs::{Tab, tab_address};
use crate::web::pieces::chips::{self, Needs, State};
use crate::web::pieces::list;
use crate::web::pieces::tabs::Choice;

/// Which services the list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    All,
    Failed,
    Running,
    Stopped,
}

impl Show {
    pub const ALL: [Self; 4] = [Self::All, Self::Failed, Self::Running, Self::Stopped];

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|show| show.key() == key)
            .unwrap_or(Self::All)
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Failed => "failed",
            Self::Running => "running",
            Self::Stopped => "stopped",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => words::SERVICES_ALL,
            Self::Failed => words::SERVICE_FAILED,
            Self::Running => words::SERVICE_RUNNING,
            Self::Stopped => words::SERVICE_STOPPED,
        }
    }

    fn holds(self, row: &units::Row) -> bool {
        self == Self::All || self == of(row)
    }
}

/// A unit's state, as the list sorts and shows it.
fn of(row: &units::Row) -> Show {
    match row.active.as_str() {
        "failed" => Show::Failed,
        "active" => Show::Running,
        _ => Show::Stopped,
    }
}

/// The tab's address for one choice; the list keeps its search, sort and
/// page size on top of it.
pub fn base(show: Show) -> String {
    match show {
        Show::All => [MACHINES, "?tab=services"].concat(),
        _ => [MACHINES, "?tab=services&show=", show.key()].concat(),
    }
}

/// The tab: a choice row with counts, search, then one sortable table.
pub fn services_tab(
    found: &[(Machine, Vec<units::Row>)],
    live: &Freshness,
    show: Show,
    view: &list::View,
    now: i64,
) -> Markup {
    let needle = view.search.to_lowercase();
    let searched: Vec<(&Machine, &units::Row)> = found
        .iter()
        .flat_map(|(machine, rows)| rows.iter().map(move |row| (machine, row)))
        .filter(|(machine, row)| {
            needle.is_empty()
                || row.name.to_lowercase().contains(&needle)
                || row.description.to_lowercase().contains(&needle)
                || machine.name.to_lowercase().contains(&needle)
        })
        .collect();
    let mut rows: Vec<(&Machine, &units::Row)> = searched
        .iter()
        .copied()
        .filter(|(_, row)| show.holds(row))
        .collect();
    let rank = |row: &units::Row| match of(row) {
        Show::Failed => 0,
        Show::Stopped => 1,
        _ => 2,
    };
    rows.sort_by(|(a_host, a), (b_host, b)| {
        let own = (rank(a), a.name.to_lowercase(), a_host.name.to_lowercase()).cmp(&(
            rank(b),
            b.name.to_lowercase(),
            b_host.name.to_lowercase(),
        ));
        match &view.sort {
            Some((key, up)) => {
                let by = match key.as_str() {
                    "host" => a_host.name.to_lowercase().cmp(&b_host.name.to_lowercase()),
                    "status" => rank(a).cmp(&rank(b)),
                    "since" => b.since.cmp(&a.since),
                    _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                };
                (if *up { by } else { by.reverse() }).then(own)
            }
            None => own,
        }
    });
    let choices: Vec<Choice<'_>> = Show::ALL
        .into_iter()
        .map(|choice| Choice {
            href: list::View {
                base: base(choice),
                ..view.clone()
            }
            .page_link(1),
            label: choice.label(),
            count: Some(searched.iter().filter(|(_, row)| choice.holds(row)).count()),
            chosen: choice == show,
        })
        .collect();
    let mut keep = vec![("tab", "services".to_string())];
    if show != Show::All {
        keep.push(("show", show.key().to_string()));
    }
    let any = found.iter().any(|(_, rows)| !rows.is_empty());
    let allowed = found
        .iter()
        .any(|(machine, _)| machine.allowed.iter().any(|word| word == "units"));
    let paging = list::Page::of(rows.len(), view);
    html! {
        @if !any {
            (chips::empty(words::SERVICE_COUNT_NONE, words::SERVICES_EMPTY_HOW))
            @if !allowed { (chips::needs_ghostship(Needs::Allow("units"))) }
        } @else {
            (list::bar(view, &list::Bar {
                choices: Some((words::FILTER_SHOW, choices)),
                search: Some(list::Search { label: words::SERVICES_SEARCH, keep }),
                columns: Vec::new(),
                own_columns: &[],
                actions: html! {},
            }))
            @if rows.is_empty() {
                p { (words::SERVICES_NONE_MATCH) }
            } @else {
                div.table-wrap {
                    table.machine-table.services-table {
                        thead {
                            tr {
                                (list::sort_head(view, "name", words::COL_SERVICE))
                                (list::sort_head(view, "host", words::COL_NAME))
                                (list::sort_head(view, "status", words::COL_STATUS))
                                (list::sort_head(view, "since", words::COL_SINCE))
                            }
                        }
                        tbody {
                            @for (machine, row) in paging.rows(&rows) {
                                @let (state, word) = match of(row) {
                                    Show::Failed => (State::Problem, words::SERVICE_FAILED),
                                    Show::Running => (State::Good, words::SERVICE_RUNNING),
                                    _ => (State::Unknown, words::SERVICE_STOPPED),
                                };
                                tr {
                                    th scope="row" {
                                        bdi { (row.name) }
                                        @if !row.description.is_empty() { br; small.muted { (row.description) } }
                                    }
                                    td { a href=(tab_address(&machine.id, Tab::Services)) { bdi { (machine.name) } } (offline_note(machine, live, now)) }
                                    td { (chips::state(state, word)) }
                                    td { (words::ago_words(now - row.since)) }
                                }
                            }
                        }
                    }
                }
                (list::pager(view, &paging))
            }
        }
    }
}

/// How current each host's rows are: a host that is connected with a
/// reading inside the live window is current; the rest say when theirs are
/// from, so old numbers never pass as now.
#[derive(Debug, Default)]
pub struct Freshness {
    /// Connected hosts, by id, with their newest reading's time (if any).
    pub connected: HashMap<String, Option<i64>>,
    /// A reading older than this many seconds is not live.
    pub live_within: i64,
}

impl Freshness {
    fn current(&self, machine: &str, now: i64) -> bool {
        matches!(self.connected.get(machine), Some(Some(at)) if now - at <= self.live_within)
    }
}

/// Under a host's name, when its rows are not current: "As of 2 hours ago,
/// host offline", or "As of 5 minutes ago, no new readings" for a host that
/// is connected but quiet.
pub fn offline_note(machine: &Machine, fresh: &Freshness, now: i64) -> Markup {
    let ago = |at: i64| words::ago_words(now - at);
    let said = match fresh.connected.get(&machine.id) {
        _ if fresh.current(&machine.id, now) => None,
        Some(reading) => Some(words::as_of_quiet(reading.map(ago))),
        None => Some(words::as_of_offline(machine.last_seen.map(ago))),
    };
    html! {
        @if let Some(said) = said {
            br;
            small.muted.as-of { (said) }
        }
    }
}
