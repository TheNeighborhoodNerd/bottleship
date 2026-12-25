//! Hosts > Disks and pools: every host's disk space and storage pools in
//! one list, fullest first, each coloured by its host's disk limit. What
//! an offline host last said is marked as such, never shown as now.

use maud::{Markup, html};

use crate::machines::limits::Limits;
use crate::machines::{Machine, Reading, words};
use crate::web::pages::common::MACHINES;
use crate::web::pages::machines_services::{Freshness, offline_note};
use crate::web::pages::machines_tabs::{Tab, tab_address};
use crate::web::pieces::chips::{self, Level, Needs, State, level_of};
use crate::web::pieces::list;
use crate::web::pieces::tabs::Choice;

/// Which rows the list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    All,
    Disks,
    Pools,
    Over,
}

impl Show {
    pub const ALL: [Self; 4] = [Self::All, Self::Disks, Self::Pools, Self::Over];

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|show| show.key() == key)
            .unwrap_or(Self::All)
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Disks => "disks",
            Self::Pools => "pools",
            Self::Over => "over",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => words::DISKS_ALL,
            Self::Disks => words::DISKS_ONLY,
            Self::Pools => words::POOLS_ONLY,
            Self::Over => words::DISKS_OVER,
        }
    }

    fn holds(self, row: &Row<'_>) -> bool {
        match self {
            Self::All => true,
            Self::Disks => row.pool.is_none(),
            Self::Pools => row.pool.is_some(),
            Self::Over => row.level.is_some(),
        }
    }
}

/// The tab's address for one choice.
pub fn base(show: Show) -> String {
    match show {
        Show::All => [MACHINES, "?tab=disks"].concat(),
        _ => [MACHINES, "?tab=disks&show=", show.key()].concat(),
    }
}

/// One disk or pool of one host.
struct Row<'a> {
    machine: &'a Machine,
    name: &'a str,
    /// The pool, when the row is one (kind, health, errors).
    pool: Option<&'a ghostship_proto::Pool>,
    used: u64,
    total: u64,
    share: Option<f64>,
    level: Option<Level>,
}

fn rows<'a>(found: &'a [(Machine, Option<Reading>, Limits)]) -> Vec<Row<'a>> {
    let mut rows = Vec::new();
    for (machine, reading, limits) in found {
        let Some(reading) = reading else { continue };
        let share = |used: u64, total: u64| {
            (total > 0 && used > 0).then(|| used as f64 / total as f64 * 100.0)
        };
        let level = |share: Option<f64>| {
            share.and_then(|share| level_of(share, limits.disk.warning, limits.disk.critical))
        };
        for disk in reading.disks.iter().filter(|disk| disk.total > 0) {
            let part = share(disk.used, disk.total);
            rows.push(Row {
                machine,
                name: &disk.name,
                pool: None,
                used: disk.used,
                total: disk.total,
                share: part,
                level: level(part),
            });
        }
        for pool in &reading.pools {
            let part = share(pool.used, pool.total);
            rows.push(Row {
                machine,
                name: &pool.name,
                pool: Some(pool),
                used: pool.used,
                total: pool.total,
                share: part,
                level: level(part),
            });
        }
    }
    rows
}

/// A pool's health as a chip: online is good, degraded a warning, the rest
/// (faulted, unavailable, removed) a problem; errors counted make it a warning.
fn health(pool: &ghostship_proto::Pool) -> Markup {
    let state = match pool.health.trim().to_lowercase().as_str() {
        "online" if pool.errors == 0 => State::Good,
        "online" | "degraded" => State::Warning,
        _ => State::Problem,
    };
    chips::state(state, &words::pool_health(&pool.health))
}

fn size(bytes: u64) -> String {
    words::size(i64::try_from(bytes).unwrap_or(i64::MAX))
}

/// The tab: a choice row with counts, search, then one sortable table.
pub fn disks_tab(
    found: &[(Machine, Option<Reading>, Limits)],
    live: &Freshness,
    show: Show,
    view: &list::View,
    now: i64,
) -> Markup {
    let needle = view.search.to_lowercase();
    let searched: Vec<Row<'_>> = rows(found)
        .into_iter()
        .filter(|row| {
            needle.is_empty()
                || row.name.to_lowercase().contains(&needle)
                || row.machine.name.to_lowercase().contains(&needle)
        })
        .collect();
    let counts: Vec<usize> = Show::ALL
        .into_iter()
        .map(|choice| searched.iter().filter(|row| choice.holds(row)).count())
        .collect();
    let mut shown: Vec<Row<'_>> = searched.into_iter().filter(|row| show.holds(row)).collect();
    let fullest = |a: &Row<'_>, b: &Row<'_>| {
        b.share
            .unwrap_or(-1.0)
            .total_cmp(&a.share.unwrap_or(-1.0))
            .then_with(|| {
                a.machine
                    .name
                    .to_lowercase()
                    .cmp(&b.machine.name.to_lowercase())
            })
            .then_with(|| a.name.cmp(b.name))
    };
    shown.sort_by(|a, b| match &view.sort {
        Some((key, up)) => {
            let by = match key.as_str() {
                "host" => a
                    .machine
                    .name
                    .to_lowercase()
                    .cmp(&b.machine.name.to_lowercase()),
                "size" => a.total.cmp(&b.total),
                "free" => a
                    .total
                    .saturating_sub(a.used)
                    .cmp(&b.total.saturating_sub(b.used)),
                "used" => a.share.unwrap_or(-1.0).total_cmp(&b.share.unwrap_or(-1.0)),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            (if *up { by } else { by.reverse() }).then_with(|| fullest(a, b))
        }
        None => fullest(a, b),
    });
    let choices: Vec<Choice<'_>> = Show::ALL
        .into_iter()
        .zip(counts)
        .map(|(choice, count)| Choice {
            href: list::View {
                base: base(choice),
                ..view.clone()
            }
            .page_link(1),
            label: choice.label(),
            count: Some(count),
            chosen: choice == show,
        })
        .collect();
    let mut keep = vec![("tab", "disks".to_string())];
    if show != Show::All {
        keep.push(("show", show.key().to_string()));
    }
    let any = !rows(found).is_empty();
    let allowed = found
        .iter()
        .any(|(machine, ..)| machine.allowed.iter().any(|word| word == "disks"));
    let paging = list::Page::of(shown.len(), view);
    html! {
        @if !any {
            (chips::empty(words::DISKS_NONE, words::DISKS_EMPTY_HOW))
            @if !allowed { (chips::needs_ghostship(Needs::Allow("disks"))) }
        } @else {
            (list::bar(view, &list::Bar {
                choices: Some((words::FILTER_SHOW, choices)),
                search: Some(list::Search { label: words::DISKS_SEARCH, keep }),
                columns: Vec::new(),
                own_columns: &[],
                actions: html! {},
            }))
            @if shown.is_empty() {
                p { (words::DISKS_NONE_MATCH) }
            } @else {
                div.table-wrap {
                    table.machine-table.disks-table {
                        thead {
                            tr {
                                (list::sort_head(view, "name", words::COL_DISK_OR_POOL))
                                (list::sort_head(view, "host", words::COL_NAME))
                                th scope="col" { (words::COL_KIND) }
                                (list::sort_head(view, "used", words::COL_USED))
                                (list::sort_head(view, "size", words::COL_SIZE))
                                (list::sort_head(view, "free", words::COL_FREE))
                                th scope="col" { (words::COL_HEALTH) }
                            }
                        }
                        tbody {
                            @for row in paging.rows(&shown) {
                                tr {
                                    th scope="row" { bdi { (row.name) } }
                                    td { a href=(tab_address(&row.machine.id, Tab::Drives)) { bdi { (row.machine.name) } } (offline_note(row.machine, live, now)) }
                                    td { @if let Some(pool) = row.pool { (words::pool_kind_label(&pool.kind)) } @else { (words::DISK_KIND) } }
                                    td {
                                        @if let Some(share) = row.share {
                                            (chips::bar(share, &words::percent(share), row.level))
                                        } @else {
                                            span.muted { (words::NOT_KNOWN_DASH) }
                                        }
                                    }
                                    td { (size(row.total)) }
                                    td { @if row.used > 0 { (size(row.total.saturating_sub(row.used))) } @else { span.muted { (words::NOT_KNOWN_DASH) } } }
                                    td { @if let Some(pool) = row.pool { (health(pool)) } @else { span.muted { (words::NOT_KNOWN_DASH) } } }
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
