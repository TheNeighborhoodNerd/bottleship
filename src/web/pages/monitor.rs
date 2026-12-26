//! The uptime monitor (2026-11-25: the settings were on the
//! same page as the monitor, and nothing showed that it worked): what
//! is up and down, when each address was last asked and what it answered,
//! and a button to check everything now. Admins only, like Settings →
//! Uptime, where checks are added and changed; this page changes nothing
//! but runs a round of checks.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::uptime::{self, Beat, Monitor};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_MONITOR, ADMIN_MONITOR_ALERTS, ADMIN_MONITOR_BULK,
    ADMIN_MONITOR_CHECK, ADMIN_MONITOR_DELETE, ADMIN_MONITOR_GROUP, ADMIN_MONITOR_GROUPS,
    ADMIN_MONITOR_ITEM, ADMIN_MONITOR_ORGANISE, ADMIN_MONITOR_PAUSE, ADMIN_MONITOR_RESTORE,
    ADMIN_UPTIME, ADMIN_UPTIME_CHECK, ADMIN_UPTIME_NEW, STATUS, answer, redirect, server_error,
};
use crate::web::pages::monitor_board;
use crate::web::pages::pulse;
use crate::web::pages::uptime_actions::Own;
use crate::web::pages::uptime_pages::{light, percent_of, strip};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, secondary_button, submit_button};
use crate::web::{Context, Posted, now};

/// The fewest seconds between two rounds started by hand, so the button
/// can't be used to make Bottleship hammer the apps it checks.
pub const CHECK_NOW_GAP: i64 = 15;

/// When the last round started by hand ended.
static LAST_BY_HAND: AtomicI64 = AtomicI64::new(0);
/// Whether a round started by hand is still running.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Whether a round started with the button is still running.
pub fn round_running() -> bool {
    RUNNING.load(Ordering::Acquire)
}

/// What the page shows about one monitor beyond [`Monitor`].
struct Seen<'a> {
    /// Its last checks, oldest first (the heartbeat bar).
    beats: &'a [Beat],
    /// Its usual answer time over the last day, once there are enough answers.
    usual: Option<i64>,
}

/// Which monitors the list shows (Uptime Kuma's status filter; K§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Showing {
    All,
    Up,
    Down,
    Paused,
}

impl Showing {
    fn parse(word: &str) -> Self {
        match word {
            "up" => Self::Up,
            "down" => Self::Down,
            "paused" => Self::Paused,
            _ => Self::All,
        }
    }
    fn word(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Up => "up",
            Self::Down => "down",
            Self::Paused => "paused",
        }
    }
    fn text(self) -> Text {
        match self {
            Self::All => Text::MonitorAllFilter,
            Self::Up => Text::MonitorUpCount,
            Self::Down => Text::MonitorDownCount,
            Self::Paused => Text::MonitorPausedFilter,
        }
    }
    fn keeps(self, monitor: &Monitor) -> bool {
        match self {
            Self::All => true,
            Self::Up => monitor.up == Some(true),
            Self::Down => monitor.up == Some(false),
            Self::Paused => monitor.skip,
        }
    }
}

/// The response chart's stretches (a check's own page): the last hour, 3,
/// 6 and 24 hours, and the week the checks are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Range {
    Hour,
    Hours3,
    Hours6,
    Day,
    Week,
}

impl Range {
    const ALL: [Range; 5] = [
        Range::Hour,
        Range::Hours3,
        Range::Hours6,
        Range::Day,
        Range::Week,
    ];

    fn parse(word: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|range| range.key() == word)
            .unwrap_or(Range::Hour)
    }
    fn key(self) -> &'static str {
        match self {
            Range::Hour => "1h",
            Range::Hours3 => "3h",
            Range::Hours6 => "6h",
            Range::Day => "24h",
            Range::Week => "7d",
        }
    }
    fn seconds(self) -> i64 {
        match self {
            Range::Hour => 3600,
            Range::Hours3 => 3 * 3600,
            Range::Hours6 => 6 * 3600,
            Range::Day => 24 * 3600,
            Range::Week => uptime::KEEP_CHECKS_DAYS * 24 * 3600,
        }
    }
    fn text(self) -> Text {
        match self {
            Range::Hour => Text::MonitorRangeHour,
            Range::Hours3 => Text::MonitorRange3Hours,
            Range::Hours6 => Text::MonitorRange6Hours,
            Range::Day => Text::MonitorRangeDay,
            Range::Week => Text::MonitorRangeWeek,
        }
    }
}

/// The response chart, drawn by the shared chart piece, with its range
/// choice. `base` is the check's address on this page (filters kept); the
/// range is added to it. The one place the chart is made, so it can change
/// over in one go.
fn response_chart(ui: &Ui, points: Vec<(i64, f64)>, range: Range, at: i64, base: &str) -> Markup {
    use crate::web::pieces::chart::{Chart, Series, Top, Unit, card};
    use crate::web::pieces::tabs::{Choice, choice};
    let title = ui.t(Text::MonitorResponseHeading);
    let subtitle = ui.t(Text::MonitorResponseSubtitle);
    let line = ui.t(Text::MonitorResponseLine);
    let words: Vec<_> = Range::ALL.iter().map(|range| ui.t(range.text())).collect();
    html! {
        (choice(&ui.t(Text::MonitorRangeLabel), &Range::ALL.iter().zip(&words).map(|(each, words)| Choice {
            href: [base, "&range=", each.key()].concat(),
            label: words,
            count: None,
            chosen: *each == range,
        }).collect::<Vec<_>>()))
        (card(&Chart {
            title: &title,
            subtitle: &subtitle,
            unit: Unit::Millis,
            series: vec![Series { label: &line, points }],
            from: at - range.seconds(),
            to: at,
            top: Top::AtLeast(100.0),
            low: false,
        }))
        script src=(crate::web::assets::CHART_SCRIPT_PATH) defer {}
    }
}

/// A monitor's light: up, down, not checked, or pending (missed, being
/// tried again, not down yet; U2).
fn state_light(ui: &Ui, monitor: &Monitor) -> Markup {
    if monitor.maintenance {
        crate::web::pages::uptime_pages::monitor_light(ui, monitor)
    } else if monitor.skip {
        html! { span.status-light.status-unknown { (ui.t(Showing::Paused.text())) } }
    } else if monitor.pending {
        html! { span.status-light.status-pending { (ui.t(Text::MonitorPending)) } }
    } else {
        light(ui, monitor.up)
    }
}

/// "20 seconds ago", or "just now" under a second.
pub(crate) fn ago(ui: &Ui, now: i64, at: i64) -> Markup {
    let moment = Moment::in_zone(at, &ui.time_zone);
    let words = if now - at < 1 {
        ui.t(Text::MonitorJustNow).into_owned()
    } else {
        ui.t_with(Text::MonitorAgo, &uptime::duration_words(now - at))
    };
    html! { time datetime=(moment.machine) title=(moment.shown) { (words) } }
}

/// The tabs across the top of every Status page (the shared tab strip).
/// `current` is the address of the tab being shown; `out` are links that
/// leave Status for the subject's own page (a host's limits), as (address,
/// words).
pub fn status_tabs(ui: &Ui, current: &str, out: &[(String, String)]) -> Markup {
    use crate::web::pieces::tabs::{Out, Strip, Tab, strip};
    let label = ui.t(Text::StatusTabsLabel);
    let elsewhere = ui.t(Text::StatusTabsElsewhere);
    let all = [
        (ADMIN_MONITOR, ui.t(Text::StatusTabUptime)),
        (
            crate::web::pages::common::ADMIN_STATUS_HEARTBEATS,
            ui.t(Text::StatusTabHeartbeats),
        ),
        (
            crate::web::pages::common::ADMIN_STATUS_GRAPHS,
            ui.t(Text::StatusTabGraphs),
        ),
        (
            crate::web::pages::common::ADMIN_UPTIME_STATUS,
            ui.t(Text::StatusTabStatusPage),
        ),
    ];
    strip(&Strip {
        label: &label,
        tabs: all
            .iter()
            .map(|(href, words)| Tab {
                href: (*href).to_owned(),
                label: words,
                count: None,
                current: *href == current,
            })
            .collect(),
        out: out
            .iter()
            .map(|(href, words)| Out {
                href: href.clone(),
                label: words,
                count: None,
                title: words,
            })
            .collect(),
        out_label: &elsewhere,
        live: None,
    })
}

/// The links out of Status for a page filtered to one host: its limits,
/// and its containers when the filter is a container.
fn host_links(
    ui: &Ui,
    machine: Option<&crate::machines::Machine>,
    container: bool,
) -> Vec<(String, String)> {
    let Some(machine) = machine else {
        return Vec::new();
    };
    let mut links = vec![(
        crate::web::pages::admin_machines::panel_address(
            crate::web::pages::common::MACHINES_ONE,
            &machine.id,
            false,
            None,
        ),
        ui.t(Text::StatusScopeLimits).into_owned(),
    )];
    if container {
        links.push((
            [
                crate::web::pages::common::CONTAINERS,
                "?host=",
                &crate::web::form::percent_encode(&machine.id),
            ]
            .concat(),
            ui.t(Text::StatusScopeContainers).into_owned(),
        ));
    }
    links
}

/// `GET /admin/monitor`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let may_change = crate::web::pages::uptime_actions::may_change(&context);
    let status_page_on = context
        .state
        .db
        .read(crate::web::pages::uptime_pages::status_page_on)
        .await
        .unwrap_or(false);
    let message = match context.query.get("notice") {
        Some("checking") => Some((NoticeKind::Done, Text::MonitorCheckingNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::MonitorDeletedNotice)),
        Some("deleted-kept") => Some((NoticeKind::Done, Text::MonitorDeletedKeptNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::MonitorGoneNotice)),
        Some("restored") => Some((NoticeKind::Done, Text::MonitorRestoredNotice)),
        Some("label-deleted") => Some((NoticeKind::Done, Text::MonitorLabelDeletedNotice)),
        Some("wait") => Some((NoticeKind::Important, Text::MonitorWaitNotice)),
        Some("bulk-none") => Some((NoticeKind::Important, Text::MonitorBulkNoneNotice)),
        Some("bulk-many") => Some((NoticeKind::Important, Text::MonitorBulkTooManyNotice)),
        Some("moved") => Some((NoticeKind::Done, Text::MonitorMovedNotice)),
        Some("move-none") => Some((NoticeKind::Important, Text::MonitorMoveNoneNotice)),
        Some("group-saved") => Some((NoticeKind::Done, Text::MonitorGroupSavedNotice)),
        Some("group-refused") if context.query.get("address").is_none() => {
            Some((NoticeKind::Important, Text::MonitorGroupRefusedNotice))
        }
        Some("bulk-paused") => Some((NoticeKind::Done, Text::MonitorBulkPausedNotice)),
        Some("bulk-resumed") => Some((NoticeKind::Done, Text::MonitorBulkResumedNotice)),
        Some("bulk-deleted") => {
            let count = |word| {
                context
                    .query
                    .get(word)
                    .and_then(|number| number.parse::<usize>().ok())
                    .unwrap_or(0)
            };
            Some((
                NoticeKind::Done,
                Text::MonitorBulkDeletedNotice {
                    gone: count("gone"),
                    kept: count("kept"),
                    missing: count("missing"),
                },
            ))
        }
        _ => None,
    };
    let at = now();
    // `?host=<machine id>` and `&container=<name>`: only the checks on one
    // host or one of its containers (the host and container pages link here).
    let host_id = context
        .query
        .get("host")
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let container_name = context
        .query
        .get("container")
        .filter(|name| !name.is_empty() && host_id.is_some())
        .map(str::to_owned);
    let wanted_host = host_id.clone();
    let found = context
        .state
        .db
        .read(move |db| {
            let host = match &wanted_host {
                Some(id) => crate::machines::get(db, id)?
                    .map(|machine| {
                        Ok::<_, rusqlite::Error>((uptime::on_host::own_addresses(db, id)?, machine))
                    })
                    .transpose()?,
                None => None,
            };
            Ok((
                host,
                uptime::monitors(db, at)?,
                uptime::last_checks(db)?,
                uptime::heartbeats::list(db)?,
                uptime::recent_beats(db)?,
                uptime::pulse::usual_times(db, at)?,
                uptime::groups::groups(db)?,
                uptime::groups::tags(db)?,
                uptime::groups::memberships(db)?,
                uptime::removed::list(db)?,
            ))
        })
        .await;
    let (host, mut monitors, last, mut beats, recent, usual, groups, tags, members, removed) =
        match found {
            Ok(found) => found,
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        };
    // A host that isn't there (removed since the link was made) is not found;
    // so is a container it doesn't have.
    if host_id.is_some() && host.is_none() {
        return crate::web::pages::not_found::missing(&context).await;
    }
    if let (Some((_, machine)), Some(name)) = (&host, &container_name)
        && !machine
            .containers
            .iter()
            .any(|container| &container.name == name)
    {
        return crate::web::pages::not_found::missing(&context).await;
    }
    // Counted before a host's filter: deleting a group moves them all.
    let mut direct = std::collections::HashMap::new();
    for monitor in &monitors {
        if let Some(group) = members
            .get(&monitor.address)
            .and_then(|member| member.group)
        {
            *direct.entry(group).or_insert(0) += 1;
        }
    }
    if let Some((own, machine)) = &host {
        let names = uptime::on_host::HostNames::new(
            &machine.hostname,
            &machine.reach,
            own,
            &machine.containers,
        );
        monitors.retain(|monitor| match &container_name {
            Some(name) => names.has_in(&monitor.address, name),
            None => names.has(&monitor.address),
        });
        // Heartbeats are asked by jobs, not found at an address: not a host's.
        beats.clear();
    }
    // What every link on the page keeps, so the filter stays on.
    let scope = match (&host_id, &container_name) {
        (Some(id), Some(name)) => [
            "&host=",
            &crate::web::form::percent_encode(id),
            "&container=",
            &crate::web::form::percent_encode(name),
        ]
        .concat(),
        (Some(id), None) => ["&host=", &crate::web::form::percent_encode(id)].concat(),
        _ => String::new(),
    };
    let seen = |monitor: &Monitor| Seen {
        beats: recent
            .iter()
            .find(|(address, _)| *address == monitor.address)
            .map_or(&[][..], |(_, beats)| beats.as_slice()),
        usual: usual.get(&monitor.address).copied(),
    };
    // Down first, paused last, then by name (K§7.2).
    monitors.sort_by_key(|m| (m.skip, m.up != Some(false), m.name.to_lowercase()));
    let selected = context.query.get("address").filter(|a| !a.is_empty());
    let opened = match selected {
        Some(address) => match pane(&context, address, at, &scope).await {
            Ok(Some(markup)) => Some(markup),
            Ok(None) => return crate::web::pages::not_found::missing(&context).await,
            Err(response) => return *response,
        },
        None => None,
    };
    let showing = Showing::parse(context.query.get("show").unwrap_or("all"));
    let wanted = context.query.get("q").unwrap_or("").trim().to_lowercase();
    let tag_filter: Option<i64> = context
        .query
        .get("tag")
        .and_then(|word| word.parse().ok())
        .filter(|id| tags.iter().any(|tag| tag.id == *id));
    let no_labels = uptime::groups::Membership::default();
    let labels = |monitor: &Monitor| members.get(&monitor.address).unwrap_or(&no_labels);
    // What opening a check or changing a filter keeps.
    let mut tail = format!("&show={}{scope}", showing.word());
    if !wanted.is_empty() {
        tail.push_str(&["&q=", &crate::web::form::percent_encode(&wanted)].concat());
    }
    if let Some(id) = tag_filter {
        tail.push_str(&format!("&tag={id}"));
    }
    let matched: Vec<&Monitor> = monitors
        .iter()
        .filter(|m| showing.keeps(m))
        .filter(|m| tag_filter.is_none_or(|id| labels(m).tags.contains(&id)))
        .filter(|m| {
            wanted.is_empty()
                || m.name.to_lowercase().contains(&wanted)
                || m.address.to_lowercase().contains(&wanted)
        })
        .collect();
    // The shared list's place (search, page, rows a page); its other
    // choices ride along in the base address.
    let boarded = !groups.is_empty();
    let asked = crate::web::pieces::list::View::read_usually(
        &[
            ADMIN_MONITOR,
            "?show=",
            showing.word(),
            &tag_filter
                .map(|id| format!("&tag={id}"))
                .unwrap_or_default(),
            &scope,
        ]
        .concat(),
        if boarded {
            monitor_board::PAGE
        } else {
            crate::web::pieces::list::DEFAULT_SIZE
        },
        |key| context.query.get(key).map(str::to_string),
    );
    // No "All" here: hundreds of heartbeat lines took many seconds to open
    // (2026-12-25). To be looked at again when they are drawn anew.
    let all_held = asked.size == crate::web::pieces::list::ALL;
    let view = asked.without_all(monitor_board::PAGE);
    let round = last.iter().map(|(_, at)| *at).max();
    let up = monitors.iter().filter(|m| m.up == Some(true)).count();
    let down = monitors.iter().filter(|m| m.up == Some(false)).count();
    // Paused checks are said as such, as the filter below counts them.
    let paused = monitors.iter().filter(|m| m.skip).count();
    let unknown = monitors
        .iter()
        .filter(|m| m.up.is_none() && !m.skip)
        .count();
    let pending = monitors.iter().filter(|m| m.pending).count();
    let late = beats.iter().filter(|beat| beat.late).count();
    let ui = Ui::current();
    let narrowed =
        showing != Showing::All || tag_filter.is_some() || !wanted.is_empty() || host.is_some();
    let line = |monitor: &Monitor| {
        monitor_row(
            &ui,
            at,
            monitor,
            &seen(monitor),
            selected,
            &tail,
            &chips(&tags, labels(monitor)),
        )
    };
    let group_of = |monitor: &Monitor| labels(monitor).group;
    let board = monitor_board::Board {
        groups: &groups,
        all: &monitors,
        direct: &direct,
        shown: &matched,
        group_of: &group_of,
        row: &line,
        narrowed,
        may_change,
    };
    // The board pages by whole panels; with no groups, the list by checks.
    let panels = if boarded { board.panels() } else { Vec::new() };
    let counts: Vec<usize> = panels.iter().map(|(_, checks)| *checks).collect();
    let panel_pages = monitor_board::pages(&counts, view.size);
    let paging = if boarded {
        crate::web::pieces::list::Page {
            page: view.page.min(panel_pages.len()),
            pages: panel_pages.len(),
            total: matched.len(),
            size: view.size,
        }
    } else {
        crate::web::pieces::list::Page::of(matched.len(), &view)
    };
    let on_page = panel_pages
        .get(paging.page.saturating_sub(1))
        .cloned()
        .unwrap_or_default();
    let before: usize = counts.iter().take(on_page.start).sum();
    let held: usize = counts
        .get(on_page.clone())
        .map_or(0, |counts| counts.iter().sum());
    let listed: &[&Monitor] = if boarded { &[] } else { paging.rows(&matched) };
    let nothing = if boarded {
        panels.is_empty()
    } else {
        listed.is_empty()
    };
    // The state filters with how many each holds (the shared choice).
    let choice_words: Vec<(Showing, std::borrow::Cow<'static, str>, usize)> =
        [Showing::All, Showing::Up, Showing::Down, Showing::Paused]
            .into_iter()
            .map(|choice| {
                let count = monitors.iter().filter(|m| choice.keeps(m)).count();
                (choice, ui.t(choice.text()), count)
            })
            .collect();
    // What the search keeps of the page's other choices.
    let mut keep = vec![("show", showing.word().to_string())];
    if let Some(id) = tag_filter {
        keep.push(("tag", id.to_string()));
    }
    if let Some(id) = &host_id {
        keep.push(("host", id.clone()));
    }
    if let Some(name) = &container_name {
        keep.push(("container", name.clone()));
    }
    // Everything over the last hour, one line: checks that are paused are left out.
    let everything = {
        let live: Vec<&[Beat]> = monitors
            .iter()
            .filter(|monitor| !monitor.skip)
            .map(|monitor| seen(monitor).beats)
            .collect();
        uptime::pulse::overall(&live, at, 60)
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::MonitorTitle), crate::web::ui::PageHead::lead(ui.t(Text::MonitorIntro))))
        (status_tabs(&ui, ADMIN_MONITOR, &host_links(&ui, host.as_ref().map(|(_, machine)| machine), container_name.is_some())))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if !may_change && !monitors.is_empty() {
            (crate::web::ui::two_factor_gate(&ui, Text::MonitorNeedsTwoStep))
        }
        @if let Some((_, machine)) = &host {
            p.status-scope {
                @match &container_name {
                    Some(name) => (ui.t_with(Text::StatusScopeContainer, name)),
                    None => (ui.t_with(Text::StatusScopeHost, &machine.name)),
                }
                (' ') (ui.t(Text::StatusScopeLocalhost))
                (' ') ("·") (' ')
                a href=(ADMIN_MONITOR) { (ui.t(Text::StatusScopeAll)) }
            }
            @if monitors.is_empty() {
                p { (ui.t(Text::StatusScopeNone)) }
            }
        }
        // S6: a change of state is said here once, politely (monitor.js).
        p.visually-hidden #monitor-said aria-live="polite" {}
        // The words monitor.js needs, already in the person's language.
        div.monitor-split.has-selection[opened.is_some()]
            data-close=(ui.t(Text::MonitorCloseOpened))
            data-own-page=(ui.t(Text::MonitorOwnPage))
            data-said-down=(ui.t(Text::MonitorSaidDown))
            data-said-up=(ui.t(Text::MonitorSaidUp))
            data-said-open=(ui.t(Text::MonitorSaidOpened))
            data-may-change[may_change && boarded]
            data-bulk=(ADMIN_MONITOR_BULK)
            data-groups=(ADMIN_MONITOR_GROUPS) {
            @if !monitors.is_empty() {
                div.monitor-side {
            div.monitor-tools {
                @let filters_label = ui.t(Text::MonitorFiltersLabel);
                @let search_label = ui.t(Text::MonitorSearchLabel);
                (crate::web::pieces::list::bar(&view, &crate::web::pieces::list::Bar {
                    choices: Some((&filters_label, choice_words.iter().map(|(choice, words, count)| crate::web::pieces::tabs::Choice {
                        href: [ADMIN_MONITOR, "?show=", choice.word(), if wanted.is_empty() { "" } else { "&q=" }, &crate::web::form::percent_encode(&wanted), &tag_filter.map(|id| format!("&tag={id}")).unwrap_or_default(), &scope].concat(),
                        label: words,
                        count: Some(*count),
                        chosen: *choice == showing,
                    }).collect())),
                    search: Some(crate::web::pieces::list::Search { label: &search_label, keep: keep.clone() }),
                    columns: Vec::new(),
                    own_columns: &[],
                    actions: html! {},
                }))
                @if may_change {
                    (new_group_form(&ui, &groups))
                }
                @if !tags.is_empty() {
                    nav.net-filters aria-label=(ui.t(Text::MonitorTagsLabel)) {
                        ul {
                            li {
                                a href=([ADMIN_MONITOR, "?show=", showing.word(), if wanted.is_empty() { "" } else { "&q=" }, &crate::web::form::percent_encode(&wanted), &scope].concat())
                                    aria-current=[tag_filter.is_none().then_some("page")] {
                                    (ui.t(Text::MonitorAllTags))
                                }
                            }
                            @for tag in &tags {
                                li {
                                    a href=([ADMIN_MONITOR, "?show=", showing.word(), if wanted.is_empty() { "" } else { "&q=" }, &crate::web::form::percent_encode(&wanted), "&tag=", &tag.id.to_string(), &scope].concat())
                                        class=(tag_class(tag))
                                        aria-current=[(tag_filter == Some(tag.id)).then_some("page")] {
                                        (tag.name)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            @if nothing {
                p { (ui.t(Text::MonitorNoMatch)) }
            }
            // Its boxes are in the rows below and name it: the panels have
            // forms of their own, and a form can't hold another.
            form.monitor-bulk id=(BULK_FORM) method="post" action=(ADMIN_MONITOR_BULK) {
                @if may_change && !nothing {
                    p.monitor-bulk-bar {
                        button.button.button-secondary type="submit" name="do" value="pause" { (ui.t(Text::MonitorBulkPause)) }
                        button.button.button-secondary type="submit" name="do" value="resume" { (ui.t(Text::MonitorBulkResume)) }
                        button.button.button-secondary type="submit" name="do" value="delete" { (ui.t(Text::MonitorBulkDelete)) }
                        @if boarded {
                            span.monitor-move {
                                label for="monitor-move-into" { (ui.t(Text::MonitorMoveTo)) }
                                select.text-input #monitor-move-into name="into" {
                                    option value="" { (ui.t(Text::MonitorMoveChoose)) }
                                    @for group in &groups {
                                        option value=(group.id) { (uptime::groups::path(&groups, group.id)) }
                                    }
                                    option value="none" { (ui.t(Text::MonitorGroupNone)) }
                                }
                                button.button.button-secondary type="submit" name="do" value="move" { (ui.t(Text::MonitorMove)) }
                            }
                        }
                    }
                }
            }
            @if boarded {
                (board.draw(&ui, panels.get(on_page.clone()).unwrap_or_default(), !narrowed))
            } @else {
                ul.monitor-rows {
                    @for monitor in listed {
                        (line(monitor))
                    }
                }
            }
            @if boarded {
                (crate::web::pieces::list::pager_without_all(&view, &paging, before + 1, before + held))
            } @else {
                (crate::web::pieces::list::pager_without_all(
                    &view,
                    &paging,
                    (paging.page - 1) * paging.size + 1,
                    (paging.page * paging.size).min(paging.total),
                ))
            }
            @if all_held && paging.pages > 1 {
                p.hint { (ui.t(Text::MonitorAllHeld)) }
            }
                }
            }
            div.monitor-pane.lit {
                @if let Some(opened) = &opened {
                    p.monitor-back { a href=(ADMIN_MONITOR) { (ui.t(Text::MonitorBackLink)) } }
                    (opened)
                } @else {
        div.monitor-summary {
            p.monitor-counts {
                span.monitor-count.count-up { strong { (up) } (' ') (ui.t(Text::MonitorUpCount)) }
                span.monitor-count.count-down[down > 0] { strong { (down) } (' ') (ui.t(Text::MonitorDownCount)) }
                @if paused > 0 {
                    span.monitor-count { strong { (paused) } (' ') (ui.t(Text::MonitorPausedCount)) }
                }
                @if unknown > 0 {
                    span.monitor-count title=(ui.t(Text::StatusUnknown)) { strong { (unknown) } (' ') (super::uptime_pages::not_checked(&ui)) }
                }
                @if pending > 0 {
                    span.monitor-count.count-pending { strong { (pending) } (' ') (ui.t(Text::MonitorPendingCount)) }
                }
                @if late > 0 {
                    span.monitor-count.count-down { strong { (late) } (' ') (ui.t(Text::MonitorLateCount)) }
                }
            }
            p.monitor-round {
                @match round {
                    Some(round) => {
                        (ui.t(Text::MonitorLastRound)) (' ') (ago(&ui, at, round)) ('.') (' ')
                        (ui.t(Text::MonitorEveryMinute))
                    }
                    None => (ui.t(Text::MonitorNoRoundYet)),
                }
            }
            form.monitor-check method="post" action=(ADMIN_MONITOR_CHECK) {
                (submit_button(&ui, Text::MonitorCheckNow))
            }
        }

                    @if !monitors.is_empty() {
                        (pulse::overall_strip(&ui, &everything))
                    }
                    // Groups are managed on the board; with no checks there
                    // is none, so they can still be deleted here.
                    @let bare = monitors.is_empty() && !groups.is_empty();
                    @if bare || !tags.is_empty() {
                        (crate::web::ui::section(&ui, "monitor-labels", if bare { Text::MonitorManageHeading } else { Text::MonitorTagsHeading }, None, html! {
                            ul.monitor-label-list {
                                @if bare {
                                    @for group in &groups {
                                        li {
                                            strong { (uptime::groups::path(&groups, group.id)) }
                                            form method="post" action=(ADMIN_MONITOR_ORGANISE) {
                                                (hidden_field("group", &group.id.to_string()))
                                                button.button.button-secondary type="submit" aria-label=(ui.t_with(Text::MonitorDeleteGroupNamed, &group.name)) { (ui.t(Text::MonitorDelete)) }
                                            }
                                        }
                                    }
                                }
                                @for tag in &tags {
                                    li {
                                        span class=(tag_class(tag)) { (tag.name) }
                                        form method="post" action=(ADMIN_MONITOR_ORGANISE) {
                                            (hidden_field("tag", &tag.id.to_string()))
                                            button.button.button-secondary type="submit" aria-label=(ui.t_with(Text::MonitorDeleteTagNamed, &tag.name)) { (ui.t(Text::MonitorDelete)) }
                                        }
                                    }
                                }
                            }
                        }))
                    }
        @if monitors.is_empty() && beats.is_empty() && host.is_none() {
            (crate::web::ui::empty_state(&ui, Text::UptimeNone, Text::UptimeNoneHow, Some(crate::web::pages::common::ADMIN_UPTIME_NEW)))
        }
                }
            }
        }
        @if host.is_none() && !removed.is_empty() {
            (crate::web::ui::section(&ui, "monitor-removed", Text::MonitorRemovedHeading, Some(html! { (ui.t(Text::MonitorRemovedIntro)) }), html! {
                ul.monitor-label-list {
                    @for check in &removed {
                        li {
                            strong { (check.name) }
                            code { (check.address) }
                            @if may_change {
                                form method="post" action=(ADMIN_MONITOR_RESTORE) {
                                    (hidden_field("address", &check.address))
                                    button.button.button-secondary type="submit" aria-label=(ui.t_with(Text::MonitorRestoreNamed, &check.name)) { (ui.t(Text::MonitorRestore)) }
                                }
                            }
                        }
                    }
                }
            }))
        }
        @if !beats.is_empty() {
            (crate::web::ui::section(&ui, "monitor-heartbeats", Text::MonitorHeartbeatsHeading, None, html! {
                ul.monitor-list {
                    @for beat in &beats {
                        li.monitor-card {
                            p.monitor-name {
                                (light(&ui, beat.last_ping_at.filter(|_| !beat.paused).map(|_| !beat.late)))
                                (' ') strong { (beat.name) }
                            }
                            p.monitor-seen {
                                @match beat.last_ping_at {
                                    Some(ping) => { (ui.t(Text::MonitorLastPing)) (' ') (ago(&ui, at, ping)) }
                                    None => (ui.t(Text::MonitorNoPingYet)),
                                }
                            }
                        }
                    }
                }
            }))
        }
        p.monitor-links {
            a href=(ADMIN_UPTIME) { (ui.t(Text::MonitorChangeLink)) }
            (' ') ("·") (' ')
            (crate::web::pages::uptime_maintenance::link(&ui))
            @if status_page_on {
                (' ') ("·") (' ')
                a href=(STATUS) { (ui.t(Text::MonitorStatusPageLink)) }
            }
        }
        script src=(crate::web::assets::MONITOR_SCRIPT_PATH) defer {}
    };
    page(&ui, Text::MonitorTitle, false, main)
}

/// The form the ticked checks are sent with (their boxes name it).
const BULK_FORM: &str = "monitor-bulk";

/// "New group", folded: its name and the group to put it inside.
fn new_group_form(ui: &Ui, groups: &[uptime::groups::Group]) -> Markup {
    html! {
        details.monitor-new-group {
            summary.button.button-secondary { (ui.t(Text::MonitorGroupNew)) }
            form method="post" action=(ADMIN_MONITOR_GROUPS) {
                (hidden_field("do", "add"))
                label.label for="new-group-name" { (ui.t(Text::MonitorGroupName)) }
                input.text-input #new-group-name type="text" name="name" maxlength=(uptime::groups::MOST_NAME_CHARS) required;
                @if !groups.is_empty() {
                    label.label for="new-group-inside" { (ui.t(Text::MonitorGroupInside)) }
                    select.text-input #new-group-inside name="inside" {
                        option value="" { (ui.t(Text::MonitorGroupTop)) }
                        @for group in groups {
                            option value=(group.id) { (uptime::groups::path(groups, group.id)) }
                        }
                    }
                }
                (submit_button(ui, Text::MonitorGroupAdd))
            }
        }
    }
}

/// The open check's group and tags: a group to pick, tags to tick, and a
/// new group or tag to make on the spot.
fn labels_form(
    ui: &Ui,
    address: &str,
    groups: &[uptime::groups::Group],
    tags: &[uptime::groups::Tag],
    labels: &uptime::groups::Membership,
) -> Markup {
    html! {
        details.monitor-labels {
            summary { (ui.t(Text::MonitorGroupLegend)) }
            form method="post" action=(ADMIN_MONITOR_GROUP) {
                (hidden_field("address", address))
                div.field {
                    label.label for="label-group" { (ui.t(Text::MonitorGroupWord)) }
                    select.text-input #label-group name="group" {
                        option value="" selected[labels.group.is_none()] { (ui.t(Text::MonitorGroupNone)) }
                        @for group in groups {
                            option value=(group.id) selected[labels.group == Some(group.id)] { (uptime::groups::path(groups, group.id)) }
                        }
                    }
                }
                @if !tags.is_empty() {
                    fieldset.field {
                        legend.label { (ui.t(Text::MonitorTagsWord)) }
                        div.choices {
                            @for tag in tags {
                                @let id = format!("label-tag-{}", tag.id);
                                div.choice {
                                    input type="checkbox" id=(id) name="tag" value=(tag.id) checked[labels.tags.contains(&tag.id)];
                                    label for=(id) { span class=(tag_class(tag)) { (tag.name) } }
                                }
                            }
                        }
                    }
                }
                div.field {
                    label.label for="label-new-group" { (ui.t(Text::MonitorNewGroup)) }
                    input.text-input #label-new-group type="text" name="new_group" maxlength=(uptime::groups::MOST_NAME_CHARS);
                }
                div.field {
                    label.label for="label-new-tag" { (ui.t(Text::MonitorNewTag)) }
                    input.text-input #label-new-tag type="text" name="new_tag" maxlength=(uptime::groups::MOST_NAME_CHARS);
                }
                div.field {
                    label.label for="label-new-colour" { (ui.t(Text::MonitorTagColour)) }
                    select.text-input #label-new-colour name="new_tag_colour" {
                        @for colour in uptime::groups::COLOURS { option value=(colour) { (colour) } }
                    }
                }
                (submit_button(ui, Text::MonitorSaveLabels))
            }
        }
    }
}

/// Pause or Resume, Edit, Clone and Delete for the open check. Clone and
/// Delete are only for checks made here; an app's or a site's is paused.
/// Why a check failed, in words (Status, 0.0.5).
fn why_words(ui: &Ui, why: uptime::why::Why) -> String {
    use uptime::why::Why;
    match why {
        Why::NoAnswer => ui.t(Text::StatusWhyNoAnswer).into_owned(),
        Why::Status(status) => ui.t_with(Text::StatusWhyStatus, &status.to_string()),
        Why::WordMissing => ui.t(Text::StatusWhyWordMissing).into_owned(),
        Why::ValueWrong => ui.t(Text::StatusWhyValueWrong).into_owned(),
        Why::HealthSaid => ui.t(Text::StatusWhyHealthSaid).into_owned(),
        Why::Answered => ui.t(Text::StatusWhyAnswered).into_owned(),
        Why::DnsMismatch => ui.t(Text::StatusWhyDnsMismatch).into_owned(),
        Why::DatabaseLogin => ui.t(Text::StatusWhyDatabaseLogin).into_owned(),
        Why::DatabaseQuestion => ui.t(Text::StatusWhyDatabaseQuestion).into_owned(),
        Why::DatabaseMethod => ui.t(Text::StatusWhyDatabaseMethod).into_owned(),
    }
}

fn actions(ui: &Ui, monitor: &Monitor, own: Own) -> Markup {
    let address = crate::web::form::percent_encode(&monitor.address);
    let kind = match own {
        Own::Web(_) => Some("web"),
        Own::Port(_) if monitor.address.starts_with("dns://") => Some("dns"),
        Own::Port(_) if monitor.address.starts_with("ping://") => Some("ping"),
        Own::Port(_) => Some("tcp"),
        Own::Borrowed => None,
    };
    html! {
        div.monitor-actions role="group" aria-label=(ui.t(Text::MonitorActionsLabel)) {
            form method="post" action=(ADMIN_MONITOR_PAUSE) {
                (hidden_field("address", &monitor.address))
                (hidden_field("pause", if monitor.skip { "0" } else { "1" }))
                (secondary_button(ui, if monitor.skip { Text::MonitorResume } else { Text::MonitorPause }, None))
            }
            a.button.button-secondary href=([ADMIN_UPTIME_CHECK, "?address=", &address].concat()) { (ui.t(Text::MonitorEdit)) }
            @if let Some(kind) = kind {
                a.button.button-secondary href=([ADMIN_UPTIME_NEW, "?kind=", kind, "&name=", &crate::web::form::percent_encode(&monitor.name)].concat()) { (ui.t(Text::MonitorClone)) }
            }
            a.button.button-secondary href=([ADMIN_MONITOR_DELETE, "?address=", &address].concat()) { (ui.t(Text::MonitorDelete)) }
        }
    }
}

/// One check in the list on the left: its light and word, name, how much of
/// the last day it answered, and its small pulse line. Opening it keeps the
/// search and filter (task 3 of #521).
fn monitor_row(
    ui: &Ui,
    at: i64,
    monitor: &Monitor,
    seen: &Seen,
    open: Option<&str>,
    tail: &str,
    tags: &[&uptime::groups::Tag],
) -> Markup {
    let link = [
        ADMIN_MONITOR,
        "?address=",
        &crate::web::form::percent_encode(&monitor.address),
        tail,
    ]
    .concat();
    let here = open == Some(monitor.address.as_str());
    let items = uptime::pulse::items(seen.beats, seen.usual);
    html! {
        li.monitor-row.monitor-down[monitor.up == Some(false)] data-checks=(checks_word(&items)) {
            label.monitor-tick {
                input type="checkbox" name="address" value=(monitor.address) form=(BULK_FORM);
                span.visually-hidden { (ui.t(Text::MonitorTickLabel)) (' ') (monitor.name) }
            }
            a.monitor-row-link.lit href=(link) title=(monitor.address) aria-current=[here.then_some("page")] {
                span.monitor-row-top {
                    (state_light(ui, monitor)) (' ')
                    strong.monitor-row-name { (monitor.name) }
                    span.monitor-row-day {
                        @if !monitor.skip { (percent_of(monitor.day_counts)) }
                    }
                }
                // What tells same-named checks apart: the address, quietly.
                span.monitor-row-address { (monitor.address) }
                @if !tags.is_empty() {
                    span.monitor-row-tags {
                        @for tag in tags { span class=(tag_class(tag)) { (tag.name) } }
                    }
                }
                (pulse::line(ui, &items, monitor.skip, at))
            }
        }
    }
}

/// A check's last results as one letter each, oldest first, for the live
/// trace in monitor.js (S2): `s` answered, `w` answered slowly, `b` missed
/// once and trying again, `f` down. A capital comes after a gap.
fn checks_word(items: &[uptime::pulse::Item]) -> String {
    use uptime::pulse::{Item, Mark};
    let mut after_gap = false;
    let mut word = String::new();
    for item in items {
        match item {
            Item::Gap { .. } => after_gap = true,
            Item::Beat { mark, .. } => {
                let letter = match mark {
                    Mark::Spike => 's',
                    Mark::Slow => 'w',
                    Mark::Bump => 'b',
                    Mark::Flat => 'f',
                };
                word.push(if after_gap {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                });
                after_gap = false;
            }
        }
    }
    word
}

/// The tags a check has, in the list's order.
fn chips<'a>(
    tags: &'a [uptime::groups::Tag],
    labels: &uptime::groups::Membership,
) -> Vec<&'a uptime::groups::Tag> {
    tags.iter()
        .filter(|tag| labels.tags.contains(&tag.id))
        .collect()
}

/// The class that gives a tag its theme colour: only the known names.
pub(crate) fn tag_class(tag: &uptime::groups::Tag) -> String {
    let colour = if uptime::groups::COLOURS.contains(&tag.colour.as_str()) {
        tag.colour.as_str()
    } else {
        "blue"
    };
    uptime::words::tag_classes(colour)
}

/// `GET /admin/monitor/item?address=…`: the monitor page with that check
/// opened on the right. The older link keeps working (task 3 of #521).
pub async fn detail(who: AdminSession, context: Context) -> Response {
    if context.query.get("address").is_none() {
        return redirect(ADMIN_MONITOR);
    }
    show(who, context).await
}

/// One monitor, as Uptime Kuma's detail page (K§7.3): its numbers, a
/// bigger response line, the heartbeat bar, and when it went up or down
/// over the checks kept (a week). `Ok(None)`: there is no such check.
async fn pane(
    context: &Context,
    address: &str,
    at: i64,
    scope: &str,
) -> Result<Option<Markup>, Box<Response>> {
    let wanted = address.to_string();
    let range = Range::parse(context.query.get("range").unwrap_or(""));
    let from = at - range.seconds();
    let found = context
        .state
        .db
        .read(move |db| {
            let monitor = uptime::monitors(db, at)?
                .into_iter()
                .find(|m| m.address == wanted);
            Ok((
                monitor,
                uptime::recent_beats(db)?
                    .into_iter()
                    .find(|(a, _)| *a == wanted)
                    .map(|(_, beats)| beats)
                    .unwrap_or_default(),
                uptime::day_slots(db, &wanted, at)?,
                uptime::response_times(db, &wanted, from, at, 360)?,
                uptime::pulse::measure(&uptime::day_beats(db, &wanted, at)?, at, 24 * 60 * 60),
                uptime::pulse::usual_times(db, at)?.get(&wanted).copied(),
                uptime::changes(db, &wanted)?
                    .into_iter()
                    .map(|change| {
                        let why = if change.up {
                            None
                        } else {
                            uptime::reason_at(db, &wanted, change.at)?
                        };
                        Ok((change, why))
                    })
                    .collect::<rusqlite::Result<Vec<_>>>()?,
                uptime::certificates::runs_out(db, &wanted)?,
                uptime::last_checks(db)?
                    .into_iter()
                    .find(|(a, _)| *a == wanted)
                    .map(|(_, at)| at),
                crate::alerts::list(db)?,
                crate::alerts::monitors::chosen_places(db, &wanted)?,
                crate::alerts::monitors::only_chosen(db, &wanted)?,
                crate::web::pages::uptime_actions::owner(db, &wanted)?,
                uptime::groups::groups(db)?,
                uptime::groups::tags(db)?,
                uptime::groups::memberships(db)?
                    .remove(&wanted)
                    .unwrap_or_default(),
            ))
        })
        .await;
    let (
        monitor,
        beats,
        slots,
        times,
        measured,
        usual,
        changes,
        runs_out,
        last_at,
        places,
        chosen,
        only,
        own,
        groups,
        tags,
        labels,
    ) = match found {
        Ok(found) => found,
        Err(error) => {
            return Err(Box::new(server_error(crate::auth::AuthError::Db(error))));
        }
    };
    let Some(monitor) = monitor else {
        return Ok(None);
    };
    let ui = Ui::current();
    let notice_line = match context.query.get("notice") {
        Some("alerts-saved") => Some((NoticeKind::Done, Text::MonitorAlertsSavedNotice)),
        Some("alerts-refused") => Some((NoticeKind::Important, Text::MonitorAlertsRefusedNotice)),
        Some("alerts-none") => Some((NoticeKind::Important, Text::MonitorAlertsNoneNotice)),
        Some("paused") => Some((NoticeKind::Done, Text::MonitorPausedNotice)),
        Some("resumed") => Some((NoticeKind::Done, Text::MonitorResumedNotice)),
        Some("organised") => Some((NoticeKind::Done, Text::MonitorOrganisedNotice)),
        Some("group-refused") => Some((NoticeKind::Important, Text::MonitorGroupRefusedNotice)),
        Some("tag-refused") => Some((NoticeKind::Important, Text::MonitorTagRefusedNotice)),
        _ => None,
    };
    Ok(Some(html! {
        div.monitor-detail {
            h2.monitor-pane-title.status-wide { (monitor.name) }
            @let items = uptime::pulse::items(&beats, usual);
            (pulse::line(&ui, &items, monitor.skip, at))
            (pulse::bars(&ui, &items))
            p.monitor-address { code { (monitor.address) } }
            @if crate::web::pages::uptime_actions::may_change(context) {
                (actions(&ui, &monitor, own))
            }
            @if let Some(last) = last_at {
                p.monitor-seen { (ui.t(Text::MonitorLastChecked)) (' ') (ago(&ui, at, last)) }
            }
            @if let Some((kind, text)) = notice_line {
                (notice(&ui, kind, text))
            }
            p.monitor-name { (state_light(&ui, &monitor)) }
            @if let Some(since) = monitor.since {
                @let words = if monitor.up == Some(false) { Text::MonitorDownFor } else { Text::MonitorUpFor };
                p { (ui.t_with(words, &uptime::duration_words(at - since))) }
            }
            // The figures in a row (fnd_3): answer now and on average, then
            // uptime over a day, 30 days and a year.
            dl.status-figures.status-wide {
                div { dt { (ui.t(Text::StatusFigureNow)) } dd { @if let Some(ms) = monitor.last_ms { (ms) (ui.t(Text::UptimeMsWord)) } @else { ("\u{2013}") } } }
                div { dt { (ui.t(Text::StatusFigureAverage)) } dd { @if let Some(ms) = uptime::day_average(&slots) { (ms) (ui.t(Text::UptimeMsWord)) } @else { ("\u{2013}") } } }
                div { dt { (ui.t(Text::StatusFigureDay)) } dd { (percent_of(monitor.day_counts)) } }
                div { dt { (ui.t(Text::StatusFigureMonth)) } dd { (percent_of(monitor.month_counts)) } }
                div { dt { (ui.t(Text::StatusFigureYear)) } dd { (percent_of(monitor.year_counts)) } }
                @if monitor.address.starts_with("https://") {
                    div {
                        dt { (ui.t(Text::StatusFigureCertificate)) }
                        dd {
                            @if let Some(ends) = runs_out {
                                @let days = (ends - at).div_euclid(24 * 60 * 60);
                                @let when = Moment::in_zone(ends, &ui.time_zone);
                                @if days < 0 {
                                    (ui.t(Text::StatusCertificateEnded))
                                } @else {
                                    (ui.t_with(Text::StatusCertificateDays, &days.to_string()))
                                }
                                small.status-figure-note { time datetime=(when.machine) { (when.shown) } }
                            } @else {
                                ("\u{2013}")
                            }
                        }
                    }
                }
            }
            div.status-wide {
                (response_chart(&ui, times, range, at, &[ADMIN_MONITOR, "?address=", &crate::web::form::percent_encode(&monitor.address), scope].concat()))
            }
            dl.monitor-numbers {
                @if monitor.day_counts.1 > 0 {
                    div { dt { (ui.t(Text::MonitorTimeUpWord)) } dd { (uptime::duration_words(measured.up_seconds)) } }
                    div { dt { (ui.t(Text::MonitorTimeDownWord)) } dd { (uptime::duration_words(measured.down_seconds)) } }
                    div { dt { (ui.t(Text::MonitorMissedWord)) } dd { (measured.missed) } }
                }
            }
            (strip(&ui, &monitor.days))
            (crate::web::ui::section(&ui, "monitor-changes", Text::MonitorChangesHeading, None, html! {
                @if changes.is_empty() {
                    p { (ui.t(Text::MonitorNotYet)) }
                } @else {
                    ol.monitor-changes {
                        @for (change, why) in &changes {
                            li {
                                (light(&ui, Some(change.up))) (' ')
                                @let when = Moment::in_zone(change.at, &ui.time_zone);
                                time datetime=(when.machine) { (when.shown) }
                                @if let Some(why) = why {
                                    span.status-why { (why_words(&ui, *why)) }
                                }
                            }
                        }
                    }
                }
            }))
            (labels_form(&ui, &monitor.address, &groups, &tags, &labels))
            (alerts_form(&ui, &monitor.address, &places, &chosen, only))
            p { a href=([ADMIN_UPTIME_CHECK, "?address=", &crate::web::form::percent_encode(&monitor.address)].concat()) { (ui.t(Text::MonitorChangeLink)) } }
        }
    }))
}

/// Which places hear this monitor (U3): every place that takes app alerts,
/// or the ones ticked.
fn alerts_form(
    ui: &Ui,
    address: &str,
    places: &[crate::alerts::Saved],
    chosen: &[i64],
    only: bool,
) -> Markup {
    let app_kind = crate::events::EventKind::AppDown.key();
    crate::web::ui::section(
        ui,
        "monitor-alerts",
        Text::MonitorAlertsHeading,
        Some(html! { p.hint { (ui.t(Text::MonitorAlertsHint)) } }),
        html! {
            @if places.is_empty() {
                p { (ui.t(Text::MonitorAlertsNoPlaces)) }
            } @else {
                form method="post" action=(ADMIN_MONITOR_ALERTS) {
                    (hidden_field("address", address))
                    @if only && chosen.is_empty() {
                        (notice(ui, NoticeKind::Important, Text::MonitorAlertsNobody))
                    } @else if !places.iter().any(|place| place.kinds.iter().any(|kind| kind == app_kind)) {
                        // Nothing takes app alerts: say so, rather than let
                        // "every place" sound like everyone.
                        (notice(ui, NoticeKind::Important, Text::MonitorAlertsNoAppPlaces))
                    }
                    fieldset.field {
                        legend.label { (ui.t(Text::MonitorAlertsLegend)) }
                        div.choices {
                            div.choice {
                                input type="radio" id="alerts-who-all" name="who" value="all" checked[!only];
                                label for="alerts-who-all" { (ui.t(Text::MonitorAlertsEveryone)) }
                            }
                            div.choice {
                                input type="radio" id="alerts-who-chosen" name="who" value="chosen" checked[only];
                                label for="alerts-who-chosen" { (ui.t(Text::MonitorAlertsChosen)) }
                            }
                            // The places belong to "only the places I tick". One
                            // that doesn't take app alerts can't be ticked: it
                            // would hear nothing.
                            div.choices.choices-nested {
                                @for place in places {
                                    @let id = format!("alerts-place-{}", place.id);
                                    @let takes = place.kinds.iter().any(|kind| kind == app_kind);
                                    div.choice {
                                        input type="checkbox" id=(id) name="place" value=(place.id) checked[takes && chosen.contains(&place.id)] disabled[!takes];
                                        label for=(id) {
                                            (place.service) (' ') ("·") (' ') (place.shown)
                                            @if !takes {
                                                (' ') ('(') (ui.t(Text::MonitorAlertsNoApp)) (')')
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    (submit_button(ui, Text::MonitorAlertsSave))
                }
            }
            p.hint { (ui.t(Text::MonitorAlertsLostHint)) }
            p { a href=(ADMIN_ALERTS_PAGE) { (ui.t(Text::MonitorAlertsLink)) } }
        },
    )
}

/// `POST /admin/monitor/alerts`: which places hear one monitor (two-step,
/// logged). A place that no longer exists, or "only the places I tick" with
/// none ticked, is refused whole with a notice; a place id that isn't a number
/// is a 400. "Every place" clears the choice.
pub async fn save_alerts(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let mut places: Vec<i64> = Vec::new();
    if answer(&answers, "who") == "chosen" {
        for word in answers.all("place") {
            match word.parse::<i64>() {
                Ok(id) if id > 0 => places.push(id),
                _ => return axum::http::StatusCode::BAD_REQUEST.into_response(),
            }
        }
    }
    places.sort_unstable();
    places.dedup();
    let for_back = address.clone();
    let back = |words: &str| {
        redirect(
            &[
                ADMIN_MONITOR_ITEM,
                "?address=",
                &crate::web::form::percent_encode(&for_back),
                "&notice=",
                words,
            ]
            .concat(),
        )
    };
    // "Only the places I tick" with none ticked would silently mean every
    // place: refused instead.
    if answer(&answers, "who") == "chosen" && places.is_empty() {
        return back("alerts-none");
    }
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let words = match crate::alerts::monitors::save(&transaction, &address, &places)? {
                crate::alerts::monitors::Saved::NoMonitor => return Ok(Err(false)),
                crate::alerts::monitors::Saved::NoPlace => return Ok(Err(true)),
                crate::alerts::monitors::Saved::Unchanged => None,
                crate::alerts::monitors::Saved::Changed(words) => Some(words),
            };
            if let Some(words) = words {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &words)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(Ok(address))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        // No such monitor: back to the list.
        Ok(Err(false)) => redirect(ADMIN_MONITOR),
        // A place that doesn't exist.
        Ok(Err(true)) => back("alerts-refused"),
        Ok(Ok(address)) => redirect(
            &[
                ADMIN_MONITOR_ITEM,
                "?address=",
                &crate::web::form::percent_encode(&address),
                "&notice=alerts-saved",
            ]
            .concat(),
        ),
    }
}

/// `POST /admin/monitor/check`: one round now, as the minute loop does it,
/// in the background (closing the page doesn't stop it). One at a time, and
/// at least [`CHECK_NOW_GAP`] seconds after the last one ended; rounds never
/// overlap the minute loop's either ([`uptime::check_all`] takes turns).
pub async fn check_now(_who: AdminSession, posted: Posted) -> Response {
    let state = posted.context.state.clone();
    if RUNNING.swap(true, Ordering::AcqRel) {
        return redirect(&[ADMIN_MONITOR, "?notice=wait"].concat());
    }
    let last = LAST_BY_HAND.load(Ordering::Acquire);
    let at = now();
    // A clock set back counts as long enough ago.
    if at >= last && at - last < CHECK_NOW_GAP {
        RUNNING.store(false, Ordering::Release);
        return redirect(&[ADMIN_MONITOR, "?notice=wait"].concat());
    }
    tokio::spawn(async move {
        let online = state
            .caddy
            .settings()
            .await
            .ok()
            .and_then(|settings| settings.domain)
            .is_some();
        uptime::check_all(&state.db, online, now()).await;
        LAST_BY_HAND.store(now(), Ordering::Release);
        RUNNING.store(false, Ordering::Release);
    });
    redirect(&[ADMIN_MONITOR, "?notice=checking"].concat())
}
