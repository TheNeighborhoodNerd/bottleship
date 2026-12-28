//! `GET /machines/container?id=…&name=…&tab=`: one container's own page
//! (containers spec 3.1 to 3.3): Details asked live from Ghostship, Stats
//! live and over time, and the way to its logs; Open in Dozzle and Open in
//! Grafana when they apply (3.6).
//!
//! Desktop first (2026-12-13; Portainer layout notes in
//! docs/plans/reference/2026-12-portainer-layout-wide.md): the page uses
//! the whole width. Facts are a grid of short pairs, not label and value
//! split across the screen; ports, mounts and networks sit side by side;
//! the long lists (environment, labels) are full-width tables last.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::map::{self, MachineMap, MapApp};
use crate::machines::range::Range;
use crate::machines::{self, Machine, Reading, links, words};
use crate::web::pages::common::{ADMIN_MACHINES_ACTION, CONTAINERS_ONE, server_error};
use crate::web::pages::container_two::{self, View};
use crate::web::pages::machines_shared::range_links;
use crate::web::pages::machines_tabs::tab_address;
use crate::web::pages::not_found;
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, page_titled, screen_reader_context, secondary_button};
use crate::web::{Context, now};
use ghostship_proto::ContainerAction;
use ghostship_proto::inspect::{ContainerDetails, ContainerLive};

/// The page's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Details,
    Stats,
    Logs,
    /// C5 Task 5: the engine's own answer, as a tree or as text.
    Inspect,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Details, Tab::Stats, Tab::Logs, Tab::Inspect];

    pub fn key(self) -> &'static str {
        match self {
            Tab::Details => "details",
            Tab::Stats => "stats",
            Tab::Logs => "logs",
            Tab::Inspect => "inspect",
        }
    }

    /// An unknown tab is Details.
    pub fn from_key(key: &str) -> Self {
        Tab::ALL
            .into_iter()
            .find(|tab| tab.key() == key)
            .unwrap_or(Tab::Details)
    }

    fn name(self) -> &'static str {
        match self {
            Tab::Details => words::CONTAINER_TAB_DETAILS,
            Tab::Stats => words::CONTAINER_TAB_STATS,
            Tab::Logs => words::CONTAINER_TAB_LOGS,
            Tab::Inspect => words::CONTAINER_TAB_INSPECT,
        }
    }
}

/// Marks a visit that comes back from an action, so a container the host's
/// list doesn't have is explained and not "Page not found".
pub const AFTER_ACTION: &str = "&after=1";

/// `/containers/one?id=…&name=…` (the old `/machines/container` opens it too), with `&tab=…` for another tab than
/// Details. Names are checked by `words::container_name_ok` (letters,
/// digits and `_.-`), so they need no escaping.
pub fn container_address(machine: &str, container: &str, tab: Option<&str>) -> String {
    let mut address = [CONTAINERS_ONE, "?id=", machine, "&name=", container].concat();
    if let Some(tab) = tab {
        address.push_str("&tab=");
        address.push_str(tab);
    }
    address
}

/// Where an action leaves a container the host's list doesn't have: a
/// quadlet's is removed while it is stopped or restarting. What the action
/// answered is kept on it.
fn not_listed(context: &Context, machine: &Machine, name: &str) -> Response {
    let ui = Ui::current();
    let heading = words::container_heading(name, &machine.name);
    let answer = context.query.get("answer").and_then(machines::take_answer);
    let again = [
        container_address(&machine.id, name, None).as_str(),
        AFTER_ACTION,
    ]
    .concat();
    let back = crate::web::pages::containers_section::address(
        crate::web::pages::containers_section::Part::Containers,
        Some(&machine.id),
    );
    let main = html! {
        h1 { (heading) }
        @if let Some((ok, said)) = &answer {
            @if *ok {
                p.notice role="status" { (said) }
            } @else {
                p.notice.notice-important role="status" { (said) }
            }
        }
        (crate::web::pages::machines_cards::apparmor_before_update(machine))
        p { (words::container_not_listed(name, &machine.name)) }
        p { (words::CONTAINER_NOT_LISTED_WHY) }
        p { a href=(again) { (words::CONTAINER_LOOK_AGAIN) } }
        p { a href=(back) { (words::CONTAINER_BACK) } }
    };
    page_titled(&ui, &heading, false, main)
}

/// A quadlet that is stopped: systemd removed its container, so there is no
/// log to ask the engine for. Ghostship lists it as "Stopped (its unit)".
fn removed_by_systemd(container: &ghostship_proto::Container) -> bool {
    container.state == "exited" && container.status.starts_with(words::STOPPED_UNIT)
}

pub(super) fn allows(machine: &Machine, word: &str) -> bool {
    machine.allowed.iter().any(|given| given == word)
}

pub(super) fn has_feature(machine: &Machine, feature: &str) -> bool {
    machine.features.iter().any(|given| given == feature)
}

/// What the page reads from the database at once.
struct Found {
    machine: Machine,
    maps: Vec<(Machine, MachineMap)>,
    grafana_template: String,
    readings: Vec<Reading>,
}

/// `GET /machines/container`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    if let Some(answer) = crate::web::pages::pair_first::needs(&context, Some("containers")).await {
        return answer;
    }
    let id = context.query.get("id").unwrap_or("").to_string();
    let name = context.query.get("name").unwrap_or("").to_string();
    if !words::container_name_ok(&name) {
        return not_found::missing(&context).await;
    }
    // The two-column page is the default; `&full=1` keeps the full-width views (every log
    // tool, the settings forms) and the old tab names.
    let full = context.query.get("full") == Some("1");
    let key = context.query.get("tab").unwrap_or("");
    // On the Admin's machine a Co-Admin sees Stats only (#211): Details and
    // Logs are secrets-adjacent.
    let locked = crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &id,
    )
    .await
    .unwrap_or(true);
    let view = if locked && key.is_empty() {
        View::Live
    } else {
        View::from_key(key)
    };
    let tab = if full {
        Tab::from_key(key)
    } else {
        view.old_tab()
    };
    // The header and the figures refresh by asking for this (`&figures=1`, on the tab being
    // shown): the same page without what is heavy or logged (the log, the settings), as only
    // the live parts are read from the answer, so nothing is read or logged every few seconds.
    let figures_only = !full && context.query.get("figures") == Some("1");
    // Console isn't drawn here: offered, it opens the console page;
    // otherwise this page says why, under a Console tab.
    let console_asked = key == CONSOLE_KEY;
    // The log's figures show the last hour; Live use takes the range asked.
    let range = match context.query.get("range") {
        None if !full && tab != Tab::Stats => Range::Hour,
        asked => Range::from_key(asked.unwrap_or("")),
    };
    let pick = machines::Pick::from_key(context.query.get("stat").unwrap_or(""));
    let at = now();

    let apps = match context.state.apps().every_site().await {
        Ok(apps) => apps,
        Err(error) => return server_error(error),
    };
    let apps: Vec<MapApp> = apps
        .into_iter()
        .map(|app| MapApp {
            open: app.access == crate::access::Access::Everyone,
            name: app.name,
            address: app.address,
            upstream: app.upstream,
        })
        .collect();
    let map_apps = apps.clone();
    let lookup = id.clone();
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(machine) = machines::get(db, &lookup)? else {
                return Ok(None);
            };
            // Every paired machine's map: Dozzle or Grafana may run on
            // another machine than this container.
            let mut maps = Vec::new();
            for other in machines::list(db)? {
                if !other.paired {
                    continue;
                }
                let kept = machines::inventory::get(db, &other.id)?;
                let built = map::build(
                    &other.containers,
                    kept.as_ref(),
                    &map_apps,
                    &other.hostname,
                    &[],
                );
                maps.push((other, built));
            }
            let grafana_template = links::grafana_template(db)?;
            let readings = if tab == Tab::Stats || !full {
                machines::readings_picked(
                    db,
                    &lookup,
                    at - range.seconds(),
                    i64::MAX,
                    range.bucket(),
                    pick,
                )?
            } else {
                Vec::new()
            };
            Ok::<_, rusqlite::Error>(Some(Found {
                machine,
                maps,
                grafana_template,
                readings,
            }))
        })
        .await;
    let found = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => return not_found::missing(&context).await,
        Ok(Some(found)) => found,
    };
    let machine = &found.machine;
    let Some(container) = machine.containers.iter().find(|c| c.name == name) else {
        if context.query.get("after") == Some("1") {
            return not_listed(&context, machine, &name);
        }
        return not_found::missing(&context).await;
    };
    // The Console tab: on the two-column page it holds the start form; the full-width page
    // sends on to the console page. Where there is no console, the tab says why.
    let console_off = if console_asked && locked {
        // A Co-Admin on the Admin's machine has no terminal in it.
        Some(words::CONSOLE_OWNER_ONLY)
    } else if console_asked {
        match crate::web::pages::container_console::offered(machine, container) {
            Ok(()) if full => {
                return crate::web::pages::common::redirect(
                    &crate::web::pages::container_console::console_address(&machine.id, &name),
                );
            }
            Ok(()) => None,
            Err(why) => Some(why),
        }
    } else {
        None
    };

    let hub = machines::Hub::new(context.state.db.clone());
    let raw_shown = (tab == Tab::Inspect && !locked && allows(machine, "inspect")).then_some(());
    let details = if ((tab == Tab::Details && !console_asked) || raw_shown.is_some() || !full)
        && !figures_only
        && !locked
        && allows(machine, "inspect")
        && has_feature(machine, ghostship_proto::inspect::FEATURE_INSPECT)
    {
        // Opening a container's settings goes in the activity log. On the two-column page
        // only Inspect and Environment do (that is where secrets show): the facts beside
        // the log, and the counts on the tabs, come from the same read without a line.
        let shows_secrets = full || matches!(view, View::Inspect | View::Env);
        if shows_secrets {
            let (admin, from, what, machine_name) = (
                who.as_admin(),
                context.from,
                words::details_log(&name),
                machine.name.clone(),
            );
            let logged = context
                .state
                .db
                .call(move |db| {
                    record_admin_change(
                        db,
                        at,
                        &admin,
                        Event::SettingChanged,
                        words::LOG_SUBJECT,
                        Some((&machine_name, &what)),
                        from,
                    )
                })
                .await;
            if let Err(error) = logged {
                crate::web::log_problem(&crate::auth::AuthError::Db(error));
            }
        }
        if raw_shown.is_some() && full {
            None
        } else {
            Some(hub.inspect(&machine.id, &name).await)
        }
    } else {
        None
    };
    // Logged above, like the details.
    let raw = if raw_shown.is_some()
        && !figures_only
        && has_feature(machine, ghostship_proto::raw_inspect::FEATURE_RAW_INSPECT)
    {
        Some(hub.raw_inspect(&machine.id, &name).await)
    } else {
        None
    };
    let make_ways = if ((tab == Tab::Details && !console_asked) || !full) && !locked {
        Some(crate::web::pages::container_new::ways_for(&context, machine).await)
    } else {
        None
    };
    let processes_shown = crate::web::pages::container_processes::Shown::from_query(&context.query);
    let processes = if tab == Tab::Stats
        && !locked
        && container.state == "running"
        && crate::web::pages::container_processes::offered(machine)
    {
        Some(hub.processes(&machine.id, &name).await)
    } else {
        None
    };
    let raw_view =
        crate::web::pages::container_raw::View::from_query(context.query.get("view").unwrap_or(""));
    let logs_ask = crate::web::pages::container_logs::LogsAsk::parse(&context.query);
    let logs_shown = if tab == Tab::Logs
        && !removed_by_systemd(container)
        && !figures_only
        && !console_asked
        && !locked
        && allows(machine, "logs")
    {
        Some(
            crate::web::pages::container_logs::fetch(&context, &who, machine, &name, &logs_ask)
                .await,
        )
    } else {
        None
    };
    let explanations = if logs_shown.is_some() {
        context
            .state
            .db
            .read(crate::log_help::all)
            .await
            .unwrap_or_else(|_| crate::log_help::built_in().to_vec())
    } else {
        Vec::new()
    };
    let live = if (tab == Tab::Stats || (!full && tab == Tab::Logs))
        && container.state == "running"
        && allows(machine, "containers")
        && has_feature(machine, ghostship_proto::inspect::FEATURE_CONTAINER_STATS)
    {
        Some(hub.container_stats(&machine.id, &name).await)
    } else {
        None
    };

    let ui = Ui::current();
    let maps: Vec<(&Machine, &MachineMap)> = found.maps.iter().map(|(m, map)| (m, map)).collect();
    let container_id = details
        .as_ref()
        .and_then(|asked| asked.as_ref().ok())
        .map(|d| d.id.clone())
        .or_else(|| {
            found
                .maps
                .iter()
                .find(|(m, _)| m.id == machine.id)
                .and_then(|(_, map)| map.groups.values().flatten().find(|p| p.name == name))
                .and_then(|placed| placed.detail.as_ref().map(|d| d.id.clone()))
        })
        .unwrap_or_default();
    let reach = crate::web::pages::home::reach_of(&context).await.ok();
    let link = |address: &str| app_link(reach.as_ref(), address);
    // The Logs tab's window opens Dozzle at the same time.
    let since = (tab == Tab::Logs)
        .then_some(logs_ask.window)
        .flatten()
        .and_then(|window| window.seconds())
        .map(|seconds| at - seconds);
    let dozzle = links::dozzle_link(&apps, &maps, &link, machine, &container_id, since);
    let grafana = links::grafana_link(
        &apps,
        &maps,
        &link,
        &found.grafana_template,
        &machine.name,
        &name,
    );
    let answer = context.query.get("answer").and_then(machines::take_answer);

    let heading = words::container_heading(&name, &machine.name);
    let connected = hub.is_connected(&machine.id);
    if !full {
        // The menu's numbers are what the host reported: its container list, and its
        // images, volumes and networks from the last storage answer. That answer is only
        // read from the cache; when it is missing or old, one is asked for in the
        // background, so the next page has the numbers and this one doesn't wait.
        let mut counts = container_two::Counts {
            containers: Some(machine.containers.len()),
            hosts: Some(found.maps.len()),
            ..Default::default()
        };
        if allows(machine, "containers")
            && has_feature(machine, ghostship_proto::storage::FEATURE_STORAGE)
        {
            let kept = hub.storage_kept(&machine.id);
            if let Some((storage, _)) = &kept {
                counts.images = Some(storage.images.len());
                counts.volumes = Some(storage.volumes.len());
                counts.networks = Some(storage.networks.len());
            }
            if !figures_only && kept.is_none_or(|(_, fresh)| !fresh) {
                let (warm, id) = (hub.clone(), machine.id.clone());
                tokio::spawn(async move {
                    let _ = warm.storage(&id).await;
                });
            }
        }
        let two_page = container_two::Page {
            machine,
            container,
            locked,
            view,
            console_asked,
            details: details.as_ref(),
            ways: make_ways,
            grafana: grafana.as_deref(),
            answer: answer.as_ref(),
            counts,
            connected,
        };
        let body = if let Some(why) = console_off {
            console_why(machine, why)
        } else if console_asked {
            html! {
                p { (words::CONSOLE_INTRO) }
                (crate::web::pages::container_console::start_form(machine, container))
            }
        } else {
            match view {
                View::Logs => html! {
                    @if locked {
                        p.notice { (words::LOGS_OWNER_ONLY) }
                    } @else if !allows(machine, "logs") {
                        p.notice { (words::LOGS_OFF) }
                    } @else if removed_by_systemd(container) {
                        p.hint { (words::CONTAINER_REMOVED_NO_LOG) }
                    } @else {
                        (container_two::figures(machine, container, live.as_ref(), &found.readings))
                        (crate::web::pages::container_logs::compact_bar(machine, &name, &logs_ask))
                        @if let Some(shown) = &logs_shown {
                            (crate::web::pages::container_logs::logs_body(
                                machine, &name, &logs_ask, shown, &explanations, &ui.time_zone,
                                &container_address(&machine.id, &name, Some(View::Logs.key())),
                            ))
                        }
                    }
                },
                View::Live => html! {
                    (stats_tab(machine, container, &name, live.as_ref(), &found.readings, range, pick))
                    @if !locked {
                        (crate::web::pages::container_processes::section(machine, &name, container.state == "running", processes.as_ref(), &processes_shown))
                    }
                },
                View::Inspect => crate::web::pages::container_raw::tab(
                    machine,
                    &name,
                    locked,
                    raw.as_ref(),
                    raw_view,
                ),
                View::Env | View::Labels => container_two::pairs_panel(&two_page),
            }
        };
        return page_titled(
            &ui,
            &heading,
            false,
            container_two::page(&two_page, &ui, body),
        );
    }
    let main = html! {
        div.container-page {
            p.view-choice { a href=(crate::web::pages::containers_section::address(crate::web::pages::containers_section::Part::Containers, Some(&machine.id))) { (words::CONTAINER_BACK) } }
            header.container-head {
                div.container-title {
                    h1 { (heading) }
                    p.container-state {
                        (crate::web::pages::machines_cards::container_chip(container))
                        (words::DOT) (words::status_line(&container.status, container.health.as_deref()))
                        (words::DOT) code { (container.image) }
                    }
                }
                div.container-actions {
                    @if !locked {
                        (crate::web::pages::container_console::button(machine, container))
                        @for action in actions_for(machine, container) {
                            form.inline-form method="post" action=(ADMIN_MACHINES_ACTION) {
                                (hidden_field("id", &machine.id))
                                (hidden_field("container", &name))
                                (hidden_field("action", action.word()))
                                (hidden_field("back", "container"))
                                (action_submit(&ui, action, &name, connected))
                            }
                        }
                    }
                    @if let Some(link) = &dozzle {
                        a.button.button-secondary href=(link) rel="noopener" target="_blank" { (words::CONTAINER_OPEN_DOZZLE) }
                    }
                    @if let Some(link) = &grafana {
                        a.button.button-secondary href=(link) rel="noopener" target="_blank" { (words::CONTAINER_OPEN_GRAFANA) }
                    }
                }
            }
            @if let Some((ok, said)) = &answer {
                @if *ok {
                    p.notice role="status" { (said) }
                } @else {
                    p.notice.notice-important role="status" { (said) }
                }
            }
            (crate::web::pages::machines_cards::apparmor_before_update(machine))
            @if !locked && tab == Tab::Details && !console_asked {
                (crate::web::pages::container_changes::forms(machine, container))
                (crate::web::pages::machine_images::save_form(machine, container))
                @if let Some(make_ways) = make_ways {
                    (crate::web::pages::container_new::buttons(machine, container, make_ways, details.as_ref().and_then(|asked| asked.as_ref().ok()).is_some_and(|found| found.quadlet_unit.is_some())))
                }
            }
            (nav(machine, container, tab, console_asked))
            @if let Some(why) = console_off {
                (console_why(machine, why))
            } @else {
            @match tab {
                Tab::Details => (details_tab(machine, container.protected, locked, details.as_ref())),
                Tab::Stats => {
                    (stats_tab(machine, container, &name, live.as_ref(), &found.readings, range, pick))
                    @if !locked {
                        (crate::web::pages::container_processes::section(machine, &name, container.state == "running", processes.as_ref(), &processes_shown))
                    }
                }
                Tab::Logs => (logs_tab(machine, &name, locked, &logs_ask, logs_shown.as_ref(), &explanations, &ui.time_zone)),
                Tab::Inspect => (crate::web::pages::container_raw::tab(machine, &name, locked, raw.as_ref(), raw_view)),
            }
            }
        }
    };
    page_titled(&ui, &heading, false, main)
}

/// An app's address as a link, as the menus make it; https when the way
/// Bottleship is reached can't be read.
pub fn app_link(reach: Option<&crate::web::shell::Reach>, address: &str) -> String {
    reach.map_or_else(
        || format!("https://{address}/"),
        |reach| crate::web::shell::site_link(reach, address),
    )
}

/// The button that sends one action on a container. Update is off while the
/// host isn't connected.
pub(super) fn action_submit(
    ui: &Ui,
    action: ContainerAction,
    name: &str,
    connected: bool,
) -> Markup {
    if action == ContainerAction::Update && !connected {
        update_off(ui, name)
    } else {
        let text = crate::web::pages::admin_machines::action_button(action);
        secondary_button(ui, text, Some((Text::ForName, name)))
    }
}

/// A container's Update button while its host isn't connected: off, and why
/// beside it.
fn update_off(ui: &Ui, name: &str) -> Markup {
    html! {
        button.button.button-secondary type="button" disabled {
            (ui.t(Text::MachineUpdateButton))
            (screen_reader_context(ui, Text::ForName, name))
        }
        span.hint { (words::STATE_OFFLINE) }
    }
}

/// The actions the machine allows that fit the container's state
/// ([`ContainerAction::fits`]: Start for a stopped one, Resume for a
/// paused one, Stop, Kill, Pause and Restart for a running one, Update for
/// any). The health check only where the container has one.
pub(super) fn actions_for(
    machine: &Machine,
    container: &ghostship_proto::Container,
) -> Vec<ContainerAction> {
    ContainerAction::ALL
        .into_iter()
        .filter(|action| machine.can_act(*action))
        .filter(|action| action.fits(&container.state))
        .filter(|action| {
            *action != ContainerAction::HealthCheck
                || container
                    .health
                    .as_deref()
                    .is_some_and(|health| !health.is_empty() && health != "none")
        })
        .collect()
}

/// The Console tab's key in this page's address.
const CONSOLE_KEY: &str = "console";

/// Why there is no console here, in the shared "Ghostship first" wording
/// where Ghostship has to change.
fn console_why(machine: &Machine, why: &str) -> Markup {
    use crate::web::pieces::chips::{Needs, needs_ghostship};
    if why == words::CONSOLE_OFF {
        if allows(machine, ghostship_proto::terminal::WORD) {
            return needs_ghostship(Needs::Update);
        }
        return needs_ghostship(Needs::Allow(ghostship_proto::terminal::WORD));
    }
    html! { div.empty-note { p { (why) } } }
}

fn nav(
    machine: &Machine,
    container: &ghostship_proto::Container,
    current: Tab,
    console_asked: bool,
) -> Markup {
    use crate::web::pieces::tabs;
    let mut shown: Vec<tabs::Tab<'_>> = Tab::ALL
        .into_iter()
        .map(|tab| tabs::Tab {
            href: container_address(
                &machine.id,
                &container.name,
                (tab != Tab::Details).then_some(tab.key()),
            ),
            label: tab.name(),
            count: None,
            current: tab == current && !console_asked,
        })
        .collect();
    // Always there: offered, it opens the console; otherwise it says why.
    shown.push(tabs::Tab {
        href: if crate::web::pages::container_console::offered(machine, container).is_ok() {
            crate::web::pages::container_console::console_address(&machine.id, &container.name)
        } else {
            container_address(&machine.id, &container.name, Some(CONSOLE_KEY))
        },
        label: words::CONSOLE,
        count: None,
        current: console_asked,
    });
    let alerts = [
        crate::web::pages::common::ADMIN_MONITOR,
        "?host=",
        &crate::web::form::percent_encode(&machine.id),
        "&container=",
        &crate::web::form::percent_encode(&container.name),
    ]
    .concat();
    tabs::strip(&tabs::Strip {
        label: words::CONTAINER_TABS_NAV,
        tabs: shown,
        out: vec![
            tabs::Out {
                href: tab_address(&machine.id, crate::web::pages::machines_tabs::Tab::Overview),
                label: &machine.name,
                count: None,
                title: words::SECTION_HOST_PAGE_TITLE,
            },
            tabs::Out {
                href: alerts,
                label: words::CONTAINER_ALERTS,
                count: None,
                title: words::CONTAINER_ALERTS_TITLE,
            },
        ],
        out_label: words::CONTAINER_ELSEWHERE,
        live: None,
    })
}

// ------------------------------------------------------------ Details

fn details_tab(
    machine: &Machine,
    protected: bool,
    locked: bool,
    asked: Option<&Result<ContainerDetails, machines::Answer>>,
) -> Markup {
    if locked {
        return html! { p.notice { (words::LOGS_OWNER_ONLY) } };
    }
    if !allows(machine, "inspect") {
        return html! { p.notice { (words::DETAILS_OFF) } };
    }
    if !has_feature(machine, ghostship_proto::inspect::FEATURE_INSPECT) {
        return html! { p.notice { (words::DETAILS_UPDATE) } };
    }
    match asked {
        None => html! {},
        Some(Err(answer)) => {
            html! { p.notice.notice-important role="status" { (words::answer(answer).1) } }
        }
        Some(Ok(details)) => html! {
            (details_drawn(details, crate::web::pages::container_reveal::offered(machine).then_some(machine.id.as_str())))
            @if !protected {
                (crate::web::pages::container_changes::settings_forms(machine, details))
            }
        },
    }
}

pub(super) fn yes_no(value: bool) -> &'static str {
    if value {
        words::DETAILS_YES
    } else {
        words::DETAILS_NO
    }
}

pub(super) fn fact(name: &str, value: Markup) -> Markup {
    html! { div.fact { dt { (name) } dd { (value) } } }
}

pub(super) fn text_or_none(value: &str) -> Markup {
    html! { @if value.is_empty() { span.muted { (words::DETAILS_NO_LIMIT) } } @else { (value) } }
}

fn shown_value(value: Option<&str>) -> Markup {
    html! {
        @match value {
            Some(value) => code { (value) },
            None => span.hidden-value { (words::DETAILS_HIDDEN) },
        }
    }
}

/// `reveal`: the machine's id when hidden values can be shown (C5 Task 7).
fn details_drawn(d: &ContainerDetails, reveal: Option<&str>) -> Markup {
    let memory = if d.memory_limit == 0 {
        words::DETAILS_NO_LIMIT.to_string()
    } else {
        words::size(i64::try_from(d.memory_limit).unwrap_or(i64::MAX))
    };
    let cpus = if d.nano_cpus == 0 {
        words::DETAILS_NO_LIMIT.to_string()
    } else {
        words::details_cpus(d.nano_cpus)
    };
    let pids = d.pids_limit.filter(|limit| *limit > 0).map_or_else(
        || words::DETAILS_NO_LIMIT.to_string(),
        |limit| limit.to_string(),
    );
    html! {
        @if d.cut { p.notice { (words::DETAILS_CUT) } }
        section.details-part aria-labelledby="details-status" {
            h2 #details-status { (words::DETAILS_STATUS) }
            dl.fact-grid {
                (fact(words::DETAILS_STATE, html! { (d.state) }))
                (fact(words::DETAILS_ID, html! { code { (d.id) } }))
                (fact(words::DETAILS_CREATED, html! { (engine_time(&d.created)) }))
                (fact(words::DETAILS_STARTED, text_or_none(&engine_time(d.started_at.as_deref().unwrap_or("")))))
                (fact(words::DETAILS_EXIT, html! { (d.exit_code) }))
                (fact(words::DETAILS_RESTART, text_or_none(&d.restart_policy)))
                (fact(words::DETAILS_RESTARTS, html! { (d.restart_count) }))
                @if let Some(pod) = &d.pod {
                    (fact(words::DETAILS_POD, html! {
                        (pod)
                        @if d.quadlet_unit.is_none() { br; span.muted { (words::DETAILS_POD_LEFT) } }
                    }))
                }
                @if let Some(unit) = &d.quadlet_unit { (fact(words::DETAILS_QUADLET, html! { code { (unit) } })) }
                @if let Some(auto) = &d.auto_update { (fact(words::DETAILS_AUTO_UPDATE, html! { (auto) })) }
            }
        }
        div.details-columns {
            section.details-part aria-labelledby="details-image" {
                h2 #details-image { (words::DETAILS_IMAGE) }
                dl.fact-grid.fact-grid-narrow {
                    (fact(words::DETAILS_IMAGE, html! { code { (d.image) } }))
                    (fact(words::DETAILS_IMAGE_ID, html! { code { (d.image_id) } }))
                    @if let Some(digest) = &d.image_digest {
                        (fact(words::DETAILS_DIGEST, html! { code.wrap-anywhere { (digest) } }))
                    }
                }
            }
            section.details-part aria-labelledby="details-command" {
                h2 #details-command { (words::DETAILS_COMMAND) }
                dl.fact-grid.fact-grid-narrow {
                    (fact(words::DETAILS_COMMAND, html! { code.wrap-anywhere { (d.command.join(words::SPACE)) } }))
                    (fact(words::DETAILS_ENTRYPOINT, html! { code.wrap-anywhere { (d.entrypoint.join(words::SPACE)) } }))
                    (fact(words::DETAILS_WORKDIR, text_or_none(&d.working_dir)))
                    (fact(words::DETAILS_USER, text_or_none(&d.user)))
                    (fact(words::DETAILS_NETWORK_MODE, text_or_none(&d.network_mode)))
                }
            }
            section.details-part aria-labelledby="details-limits" {
                h2 #details-limits { (words::DETAILS_LIMITS) }
                dl.fact-grid.fact-grid-narrow {
                    (fact(words::DETAILS_MEMORY, html! { (memory) }))
                    (fact(words::DETAILS_CPUS, html! { (cpus) }))
                    (fact(words::DETAILS_PIDS, html! { (pids) }))
                    (fact(words::DETAILS_PRIVILEGED, html! { (yes_no(d.privileged)) }))
                    (fact(words::DETAILS_READ_ONLY, html! { (yes_no(d.read_only_root)) }))
                    @if !d.cap_add.is_empty() {
                        (fact(words::DETAILS_CAPS, html! { (d.cap_add.join(words::LIST_JOIN)) }))
                    }
                }
            }
            @if let Some(health) = &d.health {
                section.details-part aria-labelledby="details-health" {
                    h2 #details-health { (words::DETAILS_HEALTH) }
                    dl.fact-grid.fact-grid-narrow {
                        (fact(words::DETAILS_STATE, html! { (health.status) }))
                        (fact(words::DETAILS_FAILING, html! { (health.failing_streak) }))
                        @if let Some(output) = &health.last_output {
                            (fact(words::DETAILS_LAST_OUTPUT, html! { code.wrap-anywhere { (output) } }))
                        }
                    }
                }
            }
        }
        div.details-columns {
            section.details-part aria-labelledby="details-ports" {
                h2 #details-ports { (words::DETAILS_PORTS) }
                (ports_table(d))
            }
            section.details-part aria-labelledby="details-mounts" {
                h2 #details-mounts { (words::DETAILS_MOUNTS) }
                (mounts_table(d))
            }
            section.details-part aria-labelledby="details-networks" {
                h2 #details-networks { (words::DETAILS_NETWORKS) }
                (networks_table(d, true))
            }
        }
        section.details-part aria-labelledby="details-env" {
            h2 #details-env {
                (words::DETAILS_ENV)
                @if d.hidden > 0 { (words::SPACE) span.muted { "(" (words::details_hidden_count(d.hidden)) ")" } }
            }
            p.hint { (words::DETAILS_HIDDEN_NOTE) }
            (pairs_table(words::DETAILS_ENV, reveal.map(|m| (m, d.name.as_str(), ghostship_proto::reveal::RevealKind::Env)), d.env.iter().map(|v| (v.name.as_str(), v.value.as_deref()))))
        }
        section.details-part aria-labelledby="details-labels" {
            h2 #details-labels { (words::DETAILS_LABELS) }
            (pairs_table(words::DETAILS_LABELS, reveal.map(|m| (m, d.name.as_str(), ghostship_proto::reveal::RevealKind::Label)), d.labels.iter().map(|(name, value)| (name.as_str(), value.as_deref()))))
        }
    }
}

pub(super) fn ports_table(d: &ContainerDetails) -> Markup {
    html! {
        @if d.ports.is_empty() { p { (words::DETAILS_NONE) } } @else {
            table.machine-table {
                thead { tr { th scope="col" { (words::DETAILS_COL_CONTAINER_PORT) } th scope="col" { (words::DETAILS_COL_HOST) } } }
                tbody {
                    @for port in &d.ports {
                        tr {
                            td { (port.container_port) "/" (port.protocol) }
                            td {
                                @match port.host_port {
                                    Some(0) => span.muted { (words::DETAILS_NO_FIXED_PORT) },
                                    Some(host) => { @if !port.host_ip.is_empty() { (port.host_ip) ":" } (host) },
                                    None => span.muted { (words::DETAILS_NOT_PUBLISHED) },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn mounts_table(d: &ContainerDetails) -> Markup {
    html! {
        @if d.mounts.is_empty() { p { (words::DETAILS_NONE) } } @else {
            table.machine-table {
                thead { tr { th scope="col" { (words::DETAILS_COL_SOURCE) } th scope="col" { (words::DETAILS_COL_TARGET) } th scope="col" { (words::DETAILS_COL_MODE) } } }
                tbody {
                    @for mount in &d.mounts {
                        tr {
                            td { code.wrap-anywhere { (mount.mount.source) } (words::SPACE) span.muted { (mount.mount.kind) } }
                            td { code.wrap-anywhere { (mount.mount.target) } }
                            td {
                                (mount.mode)
                                @if mount.mount.socket { (words::SPACE) strong { (words::DETAILS_SOCKET) } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `aliases`: the "Also called" column too (the narrow card leaves it out).
pub(super) fn networks_table(d: &ContainerDetails, aliases: bool) -> Markup {
    html! {
        @if d.networks.is_empty() { p { (words::DETAILS_NONE) } } @else {
            table.machine-table {
                thead { tr { th scope="col" { (words::DETAILS_COL_NAME) } th scope="col" { (words::DETAILS_COL_ADDRESS) } @if aliases { th scope="col" { (words::DETAILS_COL_ALIASES) } } } }
                tbody {
                    @for network in &d.networks {
                        tr {
                            td { (network.network.name) }
                            td { (network.network.ipv4.as_deref().or(network.network.ipv6.as_deref()).unwrap_or("")) }
                            @if aliases { td { (network.aliases.join(words::LIST_JOIN)) } }
                        }
                    }
                }
            }
        }
    }
}

/// The engine's `2026-11-13T12:34:12.220446657Z` as `2026-11-13 12:34 UTC`;
/// anything else as it is.
pub(super) fn engine_time(text: &str) -> String {
    text.parse::<jiff::Timestamp>()
        .map(|at| at.strftime(crate::machines::words::UTC_MINUTE).to_string())
        .unwrap_or_else(|_| text.to_string())
}

/// `reveal`: machine, container and kind, when a hidden value gets a Show
/// button (C5 Task 7).
pub(super) fn pairs_table<'a>(
    label: &str,
    reveal: Option<(&str, &str, ghostship_proto::reveal::RevealKind)>,
    pairs: impl Iterator<Item = (&'a str, Option<&'a str>)>,
) -> Markup {
    let pairs: Vec<_> = pairs.collect();
    html! {
        @if pairs.is_empty() { p { (words::DETAILS_NONE) } } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(label) {
                table.machine-table.pairs-table {
                    thead { tr { th scope="col" { (words::DETAILS_COL_NAME) } th scope="col" { (words::DETAILS_COL_VALUE) } } }
                    tbody {
                        @for (name, value) in pairs {
                            tr {
                                th scope="row" { code { (name) } }
                                td {
                                    (shown_value(value))
                                    @if let (None, Some((machine, container, kind))) = (value, reveal) {
                                        @if ghostship_proto::reveal::name_ok(name) {
                                            (crate::web::pages::container_reveal::button(machine, container, kind, name))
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

// ------------------------------------------------------------ Stats

pub(super) fn usage_points(
    readings: &[Reading],
    name: &str,
    take: impl Fn(&ghostship_proto::ContainerUsage) -> Option<f64>,
) -> Vec<(i64, f64)> {
    readings
        .iter()
        .filter_map(|reading| {
            reading
                .container_usage
                .iter()
                .find(|used| used.name == name)
                .and_then(|used| take(used).map(|figure| (reading.at, figure)))
        })
        .collect()
}

fn stats_tab(
    machine: &Machine,
    container: &ghostship_proto::Container,
    name: &str,
    live: Option<&Result<ContainerLive, machines::Answer>>,
    readings: &[Reading],
    range: Range,
    pick: machines::Pick,
) -> Markup {
    let new_enough = has_feature(machine, ghostship_proto::inspect::FEATURE_CONTAINER_STATS);
    let network_reported = !matches!(live, Some(Ok(now)) if !now.network_reported);
    let cpu = usage_points(readings, name, |used| Some(f64::from(used.cpu_percent)));
    #[allow(clippy::cast_precision_loss)]
    let memory = usage_points(readings, name, |used| Some(used.memory_used as f64));
    #[allow(clippy::cast_precision_loss)]
    let network = usage_points(readings, name, |used| {
        (!used.network_missing).then(|| (used.receive + used.send) as f64)
    });
    let disk = usage_points(readings, name, disk_together);
    // The range links keep this container and this tab.
    let here = [
        machine.id.as_str(),
        "&name=",
        name,
        "&tab=",
        Tab::Stats.key(),
    ]
    .concat();
    html! {
        div.stats-columns {
            section.details-part aria-labelledby="stats-now" {
                h2 #stats-now { (words::STATS_NOW) }
                (crate::web::pages::machines_tabs::live_controls())
                div data-live="container-stats" {
                    @if container.state != "running" {
                        p { (words::STATS_NOT_RUNNING) }
                    } @else if !new_enough {
                        p.notice { (words::STATS_UPDATE) }
                    } @else {
                        @match live {
                            None => p { (words::STATS_NOT_RUNNING) },
                            Some(Err(answer)) => p.notice.notice-important role="status" { (words::answer(answer).1) },
                            Some(Ok(now)) => (now_table(now)),
                        }
                    }
                }
            }
            section.details-part.stats-over-time aria-labelledby="stats-over" {
                h2 #stats-over { (words::STATS_OVER_TIME) }
                (range_links(CONTAINERS_ONE, &here, range, pick))
                @if cpu.is_empty() {
                    p { (words::STATS_NO_HISTORY) }
                } @else {
                    (charts(cpu, memory, network_reported.then_some(network), (!disk.is_empty()).then_some(disk)))
                    @if !network_reported {
                        p { (words::STATS_NO_NETWORK) }
                    }
                }
            }
        }
    }
}

/// A reading's disk speed, read and written together, when its Ghostship
/// reported one (an older one, or an engine without block counts, did not).
#[allow(clippy::cast_precision_loss)]
pub(super) fn disk_together(used: &ghostship_proto::ContainerUsage) -> Option<f64> {
    match (used.disk_read, used.disk_write) {
        (None, None) => None,
        (read, write) => Some(read.unwrap_or(0).saturating_add(write.unwrap_or(0)) as f64),
    }
}

/// The container's processor, memory, network and disk speed over the
/// range, as the shared chart cards (with Average and Highest, and the hover).
fn charts(
    cpu: Vec<(i64, f64)>,
    memory: Vec<(i64, f64)>,
    network: Option<Vec<(i64, f64)>>,
    disk: Option<Vec<(i64, f64)>>,
) -> Markup {
    use crate::web::pieces::chart::{Chart, Series, Top, Unit, card, group};
    let from = cpu.first().map_or(0, |point| point.0);
    let to = cpu.last().map_or(from, |point| point.0);
    let one = |title, subtitle, unit, top, points| {
        card(&Chart {
            title,
            subtitle,
            unit,
            series: vec![Series {
                label: title,
                points,
            }],
            from,
            to,
            top,
            low: false,
        })
    };
    let mut cards = vec![
        one(
            words::STATS_GRAPH_CPU,
            words::STATS_SUB_CPU,
            Unit::Percent,
            Top::AtLeast(100.0),
            cpu,
        ),
        one(
            words::STATS_GRAPH_MEMORY,
            words::STATS_SUB_MEMORY,
            Unit::Bytes,
            Top::AtLeast(1.0),
            memory,
        ),
    ];
    if let Some(network) = network {
        cards.push(one(
            words::STATS_GRAPH_NETWORK,
            words::STATS_SUB_NETWORK,
            Unit::Speed,
            Top::AtLeast(1.0),
            network,
        ));
    }
    if let Some(disk) = disk {
        cards.push(one(
            words::STATS_GRAPH_DISK,
            words::STATS_SUB_DISK,
            Unit::Speed,
            Top::AtLeast(1.0),
            disk,
        ));
    }
    group(&cards)
}

fn now_table(now: &ContainerLive) -> Markup {
    let limit = (now.usage.memory_limit > 0).then_some(now.usage.memory_limit);
    html! {
        dl.fact-grid.fact-grid-narrow {
            (fact(words::STATS_PROCESSOR, html! { (words::container_cpu(now.usage.cpu_percent)) }))
            (fact(words::STATS_MEMORY, html! { (words::container_memory(now.usage.memory_used, limit)) }))
            @if now.network_reported {
                (fact(words::STATS_NETWORK, html! { (words::in_and_out(now.usage.receive, now.usage.send, words::STATS_IN, words::STATS_OUT)) }))
            } @else {
                (fact(words::STATS_NETWORK, html! { (words::STATS_NO_NETWORK) }))
            }
            (fact(words::STATS_DISK, html! { (words::in_and_out(now.block_read, now.block_write, words::STATS_READ, words::STATS_WRITTEN)) }))
            (fact(words::STATS_PROCESSES, html! { (now.pids) }))
        }
    }
}

// ------------------------------------------------------------ Logs

/// Search, time window, wrap, times and download (C1 task 7).
#[allow(clippy::too_many_arguments)]
fn logs_tab(
    machine: &Machine,
    name: &str,
    locked: bool,
    ask: &crate::web::pages::container_logs::LogsAsk,
    shown: Option<&crate::web::pages::container_logs::Shown>,
    explanations: &[crate::log_help::Explanation],
    zone: &jiff::tz::TimeZone,
) -> Markup {
    if locked {
        return html! { p.notice { (words::LOGS_OWNER_ONLY) } };
    }
    if !allows(machine, "logs") {
        return html! { p.notice { (words::LOGS_OFF) } };
    }
    match shown {
        Some(shown) => crate::web::pages::container_logs::logs_view(
            machine,
            name,
            ask,
            shown,
            explanations,
            zone,
        ),
        None => html! {},
    }
}

#[cfg(test)]
#[path = "../container_page_tests.rs"]
mod tests;
