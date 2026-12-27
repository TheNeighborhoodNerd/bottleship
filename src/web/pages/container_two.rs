//! The container page in two columns (Stage 5, from the approved mockup): the Containers
//! section's own menu on the left, the header with its actions, then facts and ports, mounts
//! and networks on the left of the page and the tabs (Logs, Live use, Console, Inspect,
//! Environment, Labels) on the right. `container_page::show` collects what is asked and
//! what is allowed; this draws it. The old full-width views stay at `&full=1`.

use maud::{Markup, html};

use crate::machines::{self, Machine, Reading, words};
use crate::web::pages::common::{ADMIN_MACHINES_ACTION, ADMIN_MACHINES_CHANGE};
use crate::web::pages::container_new;
use crate::web::pages::container_page::{
    Tab, action_submit, actions_for, allows, container_address, fact, has_feature, pairs_table,
    text_or_none, usage_points, yes_no,
};
use crate::web::pages::containers_section::{self, Part};

use crate::web::pieces::tabs;
use crate::web::ui::{Ui, hidden_field};
pub use containers_section::Counts;
use ghostship_proto::inspect::{ContainerDetails, ContainerLive};
use ghostship_proto::{Container, ContainerAction};

/// The right column's tabs. Console is not one of them: it opens the console page, or says
/// why not. The keys are the old tabs' where there was one (`logs`, `stats`, `inspect`);
/// `details` and an unknown key are the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Logs,
    Live,
    Inspect,
    Env,
    Labels,
}

impl View {
    const ALL: [View; 5] = [
        View::Logs,
        View::Live,
        View::Inspect,
        View::Env,
        View::Labels,
    ];

    pub fn key(self) -> &'static str {
        match self {
            View::Logs => "logs",
            View::Live => Tab::Stats.key(),
            View::Inspect => "inspect",
            View::Env => "env",
            View::Labels => "labels",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|view| view.key() == key)
            .unwrap_or(View::Logs)
    }

    /// The tab of the full-width page whose fetches this view needs.
    pub fn old_tab(self) -> Tab {
        match self {
            View::Logs => Tab::Logs,
            View::Live => Tab::Stats,
            View::Inspect => Tab::Inspect,
            View::Env | View::Labels => Tab::Details,
        }
    }

    fn name(self) -> &'static str {
        match self {
            View::Logs => words::CONTAINER_TAB_LOGS,
            View::Live => words::CT_TAB_LIVE,
            View::Inspect => words::CONTAINER_TAB_INSPECT,
            View::Env => words::DETAILS_ENV,
            View::Labels => words::DETAILS_LABELS,
        }
    }
}

/// What the layout needs; the right column's body comes drawn.
pub struct Page<'a> {
    pub machine: &'a Machine,
    pub container: &'a Container,
    pub locked: bool,
    pub view: View,
    pub console_asked: bool,
    pub details: Option<&'a Result<ContainerDetails, machines::Answer>>,
    pub ways: Option<container_new::Ways>,
    pub grafana: Option<&'a str>,
    pub answer: Option<&'a (bool, String)>,
    pub counts: Counts,
    /// Whether its host is connected now: Update is off when it isn't.
    pub connected: bool,
}

pub fn page(page: &Page<'_>, ui: &Ui, body: Markup) -> Markup {
    let machine = page.machine;
    let container = page.container;
    html! {
        div.container-page.ct-two {
            div.ct-frame {
                (containers_section::menu(Part::Containers, Some(&machine.id), page.counts))
                div.ct-main {
                    (head(page, ui))
                    (live_row(page))
                    @if let Some((ok, said)) = page.answer {
                        @if *ok {
                            p.notice role="status" { (said) }
                        } @else {
                            p.notice.notice-important role="status" { (said) }
                        }
                    }
                    (crate::web::pages::machines_cards::apparmor_before_update(machine))
                    div.ct-columns {
                        div.ct-left { (cards(page)) }
                        section.ct-panel aria-label=(container.name) {
                            (panel_tabs(page))
                            div.ct-panel-body { (body) }
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------ Header

fn action_form(page: &Page<'_>, ui: &Ui, action: ContainerAction) -> Markup {
    html! {
        form.inline-form method="post" action=(ADMIN_MACHINES_ACTION) {
            (hidden_field("id", &page.machine.id))
            (hidden_field("container", &page.container.name))
            (hidden_field("action", action.word()))
            (hidden_field("back", "container"))
            (action_submit(ui, action, &page.container.name, page.connected))
        }
    }
}

fn head(page: &Page<'_>, ui: &Ui) -> Markup {
    let machine = page.machine;
    let container = page.container;
    let host_page = crate::web::pages::machines_tabs::tab_address(
        &machine.id,
        crate::web::pages::machines_tabs::Tab::Overview,
    );
    let (main, rest): (Vec<_>, Vec<_>) = if page.locked {
        (Vec::new(), Vec::new())
    } else {
        actions_for(machine, container)
            .into_iter()
            .partition(|action| {
                !matches!(action, ContainerAction::Kill | ContainerAction::HealthCheck)
            })
    };
    // Moving to its next state: only the word for that is shown, and nothing is offered yet.
    let moving =
        crate::web::pages::machines_cards::in_progress(&container.state, &container.status)
            .is_some();
    let stopped = container.state != "running" && container.state != "paused" && !moving;
    let removable = !page.locked && machine.can_change("remove") && !container.protected && stopped;
    let copy = (!page.locked
        && !container.protected
        && page.ways.is_some_and(|ways| ways.quadlet || ways.engine))
    .then(|| {
        container_new::new_address(
            &machine.id,
            container_new::Mode::Duplicate,
            Some(&container.name),
        )
    });
    let alerts = [
        crate::web::pages::common::ADMIN_MONITOR,
        "?host=",
        &crate::web::form::percent_encode(&machine.id),
        "&container=",
        &crate::web::form::percent_encode(&container.name),
    ]
    .concat();
    let settings = [
        container_address(&machine.id, &container.name, Some(Tab::Details.key())).as_str(),
        "&full=1#container-changes",
    ]
    .concat();
    // Swapped on the page's timer; while the engine is still moving the container to its next
    // state, `data-live-fast` makes the script ask every two seconds instead.
    html! {
        div.ct-head-live data-live="container-head" data-live-fast[moving] {
        header.ct-head {
            div.ct-name-head {
                a.ct-back href=(containers_section::address(Part::Containers, Some(&machine.id))) { (words::CT_BACK) }
                h1 { (container.name) }
                p.ct-meta {
                    (crate::web::pages::machines_cards::container_chip(container))
                    (words::DOT) a href=(host_page) { (words::on_machine(&machine.name)) }
                    @if !moving {
                        (words::DOT) (words::status_line(&container.status, container.health.as_deref()))
                    }
                    (words::DOT) code { (container.image) }
                }
            }
            div.ct-actions {
                @if !main.is_empty() || removable {
                    div.ct-action-group {
                        @for action in &main { (action_form(page, ui, *action)) }
                        @if removable {
                            // The same form as the full view's, in a small popover; its
                            // button goes on to the same confirmation.
                            details.ct-remove {
                                summary.button.button-danger { (words::CT_REMOVE) }
                                form.ct-pop method="post" action=(ADMIN_MACHINES_CHANGE) {
                                    (hidden_field("id", &machine.id))
                                    (hidden_field("container", &container.name))
                                    (hidden_field("change", "remove"))
                                    div.choice {
                                        input #ct-remove-volumes type="checkbox" name="unnamed_volumes" value="yes" aria-describedby="ct-remove-hint";
                                        label for="ct-remove-volumes" { (words::REMOVE_VOLUMES_LABEL) }
                                    }
                                    p.hint #ct-remove-hint { (words::REMOVE_HINT) }
                                    button.button.button-danger type="submit" { (words::remove_button(&container.name)) }
                                }
                            }
                        }
                    }
                }
                details.ct-more {
                    summary.button.button-secondary aria-label=(words::CT_MORE_LABEL) title=(words::CT_MORE_LABEL) { (words::CT_MORE) }
                    ul.ct-more-list {
                        @if let Some(copy) = &copy { li { a href=(copy) { (words::CT_COPY) } } }
                        @if !page.locked { li { a href=(settings) { (words::CT_SETTINGS) } } }
                        @for action in &rest { li { (action_form(page, ui, *action)) } }
                        li { a href=(alerts) { (words::CONTAINER_ALERTS_TITLE) } }
                        li { a href=(host_page) { (words::SECTION_HOST_PAGE_TITLE) } }
                        @if let Some(grafana) = page.grafana {
                            li { a href=(grafana) rel="noopener" target="_blank" { (words::CONTAINER_OPEN_GRAFANA) } }
                        }
                    }
                }
            }
        }
        }
    }
}

// ------------------------------------------------------------ Left column

/// Why there are no details, in words; `None` when there are some (or still to come).
fn details_note(page: &Page<'_>) -> Option<Markup> {
    let machine = page.machine;
    if page.locked {
        return Some(html! { p.notice { (words::LOGS_OWNER_ONLY) } });
    }
    if !allows(machine, "inspect") {
        return Some(html! { p.notice { (words::DETAILS_OFF) } });
    }
    if !has_feature(machine, ghostship_proto::inspect::FEATURE_INSPECT) {
        return Some(html! { p.notice { (words::DETAILS_UPDATE) } });
    }
    match page.details {
        Some(Err(answer)) => {
            Some(html! { p.notice.notice-important role="status" { (words::answer(answer).1) } })
        }
        _ => None,
    }
}

fn cards(page: &Page<'_>) -> Markup {
    let details = page.details.and_then(|asked| asked.as_ref().ok());
    let note = details_note(page);
    html! {
        section.ct-card aria-labelledby="ct-status" {
            h2 #ct-status { (words::DETAILS_STATUS) }
            @if let Some(d) = details {
                dl.ct-facts {
                    (fact(words::DETAILS_STATE, html! { (d.state) }))
                    (fact(words::DETAILS_ID, html! { code { (d.id.chars().take(12).collect::<String>()) } }))
                    (fact(words::DETAILS_CREATED, html! { (crate::web::pages::container_page::engine_time(&d.created)) }))
                    (fact(words::DETAILS_STARTED, text_or_none(&crate::web::pages::container_page::engine_time(d.started_at.as_deref().unwrap_or("")))))
                    (fact(words::DETAILS_RESTART, text_or_none(&d.restart_policy)))
                    (fact(words::DETAILS_RESTARTS, html! { (d.restart_count) }))
                    (fact(words::DETAILS_ENTRYPOINT, html! { code.wrap-anywhere { (d.entrypoint.join(words::SPACE)) } }))
                    (fact(words::DETAILS_NETWORK_MODE, text_or_none(&d.network_mode)))
                    (fact(words::CT_MEMORY_LIMIT, memory_limit(d)))
                    (fact(words::DETAILS_PRIVILEGED, html! { (yes_no(d.privileged)) }))
                }
            } @else {
                dl.ct-facts {
                    (fact(words::DETAILS_STATE, html! { (words::status_line(&page.container.status, page.container.health.as_deref())) }))
                }
                @if let Some(note) = note { (note) }
            }
        }
        @if let Some(d) = details {
            section.ct-card aria-labelledby="ct-ports" {
                h2 #ct-ports { (words::DETAILS_PORTS) }
                (crate::web::pages::container_page::ports_table(d))
            }
            section.ct-card aria-labelledby="ct-mounts" {
                h2 #ct-mounts { (words::DETAILS_MOUNTS) }
                (crate::web::pages::container_page::mounts_table(d))
            }
            section.ct-card aria-labelledby="ct-networks" {
                h2 #ct-networks { (words::DETAILS_NETWORKS) }
                (crate::web::pages::container_page::networks_table(d, false))
            }
        }
    }
}

fn memory_limit(d: &ContainerDetails) -> Markup {
    if d.memory_limit == 0 {
        html! { span.muted { (words::DETAILS_NO_LIMIT) } }
    } else {
        html! { (words::size(i64::try_from(d.memory_limit).unwrap_or(i64::MAX))) }
    }
}

// ------------------------------------------------------------ Right column

fn panel_tabs(page: &Page<'_>) -> Markup {
    let machine = page.machine;
    let container = page.container;
    let details = page.details.and_then(|asked| asked.as_ref().ok());
    let mut shown: Vec<tabs::Tab<'_>> = Vec::new();
    for view in [View::Logs, View::Live] {
        shown.push(tabs::Tab {
            href: container_address(&machine.id, &container.name, Some(view.key())),
            label: view.name(),
            count: None,
            current: view == page.view && !page.console_asked,
        });
    }
    // Always there: offered, it holds the start form (the terminal itself is the console
    // page's, with its own content policy); otherwise it says why.
    shown.push(tabs::Tab {
        href: container_address(&machine.id, &container.name, Some("console")),
        label: words::CONSOLE,
        count: None,
        current: page.console_asked,
    });
    for view in [View::Inspect, View::Env, View::Labels] {
        let count = match view {
            View::Env => details.map(|d| d.env.len()),
            View::Labels => details.map(|d| d.labels.len()),
            _ => None,
        };
        shown.push(tabs::Tab {
            href: container_address(&machine.id, &container.name, Some(view.key())),
            label: view.name(),
            count,
            current: view == page.view && !page.console_asked,
        });
    }
    tabs::strip(&tabs::Strip {
        label: words::CONTAINER_TABS_NAV,
        tabs: shown,
        out: Vec::new(),
        out_label: words::CONTAINER_ELSEWHERE,
        live: None,
    })
}

/// Environment or Labels, from the details.
pub fn pairs_panel(page: &Page<'_>) -> Markup {
    if let Some(note) = details_note(page) {
        return note;
    }
    let Some(Ok(d)) = page.details else {
        return html! {};
    };
    let reveal = crate::web::pages::container_reveal::offered(page.machine)
        .then_some(page.machine.id.as_str());
    html! {
        @if d.cut { p.notice { (words::DETAILS_CUT) } }
        @if page.view == View::Env {
            @if d.hidden > 0 { p.muted { (words::details_hidden_count(d.hidden)) } }
            p.hint { (words::DETAILS_HIDDEN_NOTE) }
            (pairs_table(words::DETAILS_ENV, reveal.map(|m| (m, d.name.as_str(), ghostship_proto::reveal::RevealKind::Env)), d.env.iter().map(|v| (v.name.as_str(), v.value.as_deref()))))
        } @else {
            (pairs_table(words::DETAILS_LABELS, reveal.map(|m| (m, d.name.as_str(), ghostship_proto::reveal::RevealKind::Label)), d.labels.iter().map(|(name, value)| (name.as_str(), value.as_deref()))))
        }
    }
}

// ------------------------------------------------------------ Figures

/// A little line of one figure over the readings' own span (first to last), scaled to its
/// highest value, never to less than `floor`.
fn spark(points: &[(i64, f64)], floor: f64) -> Markup {
    if points.len() < 2 {
        return html! { span.ct-spark.ct-spark-empty aria-hidden="true" {} };
    }
    const WIDTH: f64 = 120.0;
    const HEIGHT: f64 = 28.0;
    let (first, last) = (points[0].0, points[points.len() - 1].0);
    let span = (last - first).max(1);
    let top = points
        .iter()
        .map(|(_, v)| *v)
        .fold(floor, f64::max)
        .max(f64::MIN_POSITIVE);
    let line: Vec<String> = points
        .iter()
        .map(|(at, value)| {
            #[allow(clippy::cast_precision_loss)]
            let x = (at - first) as f64 / span as f64 * WIDTH;
            let y = HEIGHT - 1.0 - (value / top).clamp(0.0, 1.0) * (HEIGHT - 2.0);
            format!("{x:.1},{y:.1}")
        })
        .collect();
    html! {
        svg.ct-spark viewBox=(words::view_box(WIDTH, HEIGHT)) preserveAspectRatio="none" aria-hidden="true" {
            polyline points=(line.join(words::SPACE)) {}
        }
    }
}

/// Processor, memory and network now, each with its line over the last readings. They refresh
/// with the header, on the page's one timer ([`live_row`]).
pub fn figures(
    machine: &Machine,
    container: &Container,
    live: Option<&Result<ContainerLive, machines::Answer>>,
    readings: &[Reading],
) -> Markup {
    let drawn = figures_drawn(machine, container, live, readings);
    html! {
        div data-live="container-figures" { (drawn) }
    }
}

/// The page's refresh row: the header and the figures (and Live use) are swapped on one timer,
/// with the same Pause and interval choice. It reads a light address of the tab being shown
/// (`&figures=1`: no log, no settings, nothing written to the activity log); Live use reads
/// itself, which keeps its range.
fn live_row(page: &Page<'_>) -> Markup {
    let key = if page.console_asked {
        "console"
    } else {
        page.view.key()
    };
    let source = (page.view != View::Live || page.console_asked).then(|| {
        [
            container_address(&page.machine.id, &page.container.name, Some(key)).as_str(),
            "&figures=1",
        ]
        .concat()
    });
    crate::web::pages::machines_tabs::live_controls_from(source.as_deref())
}

/// "1.2 MB/s in, 30 KB/s out", each speed kept whole: a browser may break a
/// line after the slash in "MB/s".
fn two_speeds(first: u64, second: u64, first_word: &str, second_word: &str) -> Markup {
    html! {
        span { (words::speed(first)) } (' ') (first_word) (words::COMMA)
        span { (words::speed(second)) } (' ') (second_word)
    }
}

fn figures_drawn(
    machine: &Machine,
    container: &Container,
    live: Option<&Result<ContainerLive, machines::Answer>>,
    readings: &[Reading],
) -> Markup {
    if container.state != "running" {
        return html! { p.hint { (words::STATS_NOT_RUNNING) } };
    }
    if !has_feature(machine, ghostship_proto::inspect::FEATURE_CONTAINER_STATS)
        || !allows(machine, "containers")
    {
        return html! { p.hint { (words::STATS_UPDATE) } };
    }
    let now = match live {
        Some(Ok(now)) => now,
        Some(Err(answer)) => {
            return html! { p.notice.notice-important role="status" { (words::answer(answer).1) } };
        }
        None => return html! {},
    };
    let name = container.name.as_str();
    let cpu = usage_points(readings, name, |used| Some(f64::from(used.cpu_percent)));
    #[allow(clippy::cast_precision_loss)]
    let memory = usage_points(readings, name, |used| Some(used.memory_used as f64));
    #[allow(clippy::cast_precision_loss)]
    let network = usage_points(readings, name, |used| {
        (!used.network_missing).then(|| (used.receive + used.send) as f64)
    });
    let disk = usage_points(
        readings,
        name,
        crate::web::pages::container_page::disk_together,
    );
    let limit = (now.usage.memory_limit > 0).then_some(now.usage.memory_limit);
    html! {
        div.ct-figures role="group" aria-label=(words::CT_FIGURES) {
            div.ct-figure {
                span.ct-figure-name { (words::STATS_PROCESSOR) }
                strong.ct-figure-value { (words::ct_percent(now.usage.cpu_percent)) }
                (spark(&cpu, 5.0))
            }
            div.ct-figure {
                span.ct-figure-name { (words::STATS_MEMORY) }
                strong.ct-figure-value { (words::container_memory(now.usage.memory_used, limit)) }
                (spark(&memory, 1.0))
            }
            div.ct-figure {
                span.ct-figure-name { (words::STATS_NETWORK) }
                @if now.network_reported {
                    strong.ct-figure-value { (two_speeds(now.usage.receive, now.usage.send, words::STATS_IN, words::STATS_OUT)) }
                    (spark(&network, 1.0))
                } @else {
                    strong.ct-figure-value { (words::STATS_NO_NETWORK) }
                }
            }
            div.ct-figure {
                span.ct-figure-name { (words::STATS_DISK) }
                strong.ct-figure-value { (two_speeds(now.block_read, now.block_write, words::STATS_READ, words::STATS_WRITTEN)) }
                (spark(&disk, 1.0))
            }
        }
    }
}
