//! The Logs part of the Containers section: the containers down the left,
//! and beside them an overview, up to four containers' logs side by side
//! (two by two) under one row of controls, or a whole stack merged by time.
//!
//! The same rules as one container's logs: two-step only, the Admin's host
//! for the Admin alone, each reading noted in the activity log, nothing kept.

use std::collections::{BTreeMap, HashSet};

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::TwoStepAdminSession;
use crate::machines::{self, Machine, Reading, words};
use crate::web::Context;
use crate::web::form::percent_encode;
use crate::web::pages::common::{
    ADMIN_MACHINES_ACTION, ADMIN_MACHINES_LOGS_LINES, CONTAINERS_LOGS, MACHINES_CONTAINER_LOGS_TXT,
};
use crate::web::pages::container_logs::{LogsAsk, Shown, Window, ask_machine, entry_item, note};
use crate::web::pages::container_logs_lines::{entries, search_marker};
use crate::web::pages::containers_section as section;
use crate::web::pieces::chart::spark;
use crate::web::shell::icon;
use crate::web::ui::{Ui, hidden_field, page_titled};
use ghostship_proto::ContainerAction;

/// The levels the toolbar offers: the address's word, and the list's class.
const LEVELS: [(&str, &str); 3] = [
    ("error", "only-error"),
    ("warn", "only-warning"),
    ("info", "only-info"),
];

/// One container on one host, as the address names it (`host~name`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub machine: String,
    pub name: String,
}

impl Pick {
    /// `~` is in no container name and no host id.
    pub fn parse(text: &str) -> Option<Self> {
        let (machine, name) = text.split_once('~')?;
        (!machine.is_empty() && !name.is_empty()).then(|| Self {
            machine: machine.to_string(),
            name: name.to_string(),
        })
    }

    pub fn word(&self) -> String {
        [self.machine.as_str(), "~", &self.name].concat()
    }
}

/// How many lines a followed log opens with (and so how many there may be before them).
const FIRST_PAGE: usize = 200;

/// Most logs side by side: two by two.
pub const MOST_PANES: usize = 4;

/// The logs an address names, first to last: an old address's `pin` (drawn
/// first), `c`, then those in `with`; each once, at most [`MOST_PANES`].
fn panes_asked(pin: &str, open: &str, with: &str) -> Vec<Pick> {
    let mut panes: Vec<Pick> = Vec::new();
    for pick in [Pick::parse(pin), Pick::parse(open)]
        .into_iter()
        .flatten()
        .chain(with.split(',').filter_map(Pick::parse))
    {
        if panes.len() < MOST_PANES && !panes.contains(&pick) {
            panes.push(pick);
        }
    }
    panes
}

/// What the address asks to see, kept through every link.
struct Asked {
    host: Option<String>,
    /// The logs side by side, first to last (`c`, then `with`; an old
    /// address's `pin` comes first, as it was drawn).
    panes: Vec<Pick>,
    stack: Option<Pick>,
    level: &'static str,
    ask: LogsAsk,
}

impl Asked {
    fn read(context: &Context) -> Self {
        let get = |name: &str| context.query.get(name).unwrap_or("");
        Self {
            host: context.query.get("host").map(str::to_string),
            panes: panes_asked(get("pin"), get("c"), get("with")),
            stack: Pick::parse(get("stack")),
            level: LEVELS
                .iter()
                .find(|(word, _)| *word == get("level"))
                .map_or("", |(word, _)| word),
            ask: LogsAsk::parse(&context.query),
        }
    }

    /// What a click on a container's name shows: it takes the last log's place
    /// (the one drawn with the accent line), or shows alone after a stack; one
    /// already there stays as it is.
    fn showing(&self, pick: &Pick) -> Vec<Pick> {
        if self.stack.is_some() {
            return vec![pick.clone()];
        }
        let mut panes = self.panes.clone();
        if panes.contains(pick) {
            return panes;
        }
        panes.pop();
        panes.push(pick.clone());
        panes
    }

    /// What the + beside a container shows: its log next to the others, taking
    /// the last one's place when four are open already.
    fn beside(&self, pick: &Pick) -> Vec<Pick> {
        let mut panes = self.panes.clone();
        if !panes.contains(pick) {
            if panes.len() >= MOST_PANES {
                panes.pop();
            }
            panes.push(pick.clone());
        }
        panes
    }

    /// What closing a log leaves.
    fn without(&self, pick: &Pick) -> Vec<Pick> {
        self.panes
            .iter()
            .filter(|one| *one != pick)
            .cloned()
            .collect()
    }

    /// The hidden boxes that carry the logs on screen through the toolbar's form.
    fn carried(&self) -> Markup {
        html! {
            @if let Some(first) = self.panes.first() { (hidden_field("c", &first.word())) }
            @if self.panes.len() > 1 { (hidden_field("with", &Self::with_word(&self.panes))) }
            @if let Some(stack) = &self.stack { (hidden_field("stack", &stack.word())) }
        }
    }

    fn with_word(panes: &[Pick]) -> String {
        panes
            .iter()
            .skip(1)
            .map(Pick::word)
            .collect::<Vec<_>>()
            .join(",")
    }

    /// The page's address up to the logs shown and the level, with none of the other
    /// choices: what a link that sets its own (a bar of the chart, the window steps) builds on.
    fn base(&self, panes: &[Pick], stack: Option<&Pick>) -> String {
        let mut parts = self.head(panes, stack);
        if parts.is_empty() {
            parts.push("set=1".to_string());
        }
        [CONTAINERS_LOGS, "?", &parts.join("&")].concat()
    }

    fn head(&self, panes: &[Pick], stack: Option<&Pick>) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(host) = &self.host {
            parts.push(["host=", &percent_encode(host)].concat());
        }
        if let Some(first) = panes.first() {
            parts.push(["c=", &percent_encode(&first.word())].concat());
        }
        if panes.len() > 1 {
            parts.push(["with=", &percent_encode(&Self::with_word(panes))].concat());
        }
        if let Some(stack) = stack {
            parts.push(["stack=", &percent_encode(&stack.word())].concat());
        }
        if !self.level.is_empty() {
            parts.push(["level=", self.level].concat());
        }
        parts
    }

    /// The page's address showing these logs (and the stack read as one, if any),
    /// with the same choices.
    fn link(&self, panes: &[Pick], stack: Option<&Pick>) -> String {
        let mut parts = self.head(panes, stack);
        // Times, wrap, folding and the other looks are this browser's (a cookie), not the link's.
        let choices = self.ask.query();
        let choices = choices.trim_start_matches('&');
        if !choices.is_empty() {
            parts.push(choices.to_string());
        }
        match parts.is_empty() {
            true => CONTAINERS_LOGS.to_string(),
            false => [CONTAINERS_LOGS, "?", &parts.join("&")].concat(),
        }
    }
}

/// A host whose logs this admin may read, with what the side list needs.
struct Host {
    machine: Machine,
    latest: Option<Reading>,
    /// Container name to its compose project, or (for one in no project) the group its
    /// label puts it in: both are read together with "Read all".
    stacks: BTreeMap<String, String>,
    /// The names in `stacks` that are label groups, not compose projects.
    label_groups: std::collections::HashSet<String>,
    /// Container name to whether a newer image waits for it, where the last inventory says.
    newer: BTreeMap<String, bool>,
    /// Whether the host is connected now: Update is off when it isn't.
    connected: bool,
}

/// The containers of one host by stack; those in none come last.
fn grouped(host: &Host) -> Vec<(Option<&str>, Vec<&ghostship_proto::Container>)> {
    let mut stacks: BTreeMap<&str, Vec<&ghostship_proto::Container>> = BTreeMap::new();
    let mut loose = Vec::new();
    for container in &host.machine.containers {
        if !words::container_name_ok(&container.name) {
            continue;
        }
        match host.stacks.get(&container.name) {
            Some(stack) => stacks.entry(stack).or_default().push(container),
            None => loose.push(container),
        }
    }
    let mut groups: Vec<_> = stacks
        .into_iter()
        .map(|(stack, list)| (Some(stack), list))
        .collect();
    if !loose.is_empty() {
        groups.push((None, loose));
    }
    groups
}

/// A container in no project may carry a group label: its group reads like a stack, and the
/// names it makes are returned. A group named like a compose project on the same host joins
/// that project and keeps its title (it is not a label group then).
fn add_label_groups(
    containers: &[ghostship_proto::Container],
    stacks: &mut BTreeMap<String, String>,
) -> HashSet<String> {
    let projects: HashSet<String> = stacks.values().cloned().collect();
    let mut groups = HashSet::new();
    for container in containers {
        if !stacks.contains_key(&container.name)
            && let Some(group) = container.label("group")
            && !group.is_empty()
            && group.chars().count() <= 100
        {
            stacks.insert(container.name.clone(), group.to_string());
            if !projects.contains(group) {
                groups.insert(group.to_string());
            }
        }
    }
    groups
}

fn dot(state: &str) -> Markup {
    let up = state == "running";
    let wait = state == "paused" || state == "restarting";
    html! { span.lr-dot.lr-up[up].lr-wait[wait] title=(state) {} }
}

fn side(asked: &Asked, hosts: &[Host]) -> Markup {
    let overview = asked.panes.is_empty() && asked.stack.is_none();
    html! {
        nav.ct-box.lr-side aria-label=(words::LR_SIDE) {
            input.text-input.lr-find type="search" data-lr-find hidden autocomplete="off"
                aria-label=(words::LR_FIND) placeholder=(words::LR_FIND);
            a.lr-item href=(asked.link(&[], None)) aria-current=[overview.then_some("page")] {
                (icon("layout-dashboard")) (words::CT_OVERVIEW)
            }
            @for host in hosts {
                @if hosts.len() > 1 { p.lr-host { (host.machine.name) } }
                @for (stack, containers) in grouped(host) {
                    details.lr-stack open {
                        summary {
                            span.lr-stack-name { (stack.unwrap_or(words::LR_NO_STACK)) }
                            @if let Some(stack) = stack {
                                @let pick = Pick { machine: host.machine.id.clone(), name: stack.to_string() };
                                a.lr-all href=(asked.link(&asked.panes, Some(&pick))) aria-current=[(asked.stack.as_ref() == Some(&pick)).then_some("page")] {
                                    (words::LR_READ_ALL)
                                }
                            }
                            span.lr-count { (containers.len()) }
                        }
                        ul {
                            @for container in containers {
                                @let pick = Pick { machine: host.machine.id.clone(), name: container.name.clone() };
                                @let showing = asked.stack.is_none() && asked.panes.contains(&pick);
                                li data-lr-name=(container.name) {
                                    a.lr-item href=(asked.link(&asked.showing(&pick), None)) title=(container.name)
                                        aria-current=[showing.then_some("page")] {
                                        (dot(&container.state)) (container.name)
                                    }
                                    @if !showing && !(asked.panes.is_empty() && asked.stack.is_none()) {
                                        a.lm-beside href=(asked.link(&asked.beside(&pick), None))
                                            title=(words::LR_BESIDE) aria-label=(words::lr_beside(&container.name)) {
                                            (icon("plus"))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The Display menu: how the lines look and which are read, all as real form fields (so it
/// works without the script), and kept in this browser.
fn display_menu(ask: &LogsAsk) -> Markup {
    use ghostship_proto::logs::{STREAM_BOTH, STREAM_ERR, STREAM_OUT};
    let check = |name: &'static str, on: bool, label: &'static str| {
        let id = ["lr-opt-", name].concat();
        html! {
            div.choice {
                input #(id) type="checkbox" name=(name) value="1" checked[on] data-lr-opt=(name);
                label for=(id) { (label) }
            }
        }
    };
    let radios = |name: &'static str,
                  legend: &'static str,
                  picks: &[(&'static str, bool, &'static str)]| {
        html! {
            fieldset.lm-group {
                legend { (legend) }
                div.lm-radios {
                    @for (value, on, label) in picks {
                        @let id = ["lr-opt-", name, "-", value].concat();
                        div.choice {
                            input #(id) type="radio" name=(name) value=(value) checked[*on] data-lr-opt=(name);
                            label for=(id) { (label) }
                        }
                    }
                }
            }
        }
    };
    html! {
        details.ct-more.lm-display {
            summary.button.button-secondary.ct-icon-button title=(words::LR_DISPLAY) aria-label=(words::LR_DISPLAY) {
                (icon("sliders-horizontal"))
            }
            div.ct-more-list.lm-display-list {
                p.lr-cap { (words::LR_DISPLAY_LINES) }
                (check("times", ask.times, words::LR_SHOW_TIMES))
                (check("wrap", ask.wrap, words::LR_WRAP_LINES))
                (check("fold", ask.fold, words::LR_FOLD_LINES))
                (check("labels", ask.labels, words::LR_SHOW_STREAMS))
                (check("highlight", ask.highlight, words::LR_HIGHLIGHT_ERRORS))
                (check("compact", ask.compact, words::LR_COMPACT))
                (radios("style", words::LR_LINE_STYLE, &[
                    ("readable", !ask.raw, words::LR_STYLE_READABLE),
                    ("raw", ask.raw, words::LR_STYLE_RAW),
                ]))
                (radios("size", words::LR_TEXT_SIZE, &[
                    ("s", ask.size == 0, words::LR_SIZE_SMALL),
                    ("n", ask.size == 1, words::LR_SIZE_NORMAL),
                    ("l", ask.size == 2, words::LR_SIZE_LARGE),
                ]))
                p.lr-cap { (words::LR_DISPLAY_FILTER) }
                (radios("stream", words::LR_STREAMS_SHOW, &[
                    ("both", ask.stream == STREAM_BOTH, words::LR_STREAMS_BOTH),
                    ("out", ask.stream == STREAM_OUT, words::LR_STREAMS_OUT),
                    ("err", ask.stream == STREAM_ERR, words::LR_STREAMS_ERR),
                ]))
                (check("hide", ask.hide, words::LR_HIDE_MATCHES))
                p.lr-cap { (words::LR_DISPLAY_KEYS) }
                (check("keys", ask.keys, words::LR_KEYS_ON))
            }
        }
    }
}

/// One row of controls for every log on the page: the host, a search, how
/// far back, the levels, the look of the lines, following, and saving. The
/// form is sent as it stands (Apply, or Enter); with the script a choice
/// applies at once and the looks and following change without a new page.
fn toolbar(
    asked: &Asked,
    hosts: &[Machine],
    found: Option<usize>,
    downloads: &[(String, String)],
) -> Markup {
    let ask = &asked.ask;
    let zone = Ui::current().time_zone;
    let custom = |at: Option<i64>| {
        at.map(|at| crate::web::pages::container_logs::local_input(at, &zone))
            .unwrap_or_default()
    };
    let toggle = |name: &'static str, on: bool, label: &'static str, mark: Option<&'static str>| {
        html! {
            label.button.button-secondary.lm-toggle title=(label) {
                input.visually-hidden type="checkbox" name=(name) value="1" checked[on] data-lr-box=(name);
                @if let Some(mark) = mark {
                    span aria-hidden="true" { (mark) }
                    span.visually-hidden { (label) }
                } @else {
                    (label)
                }
            }
        }
    };
    html! {
        form.lr-tools.lm-tools method="get" action=(CONTAINERS_LOGS) aria-label=(words::LR_TOOLS) {
            input type="hidden" name="set" value="1";
            // The Display menu's choices are named in full, and kept in this browser.
            input type="hidden" name="display" value="1";
            input type="hidden" name="remember" value="1";
            (asked.carried())
            (hidden_field("lines", &ask.lines.to_string()))
            @if hosts.len() > 1 {
                label.visually-hidden for="lr-host" { (words::SECTION_HOST) }
                select #lr-host name="host" data-lr-auto {
                    option value="" selected[asked.host.is_none()] { (words::SECTION_ALL_HOSTS) }
                    @for machine in hosts {
                        option value=(machine.id) selected[asked.host.as_deref() == Some(machine.id.as_str())] { (machine.name) }
                    }
                }
            }
            label.visually-hidden for="logs-search" { (words::LOGS_SEARCH) }
            input.text-input #logs-search type="search" name="search" value=(ask.search)
                maxlength=(ghostship_proto::logs::MAX_CONTAINS) placeholder=(words::LR_SEARCH_HINT)
                autocomplete="off" spellcheck="false";
            @if let Some(found) = found {
                span.lm-count role="status" { (words::logs_found(found)) }
            }
            (toggle("regex", ask.regex, words::LOGS_REGEX, Some(words::LR_REGEX_MARK)))
            label.visually-hidden for="lr-window" { (words::LOGS_FROM) }
            select #lr-window name="window" data-lr-window {
                option value="" selected[ask.window.is_none() && ask.custom.is_none()] { (words::LOGS_FROM_LIVE) }
                @for window in Window::ALL {
                    option value=(window.key()) selected[ask.window == Some(window)] { (window.label()) }
                }
                option value="custom" selected[ask.custom.is_some()] { (words::LOGS_FROM_CUSTOM) }
            }
            span.lm-range data-lr-range {
                label.visually-hidden for="lr-from" { (words::LOGS_RANGE_FROM) }
                input.text-input #lr-from type="datetime-local" name="from" value=(custom(ask.custom.map(|(from, _)| from)));
                label.visually-hidden for="lr-to" { (words::LOGS_RANGE_TO) }
                input.text-input #lr-to type="datetime-local" name="to" value=(custom(ask.custom.and_then(|(_, to)| to)));
            }
            label.visually-hidden for="lr-level" { (words::LR_LEVELS) }
            select #lr-level name="level" data-lr-level {
                option value="" selected[asked.level.is_empty()] { (words::LR_LEVEL_ALL) }
                @for (word, _) in LEVELS {
                    option value=(word) selected[asked.level == word] { (words::lr_level(word)) }
                }
            }
            @if !ask.is_range() {
                button.button.button-secondary.lm-live type="button" data-lr-live aria-pressed="true" hidden {
                    span.ct-live-dot aria-hidden="true" {}
                    (words::LR_LIVE)
                }
            }
            (display_menu(ask))
            @match downloads {
                [] => {},
                [(_, href)] => {
                    a.button.button-secondary.ct-icon-button href=(href) download title=(words::LR_DOWNLOAD_SCREEN) aria-label=(words::LR_DOWNLOAD_SCREEN) {
                        (icon("download"))
                    }
                },
                several => {
                    details.ct-more.lm-download {
                        summary.button.button-secondary.ct-icon-button title=(words::LR_DOWNLOAD_SCREEN) aria-label=(words::LR_DOWNLOAD_SCREEN) {
                            (icon("download"))
                        }
                        ul.ct-more-list {
                            @for (name, href) in several {
                                li { a href=(href) download { (words::lr_download_one(name)) } }
                            }
                        }
                    }
                },
            }
            button.button.button-secondary type="submit" data-apply { (words::LOGS_APPLY) }
        }
    }
}

/// The address that saves one log as a text file, with what is on screen asked of it.
fn download_address(asked: &Asked, pick: &Pick) -> String {
    [
        MACHINES_CONTAINER_LOGS_TXT,
        "?id=",
        &pick.machine,
        "&name=",
        &pick.name,
        &asked.ask.query(),
    ]
    .concat()
}

fn list_class(asked: &Asked) -> String {
    let ask = &asked.ask;
    let mut class = crate::web::pages::container_logs::list_class(ask);
    // The Display menu's looks, as classes the script toggles too.
    let looks = [
        (!ask.labels, "lr-no-streams"),
        (!ask.highlight, "lr-plain"),
        (ask.compact, "lr-compact"),
        (ask.size == 0, "lr-size-s"),
        (ask.size == 2, "lr-size-l"),
    ];
    for (on, name) in looks {
        if on {
            class.push(' ');
            class.push_str(name);
        }
    }
    if let Some((_, only)) = LEVELS.iter().find(|(word, _)| *word == asked.level) {
        class.push(' ');
        class.push_str(only);
    }
    class
}

fn lines_source(pick: &Pick, ask: &LogsAsk) -> String {
    [
        ADMIN_MACHINES_LOGS_LINES,
        "?id=",
        &pick.machine,
        "&container=",
        &pick.name,
        if ask.raw {
            "&style=raw"
        } else {
            "&style=readable"
        },
        if ask.fold { "&fold=1" } else { "&fold=0" },
    ]
    .concat()
}

/// One container's last day, hour by hour: processor share and memory bytes.
fn history(rows: &[(f64, f64)]) -> (Vec<f64>, Vec<f64>) {
    rows.iter().copied().unzip()
}

fn figures(host: &Host, name: &str, past: &[(f64, f64)]) -> Markup {
    let usage = host
        .latest
        .as_ref()
        .and_then(|reading| reading.container_usage.iter().find(|one| one.name == name));
    let (cpu, memory) = history(past);
    html! {
        @if let Some(usage) = usage {
            span.lr-fig.lr-fig-net {
                (words::LR_NET)
                @if usage.network_missing {
                    b { (words::NETWORK_NOT_REPORTED) }
                } @else {
                    b { (icon("arrow-down")) (words::speed(usage.receive)) (icon("arrow-up")) (words::speed(usage.send)) }
                }
            }
            @if usage.disk_read.is_some() || usage.disk_write.is_some() {
                span.lr-fig.lr-fig-net {
                    (words::LR_DISK_SHORT)
                    b { (words::disk_io_line(usage.disk_read.unwrap_or(0), usage.disk_write.unwrap_or(0))) }
                }
            }
            span.lr-fig {
                (words::LR_CPU)
                b { (words::percent(f64::from(usage.cpu_percent))) }
                (spark(&cpu))
            }
            span.lr-fig {
                (words::LR_MEMORY)
                b { (words::size(i64::try_from(usage.memory_used).unwrap_or(i64::MAX))) }
                (spark(&memory))
            }
        }
    }
}

/// The pane's ⋯ menu: how the log looks, saving it, and the container.
fn menu(ui: &Ui, asked: &Asked, host: &Host, container: &ghostship_proto::Container) -> Markup {
    use crate::web::pages::container_page::{action_submit, actions_for, container_address};
    let machine = &host.machine;
    let name = container.name.as_str();
    let download = download_address(
        asked,
        &Pick {
            machine: machine.id.clone(),
            name: name.to_string(),
        },
    );
    let console = crate::web::pages::container_console::offered(machine, container).is_ok();
    let actions: Vec<ContainerAction> = actions_for(machine, container)
        .into_iter()
        .filter(|action| {
            matches!(
                action,
                ContainerAction::Start
                    | ContainerAction::Stop
                    | ContainerAction::Restart
                    | ContainerAction::Update
            )
        })
        .collect();
    html! {
        details.ct-more {
            summary.button.button-secondary.ct-icon-button title=(words::CT_MORE_LABEL) aria-label=(words::CT_MORE_LABEL) { (icon("ellipsis")) }
            ul.ct-more-list {
                li.lr-cap { (words::LR_LOG) }
                li { button type="button" data-lr="clear" hidden { (words::LR_CLEAR) } }
                li.lr-cap { (words::LR_SAVE) }
                li { a href=(download) download data-lr-key="download" { (words::LOGS_DOWNLOAD) } }
                li { button type="button" data-copy="log" hidden { (words::LR_COPY_LOG) } }
                li { button type="button" data-copy="link" hidden { (words::LR_COPY_LINK) } }
                li.lr-cap { (words::LR_CONTAINER) }
                @if let Some(newer) = host.newer.get(name) {
                    li.lr-note { (if *newer { words::LR_UPDATE_AVAILABLE } else { words::LR_NO_UPDATES }) }
                }
                li { a href=(container_address(&machine.id, name, Some("inspect"))) data-lr-key="details" { (words::LR_DETAILS) } }
                @if console {
                    li { a href=(crate::web::pages::container_console::console_address(&machine.id, name)) { (words::CONSOLE) } }
                }
                @for action in actions {
                    li {
                        form method="post" action=(ADMIN_MACHINES_ACTION) {
                            (hidden_field("id", &machine.id))
                            (hidden_field("container", name))
                            (hidden_field("action", action.word()))
                            (hidden_field("back", "container"))
                            (action_submit(ui, action, name, host.connected))
                        }
                    }
                }
            }
        }
    }
}

/// Everything a pane needs that the database or the host had to be asked for.
struct Read {
    pick: Pick,
    shown: Shown,
    past: Vec<(f64, f64)>,
}

/// One container's pane. `last` is the one a click on a name replaces.
fn pane(
    ui: &Ui,
    asked: &Asked,
    host: &Host,
    read: &Read,
    explanations: &[crate::log_help::Explanation],
    several_hosts: bool,
    last: bool,
) -> Markup {
    let pick = &read.pick;
    let Some(container) = host.machine.containers.iter().find(|c| c.name == pick.name) else {
        return html! {};
    };
    let several = asked.panes.len() > 1;
    html! {
        section.ct-box.lr-pane.lr-on[several && last] data-pane {
            div.ct-boxhead {
                (dot(&container.state))
                h2 title=(pick.name) { (pick.name) }
                @if several_hosts { span.lr-count { (host.machine.name) } }
                div.lr-figs { (figures(host, &pick.name, &read.past)) }
                span.ct-spacer {}
                (menu(ui, asked, host, container))
                @if several {
                    a.button.button-secondary.ct-icon-button href=(asked.link(&asked.without(pick), None))
                        title=(words::LR_CLOSE) aria-label=(words::lr_close(&pick.name)) {
                        (icon("x"))
                    }
                }
            }
            (lines(asked, pick, &read.shown, explanations))
        }
    }
}

/// A pane's lines, or why there are none.
fn lines(
    asked: &Asked,
    pick: &Pick,
    shown: &Shown,
    explanations: &[crate::log_help::Explanation],
) -> Markup {
    let ask = &asked.ask;
    let today = crate::web::now() - crate::web::now().rem_euclid(86_400);
    let marker = search_marker(&ask.search, ask.regex);
    html! {
        @match shown {
            Shown::NeedsUpdate => p.notice { (words::LOGS_SEARCH_UPDATE) },
            Shown::Follow(Err(answer)) | Shown::Range(Err(answer)) => {
                p.notice.notice-important role="status" { (words::answer(answer).1) }
            }
            Shown::Follow(Ok(found)) => {
                p.notice.notice-important data-stopped hidden role="status" { (words::LOGS_STOPPED) }
                @if found.is_empty() { p.lr-none { (words::LOGS_NONE) } }
                ol class=(list_class(asked)) data-source=(lines_source(pick, &asked.ask))
                    data-since=(found.iter().map(|line| line.at_ns).max().unwrap_or(0).to_string())
                    data-oldest=(found.iter().map(|line| line.at_ns).min().unwrap_or(0).to_string())
                    data-more=(if found.len() >= FIRST_PAGE { "1" } else { "0" })
                    data-help-summary=(words::LOG_HELP_SUMMARY) data-help-try=(words::LOG_HELP_TRY)
                    data-copy-line=(words::LR_COPY_LINE) data-copied-word=(words::LR_COPIED) {
                    @for entry in entries(found, ask.fold) {
                        (entry_item(&entry, None, ask, None, entry.at_ns / 1_000_000_000 < today, explanations))
                    }
                }
            }
            Shown::Range(Ok(found)) => {
                // The toolbar says how many were found; here only what needs saying.
                @if found.lines.is_empty() {
                    p.lr-none role="status" {
                        (words::logs_no_match(&ask.search, &ask.in_words(&Ui::current().time_zone)))
                    }
                } @else if found.cut {
                    p.lr-none role="status" { (words::logs_found_cut(found.lines.len())) }
                }
                @if let Some(counts) = &found.counts {
                    (crate::web::pages::container_logs::chart(
                        &asked.base(&asked.panes, None), ask, counts, &Ui::current().time_zone))
                }
                ol class=(list_class(asked)) {
                    @for entry in entries(&found.lines, ask.fold) {
                        (entry_item(&entry, None, ask, marker.as_ref(), true, explanations))
                    }
                }
            }
        }
    }
}

/// For each log read together: the time to ask older lines before, and whether there may be
/// any. The view keeps the newest lines of all the logs, so a quiet log's lines can be cut
/// away (`cutoff` is the oldest time kept): those are older than what is shown and must be
/// asked for, so its mark is taken from what the view holds, not from what was fetched.
fn older_marks(
    per: &[Vec<ghostship_proto::LogLine>],
    cutoff: Option<i64>,
) -> (Vec<i64>, Vec<bool>) {
    per.iter()
        .map(|lines| {
            let held = lines
                .iter()
                .map(|line| line.at_ns)
                .filter(|at| cutoff.is_none_or(|cut| *at >= cut))
                .min();
            let before = match (held, lines.iter().map(|line| line.at_ns).max()) {
                (Some(at), _) => at,
                // None of it is in the view: ask from after the newest, all of it is older.
                (None, Some(newest)) => newest.saturating_add(1),
                (None, None) => 0,
            };
            let hidden = lines.iter().any(|line| line.at_ns < before);
            (before, lines.len() >= FIRST_PAGE || hidden)
        })
        .unzip()
}

/// A whole stack's running containers, merged by time, each line named.
fn merged_pane(
    asked: &Asked,
    stack: &str,
    label_group: bool,
    picks: &[Pick],
    shown: &[Shown],
    explanations: &[crate::log_help::Explanation],
) -> Markup {
    let ask = &asked.ask;
    let mut per = Vec::new();
    let mut failed = Vec::new();
    for (pick, one) in picks.iter().zip(shown) {
        match one {
            Shown::Follow(Ok(lines)) => per.push(lines.clone()),
            Shown::Range(Ok(found)) => per.push(found.lines.clone()),
            Shown::Follow(Err(answer)) | Shown::Range(Err(answer)) => {
                failed.push((pick.name.clone(), words::answer(answer).1));
                per.push(Vec::new());
            }
            Shown::NeedsUpdate => per.push(Vec::new()),
        }
    }
    let most = usize::try_from(ask.lines).unwrap_or(usize::MAX);
    let all = crate::web::pages::merged_logs::merged(&per, ask.fold, most);
    let today = crate::web::now() - crate::web::now().rem_euclid(86_400);
    let marker = search_marker(&ask.search, ask.regex);
    let following = !ask.is_range();
    let sources: Vec<String> = picks
        .iter()
        .map(|pick| lines_source(pick, &asked.ask))
        .collect();
    let since: Vec<String> = per
        .iter()
        .map(|lines| {
            lines
                .iter()
                .map(|line| line.at_ns)
                .max()
                .unwrap_or(0)
                .to_string()
        })
        .collect();
    let cutoff = (all.len() >= most)
        .then(|| all.first().map(|tagged| tagged.entry.at_ns))
        .flatten();
    let (oldest, more) = older_marks(&per, cutoff);
    let oldest: Vec<String> = oldest.iter().map(i64::to_string).collect();
    let more: Vec<&str> = more
        .iter()
        .map(|more| if *more { "1" } else { "0" })
        .collect();
    let names: Vec<&str> = picks.iter().map(|pick| pick.name.as_str()).collect();
    let classes: Vec<String> = (0..picks.len())
        .map(|index| crate::web::logs_bits::source_class(index).to_string())
        .collect();
    html! {
        section.ct-box.lr-pane data-pane {
            div.ct-boxhead {
                h2 { @if label_group { (words::lr_group_title(stack, picks.len())) } @else { (words::lr_stack_title(stack, picks.len())) } }
                span.ct-spacer {}
                button.button.button-secondary type="button" data-copy="log" hidden { (words::LR_COPY_LOG) }
                a.button.button-secondary.ct-icon-button href=(asked.link(&asked.panes, None))
                    title=(words::LR_CLOSE) aria-label=(words::lr_close(stack)) {
                    (icon("x"))
                }
            }
            @for (name, why) in &failed {
                p.notice.notice-important role="status" { (name) (words::COLON) (why) }
            }
            p.notice.notice-important data-stopped hidden role="status" { (words::LOGS_STOPPED) }
            @if all.is_empty() { p.lr-none { (words::LOGS_NONE) } }
            ol class=(list_class(asked))
                data-source=[following.then(|| sources.join(words::SPACE))]
                data-since=[following.then(|| since.join(words::SPACE))]
                data-oldest=[following.then(|| oldest.join(words::SPACE))]
                data-more=[following.then(|| more.join(words::SPACE))]
                data-names=(names.join(words::SPACE))
                data-classes=(classes.join("|"))
                data-help-summary=(words::LOG_HELP_SUMMARY) data-help-try=(words::LOG_HELP_TRY)
                    data-copy-line=(words::LR_COPY_LINE) data-copied-word=(words::LR_COPIED) {
                @for tagged in &all {
                    @let name = names.get(tagged.source).copied().unwrap_or_default();
                    (entry_item(&tagged.entry, Some((tagged.source, name)), ask, marker.as_ref(),
                        ask.is_range() || tagged.entry.at_ns / 1_000_000_000 < today, explanations))
                }
            }
        }
    }
}

/// A row of the overview's table.
struct Row<'a> {
    host: &'a Host,
    container: &'a ghostship_proto::Container,
    created: Option<i64>,
    cpu: Option<f64>,
    memory: Option<f64>,
    past: (Vec<f64>, Vec<f64>),
}

fn average(values: &[f64]) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    let count = values.len() as f64;
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / count)
}

/// Bytes as a whole number: an average of counts is within its range.
#[allow(clippy::cast_possible_truncation)]
fn whole(bytes: f64) -> i64 {
    bytes as i64
}

#[allow(clippy::cast_precision_loss)]
fn memory_series(readings: &[Reading]) -> Vec<f64> {
    readings.iter().map(|r| r.memory_used as f64).collect()
}

/// Each host's figures, then its running containers over the last day.
async fn overview(context: &Context, asked: &Asked, hosts: &[Host]) -> Markup {
    let now = crate::web::now();
    let ids: Vec<String> = hosts.iter().map(|host| host.machine.id.clone()).collect();
    let (past, hours, created) = context
        .state
        .db
        .read(move |db| {
            let mut past = Vec::new();
            let mut hours = Vec::new();
            let mut created = std::collections::HashMap::new();
            for id in &ids {
                past.push(machines::usage::last_day(db, id, now)?);
                hours.push(machines::readings_thinned(db, id, now - 3600, 60)?);
                if let Some(inventory) = machines::inventory::get(db, id)? {
                    for container in inventory.containers {
                        created.insert((id.clone(), container.name), container.created);
                    }
                }
            }
            Ok::<_, rusqlite::Error>((past, hours, created))
        })
        .await
        .unwrap_or_default();
    let mut rows = Vec::new();
    for (index, host) in hosts.iter().enumerate() {
        for container in &host.machine.containers {
            if container.state != "running" || !words::container_name_ok(&container.name) {
                continue;
            }
            let day = past
                .get(index)
                .and_then(|named| named.get(&container.name))
                .map(|rows| history(rows))
                .unwrap_or_default();
            rows.push(Row {
                host,
                container,
                created: created
                    .get(&(host.machine.id.clone(), container.name.clone()))
                    .copied()
                    .filter(|at| *at > 0),
                cpu: average(&day.0),
                memory: average(&day.1),
                past: day,
            });
        }
    }
    let sort = context.query.get("sort").unwrap_or("");
    let down = context.query.get("dir") == Some(words::CT_DIR_DOWN_KEY);
    rows.sort_by(|a, b| {
        let order = match sort {
            "created" => a.created.cmp(&b.created),
            "cpu" => a.cpu.unwrap_or(0.0).total_cmp(&b.cpu.unwrap_or(0.0)),
            "memory" => a.memory.unwrap_or(0.0).total_cmp(&b.memory.unwrap_or(0.0)),
            _ => a.container.name.cmp(&b.container.name),
        };
        if down { order.reverse() } else { order }
    });
    let head = |key: &str, label: &str, number: bool| {
        let chosen = sort == key || (sort.is_empty() && key == "name");
        let mut address = asked.link(&[], None);
        address.push(if address.contains('?') { '&' } else { '?' });
        address.push_str("sort=");
        address.push_str(key);
        if chosen && !down {
            address.push_str("&dir=");
            address.push_str(words::CT_DIR_DOWN_KEY);
        }
        let order = chosen.then_some(if down { "descending" } else { "ascending" });
        html! {
            th scope="col" class=[number.then_some("cell-number")] aria-sort=[order] {
                a href=(address) { (label) }
            }
        }
    };
    html! {
        div.lr-hosts {
            @for (index, host) in hosts.iter().enumerate() {
                @let series = hours.get(index);
                @let cpu: Vec<f64> = series.map(|list| list.iter().map(|r| r.cpu).collect()).unwrap_or_default();
                @let memory = series.map(|list| memory_series(list)).unwrap_or_default();
                section.ct-box.lr-tile {
                    h2 { (host.machine.name) }
                    p.lr-count { (words::lr_containers(host.machine.containers.len())) }
                    @if let Some(latest) = &host.latest {
                        span.lr-fig { (words::LR_CPU) b { (words::percent(latest.cpu)) } (spark(&cpu)) }
                        span.lr-fig { (words::LR_MEMORY) b { (words::size(latest.memory_used)) } (spark(&memory)) }
                    }
                }
            }
        }
        section.ct-box {
            div.ct-boxhead { h2 { (words::SECTION_TITLE) } span.lr-count { (rows.len()) } }
            div.ct-scroll {
                table.machine-table.container-table.ct-list {
                    thead {
                        tr {
                            (head("name", words::LR_NAME, false))
                            @if hosts.len() > 1 { th scope="col" { (words::LR_HOST) } }
                            (head("created", words::LR_CREATED, false))
                            (head("cpu", words::LR_AVERAGE_CPU, true))
                            (head("memory", words::LR_AVERAGE_MEMORY, true))
                            th scope="col" { (words::LR_NETWORK) }
                            th scope="col" { (words::LR_DISK) }
                        }
                    }
                    tbody {
                        @for row in &rows {
                            @let pick = Pick { machine: row.host.machine.id.clone(), name: row.container.name.clone() };
                            @let usage = row.host.latest.as_ref().and_then(|r| r.container_usage.iter().find(|u| u.name == pick.name));
                            tr {
                                th scope="row" {
                                    (dot(&row.container.state))
                                    a href=(asked.link(std::slice::from_ref(&pick), None)) { (pick.name) }
                                }
                                @if hosts.len() > 1 { td { (row.host.machine.name) } }
                                td { @if let Some(at) = row.created { (words::ct_age(now - at)) } }
                                td.cell-number {
                                    (spark(&row.past.0))
                                    @if let Some(cpu) = row.cpu { (words::percent(cpu)) }
                                }
                                td.cell-number {
                                    (spark(&row.past.1))
                                    @if let Some(memory) = row.memory { (words::size(whole(memory))) }
                                }
                                td {
                                    @if let Some(usage) = usage {
                                        @if usage.network_missing {
                                            (words::NETWORK_NOT_REPORTED)
                                        } @else {
                                            (icon("arrow-down")) (words::speed(usage.receive))
                                            (icon("arrow-up")) (words::speed(usage.send))
                                        }
                                    }
                                }
                                td {
                                    @if let Some((read, write)) = usage.and_then(|u| u.disk_read.or(u.disk_write).map(|_| (u.disk_read.unwrap_or(0), u.disk_write.unwrap_or(0)))) {
                                        (words::disk_io_line(read, write))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The hosts whose logs this admin may read: logs allowed there, and not the
/// Admin's own host for a Co-Admin (#211).
async fn readable(context: &Context, who: &TwoStepAdminSession) -> Vec<Host> {
    let mut hosts = Vec::new();
    for machine in section::host_list(context).await {
        if !machine.allowed.iter().any(|word| word == "logs")
            || crate::web::pages::admin_machines::owners_machine_for_co_admin(
                context,
                who.account_id(),
                &machine.id,
            )
            .await
            .unwrap_or(true)
        {
            continue;
        }
        let id = machine.id.clone();
        let (latest, stacks, newer) = context
            .state
            .db
            .read(move |db| {
                let mut stacks = BTreeMap::new();
                let mut newer = BTreeMap::new();
                if let Some(inventory) = machines::inventory::get(db, &id)? {
                    for container in inventory.containers {
                        let known = inventory
                            .images
                            .iter()
                            .find(|row| {
                                !container.image_id.is_empty() && row.id == container.image_id
                            })
                            .and_then(|row| row.newer);
                        if let Some(known) = known {
                            newer.insert(container.name.clone(), known);
                        }
                        if let Some(project) = container.project {
                            stacks.insert(container.name, project);
                        }
                    }
                }
                Ok::<_, rusqlite::Error>((machines::latest(db, &id)?, stacks, newer))
            })
            .await
            .unwrap_or_default();
        let mut stacks = stacks;
        let label_groups = add_label_groups(&machine.containers, &mut stacks);
        let connected = machines::Hub::new(context.state.db.clone()).is_connected(&machine.id);
        hosts.push(Host {
            connected,
            machine,
            latest,
            stacks,
            label_groups,
            newer,
        });
    }
    hosts
}

/// `GET /containers/logs`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    // The screen's own form (not a link) says to keep its Display choices in this browser.
    let remember = (context.query.get("remember") == Some("1")
        && context.query.get("display") == Some("1"))
    .then(|| LogsAsk::parse(&context.query).view());
    let exposure = match remember {
        Some(_) => context.state.auth.exposure().await.ok(),
        None => None,
    };
    let response = screen(who, context).await;
    match (remember, exposure) {
        (Some(view), Some(exposure)) => crate::web::pages::common::with_cookie(
            response,
            &crate::web::logs_view::cookie(exposure, view),
        ),
        _ => response,
    }
}

async fn screen(who: TwoStepAdminSession, context: Context) -> Response {
    if let Some(answer) = crate::web::pages::pair_first::needs(&context, Some("containers")).await {
        return answer;
    }
    let mut asked = Asked::read(&context);
    let all_hosts = section::host_list(&context).await;
    if asked
        .host
        .as_ref()
        .is_some_and(|id| !all_hosts.iter().any(|machine| machine.id == *id))
    {
        asked.host = None;
    }
    let mut hosts = readable(&context, &who).await;
    // Only what is there and may be read; an old or made-up name shows the overview.
    let known = |pick: &Option<Pick>| {
        pick.clone().filter(|pick| {
            words::container_name_ok(&pick.name)
                && hosts.iter().any(|host| {
                    host.machine.id == pick.machine
                        && host.machine.containers.iter().any(|c| c.name == pick.name)
                })
        })
    };
    asked
        .panes
        .retain(|pick| known(&Some(pick.clone())).is_some());
    let stack_picks: Vec<Pick> = asked
        .stack
        .iter()
        .flat_map(|stack| {
            hosts
                .iter()
                .filter(|host| host.machine.id == stack.machine)
                .flat_map(|host| {
                    host.machine
                        .containers
                        .iter()
                        .filter(|c| words::container_name_ok(&c.name))
                        .filter(|c| host.stacks.get(&c.name) == Some(&stack.name))
                        .map(|c| Pick {
                            machine: host.machine.id.clone(),
                            name: c.name.clone(),
                        })
                })
        })
        .take(crate::web::pages::merged_logs::MAX_MERGED)
        .collect();
    if stack_picks.is_empty() {
        asked.stack = None;
    }

    // What to read: the stack, or the logs side by side.
    let wanted: Vec<Pick> = if asked.stack.is_some() {
        stack_picks.clone()
    } else {
        asked.panes.clone()
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let now = crate::web::now();
    let mut reads = Vec::new();
    // One at a time: Ghostship reads one log at a time.
    for pick in wanted {
        let Some(host) = hosts.iter().find(|host| host.machine.id == pick.machine) else {
            continue;
        };
        note(&context, &who, &host.machine, words::logs_log(&pick.name)).await;
        let shown = ask_machine(&hub, &host.machine, &pick.name, &asked.ask, now).await;
        let (id, name) = (pick.machine.clone(), pick.name.clone());
        let past = context
            .state
            .db
            .read(move |db| {
                Ok::<_, rusqlite::Error>(
                    machines::usage::last_day(db, &id, now)?
                        .remove(&name)
                        .unwrap_or_default(),
                )
            })
            .await
            .unwrap_or_default();
        reads.push(Read { pick, shown, past });
    }
    let explanations = context
        .state
        .db
        .read(crate::log_help::all)
        .await
        .unwrap_or_else(|_| crate::log_help::built_in().to_vec());

    if let Some(id) = &asked.host {
        // The side list and overview follow the picked host; open panes stay.
        let kept: Vec<String> = reads.iter().map(|read| read.pick.machine.clone()).collect();
        hosts.retain(|host| host.machine.id == *id || kept.contains(&host.machine.id));
    }
    let listed: Vec<Host> = hosts;
    let ui = Ui::current();
    let several = listed.len() > 1;
    // How many lines were found, when a search or a time was asked for.
    let found = {
        let counts: Vec<usize> = reads
            .iter()
            .filter_map(|read| match &read.shown {
                Shown::Range(Ok(found)) => Some(found.lines.len()),
                _ => None,
            })
            .collect();
        (!counts.is_empty()).then(|| counts.iter().sum())
    };
    // What the download button saves: each log on screen.
    let downloads: Vec<(String, String)> = reads
        .iter()
        .map(|read| (read.pick.name.clone(), download_address(&asked, &read.pick)))
        .collect();
    let label_group = asked.stack.as_ref().is_some_and(|stack| {
        listed
            .iter()
            .any(|host| host.machine.id == stack.machine && host.label_groups.contains(&stack.name))
    });
    let main = if let Some(stack) = &asked.stack {
        let shown: Vec<Shown> = reads.into_iter().map(|read| read.shown).collect();
        html! {
            (toolbar(&asked, &all_hosts, found, &downloads))
            (crate::web::pages::container_logs::steps(&asked.base(&[], asked.stack.as_ref()), &asked.ask, now))
            div.lr-panes.lr-n1 { (merged_pane(&asked, &stack.name, label_group, &stack_picks, &shown, &explanations)) }
        }
    } else if !asked.panes.is_empty() {
        html! {
            (toolbar(&asked, &all_hosts, found, &downloads))
            (crate::web::pages::container_logs::steps(&asked.base(&asked.panes, None), &asked.ask, now))
            div.lr-panes.{ "lr-n" (reads.len()) } {
                @for (index, read) in reads.iter().enumerate() {
                    @if let Some(host) = listed.iter().find(|host| host.machine.id == read.pick.machine) {
                        (pane(&ui, &asked, host, read, &explanations, several, index + 1 == reads.len()))
                    }
                }
            }
        }
    } else {
        overview(&context, &asked, &listed).await
    };
    let body = html! {
        @if listed.is_empty() {
            p.notice role="note" { (words::LOGS_OFF) }
        } @else {
            div.lr {
                (side(&asked, &listed))
                div.lr-main { (main) }
            }
            script src=(crate::web::assets::MACHINE_LOGS_SCRIPT_PATH) defer {}
        }
    };
    let counts = section::counts(&context, &all_hosts, asked.host.as_deref());
    let framed = section::frame(
        section::Part::Logs,
        asked.host.as_deref(),
        &all_hosts,
        counts,
        body,
    );
    let title = crate::web::ui::tab_title(&ui, words::SECTION_LOGS, words::SECTION_TITLE);
    page_titled(&ui, &title, false, framed)
}

#[cfg(test)]
#[path = "../containers_logs_tests.rs"]
mod tests;
