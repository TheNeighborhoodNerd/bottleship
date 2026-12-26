//! The Containers section (0.0.5): its own menu item, the one home for the
//! containers on every host and what they use. Hosts are the machines with
//! a Ghostship; Containers are the workloads on them.
//!
//! `/containers?part=…&host=…`. The list, Stacks, Logs (pick containers)
//! and Map are drawn here and only show, so a password is enough. Images,
//! Volumes, Networks and Engine belong to one host and are its own pages
//! (two-step, `machine_storage`), drawn inside this section's frame when
//! the address says `in=section`; so is the merged log view.
//!
//! `/containers?host=<id>` is a stable address: the host page's
//! Containers shortcut and old links forward to it.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::db::Db;
use crate::machines::{self, Machine, Reading, words};
use crate::web::form::percent_encode;
use crate::web::pages::common::{
    ADMIN_MACHINES_ACTION, ADMIN_MACHINES_BULK, ADMIN_MACHINES_CHANGE, ADMIN_MACHINES_CONSOLE,
    ADMIN_MACHINES_CONTAINER_NEW, ADMIN_MACHINES_IMAGE, ADMIN_MACHINES_POD, ADMIN_MACHINES_PRUNE,
    ADMIN_MACHINES_RECREATE, ADMIN_MACHINES_REVEAL, ADMIN_MACHINES_STORAGE_CREATE, ADMIN_STACK,
    CONTAINERS, CONTAINERS_CHANGES, CONTAINERS_LOGS, CONTAINERS_TEMPLATES, MACHINES, MACHINES_BULK,
    MACHINES_CONTAINER, MACHINES_LOGS_MERGED, MACHINES_LOGS_MERGED_ZIP, MACHINES_STORAGE, redirect,
    server_error,
};
use crate::web::pages::machine_storage::{self, storage_address};
use crate::web::pages::machines_tabs::{Tab, tab_address};
use crate::web::pages::view::ACCOUNT_VIEW;
use crate::web::pages::{machines_all, machines_stacks};
use crate::web::text::Text;
use crate::web::ui::{Ui, page_titled};
use crate::web::{Context, now};

/// A reading this old is not live (as on the Hosts page).
const LIVE_WITHIN: i64 = 120;

/// The query field that keeps a host's own pages inside this section.
pub const IN_SECTION: &str = "in=section";

/// The section's parts, in the order of its tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Overview,
    Containers,
    Stacks,
    Images,
    Volumes,
    Networks,
    Events,
    Logs,
    Map,
    Templates,
    Engine,
}

impl Part {
    pub const ALL: [Part; 11] = [
        Part::Overview,
        Part::Containers,
        Part::Stacks,
        Part::Images,
        Part::Volumes,
        Part::Networks,
        Part::Events,
        Part::Logs,
        Part::Map,
        Part::Templates,
        Part::Engine,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Part::Overview => "overview",
            Part::Containers => "containers",
            Part::Stacks => "stacks",
            Part::Images => "images",
            Part::Volumes => "volumes",
            Part::Networks => "networks",
            Part::Events => "events",
            Part::Logs => "logs",
            Part::Map => "map",
            Part::Templates => "templates",
            Part::Engine => "engine",
        }
    }

    /// Anything not understood is the list.
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|part| part.key() == key)
            .unwrap_or(Part::Containers)
    }

    pub fn name(self) -> &'static str {
        match self {
            Part::Overview => words::CT_OVERVIEW,
            Part::Containers => words::ALL_TAB_CONTAINERS,
            Part::Stacks => words::ALL_TAB_STACKS,
            Part::Images => words::STORAGE_IMAGES,
            Part::Volumes => words::STORAGE_VOLUMES,
            Part::Networks => words::STORAGE_NETWORKS,
            Part::Events => words::EVENTS_PART,
            Part::Logs => words::SECTION_LOGS,
            Part::Map => words::SECTION_MAP,
            Part::Templates => words::CT_MENU_TEMPLATES,
            Part::Engine => words::ENGINE_PART,
        }
    }

    /// The host page this part is, when it is one.
    pub fn storage(self) -> Option<machine_storage::Part> {
        match self {
            Part::Images => Some(machine_storage::Part::Images),
            Part::Volumes => Some(machine_storage::Part::Volumes),
            Part::Networks => Some(machine_storage::Part::Networks),
            Part::Events => Some(machine_storage::Part::Events),
            Part::Engine => Some(machine_storage::Part::Engine),
            _ => None,
        }
    }

    /// The section's part for a host page's part.
    pub fn from_storage(part: machine_storage::Part) -> Self {
        Self::ALL
            .into_iter()
            .find(|mine| mine.storage() == Some(part))
            .unwrap_or(Part::Containers)
    }

    /// Whether the part shows one host at a time.
    pub fn one_host(self) -> bool {
        self.storage().is_some() || self == Part::Logs
    }
}

/// This section's address for a part, with the host picked (if any).
pub fn address(part: Part, host: Option<&str>) -> String {
    let mut address = [CONTAINERS, "?part=", part.key()].concat();
    if let Some(host) = host {
        address.push_str("&host=");
        address.push_str(&percent_encode(host));
    }
    address
}

/// The address that shows this list as it is now, with its filters and page,
/// for the way back from what is done to it. From a page that isn't the
/// section's own (a host's page): the section's list of that host.
pub fn list_address(here: &str, host: Option<&str>) -> String {
    match here.split_once('?') {
        Some((CONTAINERS, query)) => {
            let kept: Vec<&str> = query
                .split('&')
                .filter(|pair| !pair.starts_with("answer=") && !pair.starts_with("all="))
                .collect();
            [CONTAINERS, "?", &kept.join("&")].concat()
        }
        _ => address(Part::Containers, host),
    }
}

/// A host page's address kept inside this section.
pub fn inside(address: &str) -> String {
    let join = if address.contains('?') { "&" } else { "?" };
    [address, join, IN_SECTION].concat()
}

/// Whether the page was opened from this section.
pub fn is_inside(context: &Context) -> bool {
    context.query.get("in") == Some("section")
}

/// What the hosts report, for the numbers in the menu; `None` where none has said.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counts {
    pub containers: Option<usize>,
    pub images: Option<usize>,
    pub volumes: Option<usize>,
    pub networks: Option<usize>,
    /// Paired hosts.
    pub hosts: Option<usize>,
}

/// The menu's numbers for the hosts shown. Images, volumes and networks come
/// from each host's last storage answer, only read from the cache; a missing
/// or old one is asked for in the background for the next page.
pub fn counts(context: &Context, hosts: &[Machine], host: Option<&str>) -> Counts {
    counts_from(&context.state.db, hosts, host, true)
}

/// The hosts being asked for their storage now, by data folder and host: one
/// question at a time each, however many pages want the numbers.
static ASKING: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<(std::path::PathBuf, String)>>,
> = std::sync::LazyLock::new(Default::default);

fn asking()
-> std::sync::MutexGuard<'static, std::collections::HashSet<(std::path::PathBuf, String)>> {
    ASKING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `ask`: whether a missing or old answer is asked for. Not for a page under
/// another address: an update's page is fetched every second, and each
/// question takes one of the two places Ghostship has for such reads.
fn counts_from(db: &Db, hosts: &[Machine], host: Option<&str>, ask: bool) -> Counts {
    let hub = machines::Hub::new(db.clone());
    let mut counts = Counts {
        containers: Some(0),
        hosts: Some(hosts.len()),
        ..Counts::default()
    };
    let add = |total: &mut Option<usize>, more: usize| *total = Some(total.unwrap_or(0) + more);
    for machine in hosts
        .iter()
        .filter(|machine| host.is_none_or(|id| machine.id == id))
    {
        add(&mut counts.containers, machine.containers.len());
        if !machine.allowed.iter().any(|word| word == "containers")
            || !machine
                .features
                .iter()
                .any(|word| word == ghostship_proto::storage::FEATURE_STORAGE)
        {
            continue;
        }
        let kept = hub.storage_kept(&machine.id);
        if let Some((storage, _)) = &kept {
            add(&mut counts.images, storage.images.len());
            add(&mut counts.volumes, storage.volumes.len());
            add(&mut counts.networks, storage.networks.len());
        }
        if ask && kept.is_none_or(|(_, fresh)| !fresh) {
            let key = (db.data_dir().to_path_buf(), machine.id.clone());
            if asking().insert(key.clone()) {
                let (warm, id) = (hub.clone(), machine.id.clone());
                tokio::spawn(async move {
                    let _ = warm.storage(&id).await;
                    asking().remove(&key);
                });
            }
        }
    }
    counts
}

/// The part of the section a page belongs to when its address isn't one of
/// the section's own: a container action's run page, a stack's pages, the
/// forms under `/admin/machines`. `None`: the page is about something else.
/// The main menu and the side menu both go by this.
pub fn part_of(path: &str) -> Option<Part> {
    let under = |page: &str| {
        path == page
            || path
                .strip_prefix(page)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    if under(ADMIN_STACK) {
        return Some(Part::Stacks);
    }
    let containers = [
        MACHINES_BULK,
        MACHINES_CONTAINER,
        ADMIN_MACHINES_BULK,
        ADMIN_MACHINES_ACTION,
        ADMIN_MACHINES_CHANGE,
        ADMIN_MACHINES_RECREATE,
        ADMIN_MACHINES_CONTAINER_NEW,
        ADMIN_MACHINES_CONSOLE,
        ADMIN_MACHINES_REVEAL,
        ADMIN_MACHINES_POD,
        CONTAINERS_CHANGES,
    ];
    if containers.into_iter().any(under) {
        Some(Part::Containers)
    } else if under(ADMIN_MACHINES_IMAGE) || under(ADMIN_MACHINES_PRUNE) || under(MACHINES_STORAGE)
    {
        Some(Part::Images)
    } else if under(ADMIN_MACHINES_STORAGE_CREATE) {
        Some(Part::Volumes)
    } else if under(MACHINES_LOGS_MERGED) || under(MACHINES_LOGS_MERGED_ZIP) {
        Some(Part::Logs)
    } else {
        None
    }
}

/// The side menu drawn beside a container page that doesn't draw its own
/// (the shell reads it; [`beside`] draws it).
#[derive(Debug, Clone)]
pub struct Beside {
    part: Part,
    host: Option<String>,
    counts: Counts,
}

/// What [`beside`] needs for the page at `path`, or `None` for a page that
/// isn't a container page or already has the menu.
pub async fn beside_for(db: &Db, path: &str, query: &str) -> Option<Beside> {
    let part = part_of(path)?;
    let query = crate::web::form::FormAnswers::parse(query);
    // One container's page, and a page opened from the section, draw it.
    if path == MACHINES_CONTAINER || query.get("in") == Some("section") {
        return None;
    }
    let asked = ["id", "machine", "host"]
        .into_iter()
        .find_map(|field| query.get(field));
    // A run page says its hosts only in the run it shows.
    let run = query
        .get("run")
        .and_then(|token| crate::machines::bulk::get(token, now()));
    let ran_on = run.as_ref().and_then(|run| {
        let (first, ..) = run.items.first()?;
        run.items
            .iter()
            .all(|(machine, ..)| machine == first)
            .then_some(first.as_str())
    });
    let asked = asked.or(ran_on).map(str::to_string);
    let hosts: Vec<Machine> = db
        .read(machines::list)
        .await
        .ok()?
        .into_iter()
        .filter(|machine| machine.paired)
        .collect();
    let host = asked.filter(|id| hosts.iter().any(|machine| &machine.id == id));
    let counts = counts_from(db, &hosts, host.as_deref(), false);
    Some(Beside { part, host, counts })
}

/// A container page with the section's menu down the left.
pub fn beside(side: &Beside, main: Markup) -> Markup {
    html! {
        div.containers-section {
            div.ct-frame.ct-beside {
                (menu(side.part, side.host.as_deref(), side.counts))
                div.ct-main { (main) }
            }
        }
    }
}

/// The section's parts down the left; every one is an address that already
/// exists. With a host picked, Hosts opens that host's page.
pub fn menu(current: Part, host: Option<&str>, counts: Counts) -> Markup {
    let item = |href: String, icon: &str, label: &str, count: Option<usize>, current: bool| {
        html! {
            li {
                a href=(href) title=(label) aria-current=[current.then_some("page")] {
                    (crate::web::shell::icon(icon))
                    span.ct-menu-label { (label) }
                    @if let Some(count) = count { span.ct-count { (count) } }
                }
            }
        }
    };
    let part = |part: Part, icon: &str, count: Option<usize>| {
        item(
            address(part, host),
            icon,
            part.name(),
            count,
            part == current,
        )
    };
    let host_page = match host {
        Some(id) => tab_address(id, Tab::Overview),
        None => MACHINES.to_string(),
    };
    // Open with the words, or folded to the icons: this browser's own choice,
    // the way the main menu does it. Every link keeps its words as its title
    // and as text for readers, so the icons alone still say what they are.
    let ui = Ui::current();
    let folded = ui.shell.section_folded;
    let fold_words = ui.t(if folded {
        Text::ShellUnfoldMenu
    } else {
        Text::ShellFoldMenu
    });
    let other_words = ui.t(if folded {
        Text::ShellFoldMenu
    } else {
        Text::ShellUnfoldMenu
    });
    html! {
        nav.ct-menu.ct-menu-folded[folded] aria-label=(words::CT_MENU_NAV) {
            form.ct-fold-form method="post" action=(ACCOUNT_VIEW) novalidate {
                input type="hidden" name="ctfold" value=(if folded { "0" } else { "1" });
                input type="hidden" name="back" value=(&*ui.here);
                button.icon-button type="submit" title=(fold_words) aria-label=(fold_words)
                    data-other-label=(other_words) {
                    (crate::web::shell::icon("panel-left"))
                }
            }
            ul {
                (part(Part::Overview, "layout-dashboard", None))
                (part(Part::Containers, "box", counts.containers))
                (part(Part::Images, "image", counts.images))
                (part(Part::Networks, "network", counts.networks))
                (part(Part::Volumes, "hard-drive", counts.volumes))
                (part(Part::Logs, "file-text", None))
                (part(Part::Map, "globe", None))
            }
            p.ct-menu-group { (words::CT_MENU_BUILD) }
            ul {
                (part(Part::Stacks, "layout-grid", None))
                (part(Part::Templates, "app-window", None))
                (part(Part::Events, "history", None))
            }
            p.ct-menu-group { (words::CT_MENU_ENGINE) }
            ul {
                (item(host_page, "server", words::ALL_TAB_MACHINES, counts.hosts, false))
                (part(Part::Engine, "cpu", None))
            }
        }
    }
}

/// [`frame`] for a page that isn't one of `/containers`' own: it reads the
/// hosts itself.
pub async fn framed(context: &Context, current: Part, host: Option<&str>, body: Markup) -> Markup {
    let hosts = host_list(context).await;
    let counts = counts(context, &hosts, host);
    frame(current, host, &hosts, counts, body)
}

/// A page of the section: its heading and the host picker across the top,
/// the parts down the left, the page beside them.
pub fn frame(
    current: Part,
    host: Option<&str>,
    hosts: &[Machine],
    counts: Counts,
    body: Markup,
) -> Markup {
    use crate::web::pieces::tabs;
    let mut choices = vec![tabs::Choice {
        href: address(current, None),
        label: words::SECTION_ALL_HOSTS,
        count: None,
        chosen: host.is_none(),
    }];
    choices.extend(hosts.iter().map(|machine| tabs::Choice {
        href: address(current, Some(&machine.id)),
        label: &machine.name,
        count: None,
        chosen: host == Some(machine.id.as_str()),
    }));
    html! {
        div.containers-section {
            div.ct-title {
                h1 { (words::SECTION_TITLE) }
                (tabs::choice(words::SECTION_HOST, &choices))
            }
            div.ct-frame {
                (menu(current, host, counts))
                div.ct-main { (body) }
            }
        }
    }
}

/// The paired hosts and their last readings.
#[allow(clippy::result_large_err)]
async fn hosts(context: &Context) -> Result<Vec<(Machine, Option<Reading>)>, Response> {
    context
        .state
        .db
        .read(|db| {
            let mut rows = Vec::new();
            for machine in machines::list(db)? {
                if machine.paired {
                    let latest = machines::latest(db, &machine.id)?;
                    rows.push((machine, latest));
                }
            }
            Ok::<_, rusqlite::Error>(rows)
        })
        .await
        .map_err(|error| server_error(crate::auth::AuthError::Db(error)))
}

/// Only the paired hosts, for a frame drawn on a host's own page.
pub async fn host_list(context: &Context) -> Vec<Machine> {
    hosts(context)
        .await
        .map(|rows| rows.into_iter().map(|(machine, _)| machine).collect())
        .unwrap_or_default()
}

/// `GET /containers`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    // Until a paired machine gives this page, it says how to pair.
    if let Some(answer) = crate::web::pages::pair_first::needs(&context, Some("containers")).await {
        return answer;
    }
    let part = Part::from_key(context.query.get("part").unwrap_or(""));
    let found = match hosts(&context).await {
        Ok(found) => found,
        Err(answer) => return answer,
    };
    let machine_list: Vec<Machine> = found.iter().map(|(machine, _)| machine.clone()).collect();
    let picked = context
        .query
        .get("host")
        .filter(|id| machine_list.iter().any(|machine| machine.id == *id))
        .map(str::to_string);
    // A part shown one host at a time, with one host only: that host.
    let host = picked.or_else(|| {
        (part.one_host() && machine_list.len() == 1).then(|| machine_list[0].id.clone())
    });
    if let (Some(id), Some(storage)) = (&host, part.storage()) {
        return redirect(&storage_address(id, storage));
    }
    // The log viewer is its own page: reading logs needs two-step.
    if part == Part::Logs {
        return redirect(&match &host {
            Some(id) => [CONTAINERS_LOGS, "?host=", &percent_encode(id)].concat(),
            None => CONTAINERS_LOGS.to_string(),
        });
    }
    // Templates is the Add an app page, drawn inside this frame.
    if part == Part::Templates {
        return redirect(&match &host {
            Some(id) => [CONTAINERS_TEMPLATES, "?machine=", &percent_encode(id)].concat(),
            None => CONTAINERS_TEMPLATES.to_string(),
        });
    }
    let ui = Ui::current();
    let shown: Vec<(Machine, Option<Reading>)> = found
        .iter()
        .filter(|(machine, _)| host.as_deref().is_none_or(|id| machine.id == id))
        .cloned()
        .collect();
    let body = match part {
        Part::Overview => overview_part(&context, &shown, host.as_deref()).await,
        Part::Containers => containers_part(&context, &who, &shown, host.as_deref()).await,
        Part::Stacks => match stacks_part(&context, &ui, &shown, host.as_deref()).await {
            Ok(markup) => markup,
            Err(answer) => return answer,
        },
        Part::Map => {
            match crate::web::pages::containers_view::map_part(&context, host.as_deref()).await {
                Ok(markup) => markup,
                Err(answer) => return answer,
            }
        }
        Part::Images
        | Part::Volumes
        | Part::Networks
        | Part::Events
        | Part::Engine
        | Part::Templates
        | Part::Logs => host_links(part, &shown),
    };
    let said = context.query.get("answer").and_then(machines::take_answer);
    let body = html! {
        @if let Some((ok, said)) = &said {
            @if *ok { p.notice role="status" { (said) } } @else { p.notice.notice-important role="status" { (said) } }
        }
        @if machine_list.is_empty() {
            p { (words::SECTION_NO_HOSTS) }
        } @else {
            (body)
        }
    };
    let counts = counts(&context, &machine_list, host.as_deref());
    let main = frame(part, host.as_deref(), &machine_list, counts, body);
    let title = if part == Part::Containers {
        words::SECTION_TITLE.to_string()
    } else {
        crate::web::ui::tab_title(&ui, part.name(), words::SECTION_TITLE)
    };
    page_titled(&ui, &title, false, main)
}

/// The shared list's place from the address (`page`, `per`, `cols`).
pub fn list_view(context: &Context) -> crate::web::pieces::list::View {
    crate::web::pieces::list::View::read("", |key| context.query.get(key).map(str::to_string))
}

/// A part shown one host at a time, with All hosts picked: each host as a
/// card that opens its part. (These host pages ask for the second step,
/// so their lists aren't drawn here, on a password-only page.)
fn host_links(part: Part, shown: &[(Machine, Option<Reading>)]) -> Markup {
    html! {
        p.hint { (words::section_pick_host(part.name())) }
        ul.containers-hosts {
            @for (machine, _) in shown {
                li {
                    a.card href=(address(part, Some(&machine.id))) {
                        strong { (machine.name) }
                        span.muted { (words::section_host_count(machine.containers.len())) }
                    }
                }
            }
        }
    }
}

/// Every container of the hosts shown, as one table (or tiles).
pub(crate) async fn containers_part(
    context: &Context,
    who: &AdminSession,
    shown: &[(Machine, Option<Reading>)],
    host: Option<&str>,
) -> Markup {
    let at = now();
    let hub = machines::Hub::new(context.state.db.clone());
    let arrange = machines_all::Arrange::from_query(
        context.query.get("sort").unwrap_or(""),
        context.query.get("dir").unwrap_or(""),
    );
    let view = list_view(context);
    let list: Vec<Machine> = shown.iter().map(|(machine, _)| machine.clone()).collect();
    // Asking each machine for disk sizes only when that column is wanted.
    let sizes = arrange.column == machines_all::Column::Disk
        || view
            .cols
            .as_ref()
            .is_some_and(|cols| cols.iter().any(|col| col == "disk"));
    let mut extra = crate::web::pages::machines_view::table_extra(context, &list, sizes).await;
    // Container addresses and the host's own are engine detail: not for a
    // password-only session.
    extra.open_ports = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    if !extra.open_ports {
        extra.ip.clear();
    }
    // Add container is one host's: with several listed, a menu names them.
    let mut adds: Vec<(&Machine, crate::web::pages::container_new::Ways)> = Vec::new();
    for (machine, _) in shown {
        let ways = crate::web::pages::container_new::ways_for(context, machine).await;
        adds.push((machine, ways));
    }
    let add = crate::web::pages::container_new::add_menu(&adds);
    // One host picked: its pods, as on the host's own page before (C5 Task 2b).
    let one = host.and_then(|id| shown.iter().find(|(machine, _)| machine.id == id));
    let mut pods = html! {};
    if let Some((machine, _)) = one
        && crate::web::pages::machine_pods::shown(machine)
    {
        let locked = crate::web::pages::admin_machines::owners_machine_for_co_admin(
            context,
            who.account_id(),
            &machine.id,
        )
        .await
        .unwrap_or(true);
        pods =
            crate::web::pages::machine_pods::section(machine, &hub.pods(&machine.id).await, locked);
    }
    let back = list_address(&crate::web::ui::Ui::current().here, host);
    extra.changes = crate::web::pages::machines_changes::address(host, &back);
    let place = machines_all::Place {
        path: CONTAINERS,
        field: "part",
        host,
        back: &back,
        view: &view,
    };
    let show = machines_all::Show::from_key(context.query.get("show").unwrap_or(""));
    let search = context.query.get("q").unwrap_or("");
    let buttons = machines_all::update_buttons(place, shown, &extra, show, search, arrange);
    // Where updates are looked at: the checks above, a note under a row.
    extra.notes = matches!(show, machines_all::Show::Updates | machines_all::Show::Cant);
    let checks = if extra.notes {
        let ids: Vec<String> = list.iter().map(|machine| machine.id.clone()).collect();
        context
            .state
            .db
            .read(move |db| {
                let windows = crate::web::pages::machines_updates::window_lines(db, &ids, at)?;
                Ok((machines::updates::all(db)?, windows))
            })
            .await
            .map(|(rows, windows)| {
                crate::web::pages::machines_updates::checks(&list, &rows, &windows, &back)
            })
            .unwrap_or_default()
    } else {
        html! {}
    };
    html! {
        (crate::web::pages::machines_tabs::live_controls_after(&buttons))
        (checks)
        div data-live="all-containers" {
            (machines_all::containers(
                place,
                shown,
                &|machine, reading| hub.is_connected(&machine.id) && reading.is_some_and(|r| at - r.at <= LIVE_WITHIN),
                show,
                search,
                arrange,
                context.query.get("all") == Some("1"),
                &extra,
                add,
            ))
        }
        (pods)
    }
}

/// Overview: what each host is, then how much of everything it holds.
async fn overview_part(
    context: &Context,
    shown: &[(Machine, Option<Reading>)],
    host: Option<&str>,
) -> Markup {
    let ids: Vec<String> = shown
        .iter()
        .map(|(machine, _)| machine.id.clone())
        .collect();
    let stored = context
        .state
        .db
        .read(move |db| {
            let mut found = Vec::new();
            for id in &ids {
                found.push((
                    machines::host_details::of(db, id)?,
                    crate::stacks::store::get(db, id)?,
                ));
            }
            Ok::<_, rusqlite::Error>(found)
        })
        .await
        .unwrap_or_default();
    let hub = machines::Hub::new(context.state.db.clone());
    // Ghostship's version is for a two-step session only, as on the host pages.
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let list: Vec<Machine> = shown.iter().map(|(machine, _)| machine.clone()).collect();
    let total = counts(context, &list, host);
    let containers = || list.iter().flat_map(|machine| machine.containers.iter());
    let running = containers()
        .filter(|c| c.state == words::TILE_RUNNING)
        .count();
    let health = |word: &str| {
        containers()
            .filter(|c| c.health.as_deref() == Some(word))
            .count()
    };
    let stacks: usize = stored
        .iter()
        .filter_map(|(_, stacks)| stacks.as_ref())
        .map(|stacks| stacks.stacks.len())
        .sum();
    let bytes: u64 = list
        .iter()
        .filter_map(|machine| hub.storage_kept(&machine.id))
        .flat_map(|(storage, _)| storage.images.into_iter().map(|image| image.size))
        .sum();
    let tile = |part: Part, count: Option<usize>, more: Markup| {
        html! {
            a.ct-tile href=(address(part, host)) {
                @if let Some(count) = count { b { (count) } } @else { b.muted { "-" } }
                span { (part.name()) }
                (more)
            }
        }
    };
    html! {
        div.ct-hosts-facts {
            @for ((machine, reading), (details, engine)) in shown.iter().zip(&stored) {
                section.ct-box {
                    div.ct-boxhead {
                        h2 { a href=(tab_address(&machine.id, Tab::Overview)) { (machine.name) } }
                        (crate::web::pieces::chips::state(
                            if hub.is_connected(&machine.id) {
                                crate::web::pieces::chips::State::Good
                            } else {
                                crate::web::pieces::chips::State::Problem
                            },
                            crate::web::pages::machines_shared::state_words(&hub, machine),
                        ))
                    }
                    dl.ct-facts {
                        @if !details.os_name.is_empty() {
                            dt { (words::CT_FACT_SYSTEM) } dd { (details.os_name) }
                        }
                        @if let Some(engine) = engine.as_ref().and_then(|stored| words::ct_engine(stored.engine)) {
                            dt { (words::ENGINE_PART) } dd { (engine) }
                        }
                        @if details.threads > 0 {
                            dt { (words::CT_FACT_PROCESSOR) } dd { (words::ct_threads(details.threads)) }
                        }
                        @if let Some(reading) = reading {
                            dt { (words::CT_MEMORY) } dd { (words::size(reading.memory_total)) }
                        }
                        @if two_step {
                            dt { (words::CT_FACT_AGENT) } dd { (machine.version) }
                        }
                    }
                }
            }
        }
        div.ct-tiles {
            (tile(Part::Stacks, Some(stacks), html! {}))
            (tile(Part::Containers, total.containers, html! {
                small { (words::ct_running(running, containers().count() - running)) }
                small { (words::ct_health(health("healthy"), health("unhealthy"))) }
            }))
            (tile(Part::Images, total.images, html! {
                @if bytes > 0 { small { (words::size(i64::try_from(bytes).unwrap_or(i64::MAX))) } }
            }))
            (tile(Part::Volumes, total.volumes, html! {}))
            (tile(Part::Networks, total.networks, html! {}))
        }
    }
}

/// The stacks on the hosts shown.
#[allow(clippy::result_large_err)]
async fn stacks_part(
    context: &Context,
    ui: &Ui,
    shown: &[(Machine, Option<Reading>)],
    host: Option<&str>,
) -> Result<Markup, Response> {
    let list: Vec<Machine> = shown.iter().map(|(machine, _)| machine.clone()).collect();
    let rows = context
        .state
        .db
        .read(move |db| {
            let mut rows = Vec::new();
            for machine in list {
                let seat = crate::stacks::store::seat_of(db, &machine.id)?;
                let stored = crate::stacks::store::get(db, &machine.id)?;
                rows.push(machines_stacks::Row {
                    machine,
                    seat,
                    stored,
                });
            }
            Ok::<_, rusqlite::Error>(rows)
        })
        .await
        .map_err(|error| server_error(crate::auth::AuthError::Db(error)))?;
    Ok(machines_stacks::all_stacks(
        ui,
        &rows,
        context.query.get("q").unwrap_or(""),
        host,
    ))
}

#[cfg(test)]
#[path = "../containers_section_tests.rs"]
mod tests;
