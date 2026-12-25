//! Machines as a view (#323): how each machine is doing, for admins. A
//! password is enough (it only shows); pairing, removing, containers,
//! services, logs and powers stay on Settings → Host settings, behind two-step.
//! Members never see it (2026-11-28).

use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::machines::{self, Machine, Reading, conditions, words};
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, MACHINES, MACHINES_ONE, redirect, server_error,
};
use crate::web::pages::machines_shared::{machines_table, row_state, state_words};
use crate::web::pages::not_found;
use crate::web::pages::{machines_all, machines_cards};
use crate::web::text::Text;
use crate::web::ui::{Ui, empty_state, page_titled};
use crate::web::{Context, now};

/// A reading this old is not live.
const LIVE_WITHIN: i64 = 120;

/// `GET /machines`: a card for each machine (the default), or with
/// `?view=list` the table, with its search, filter and sort (the same table
/// as Settings → Host settings).
pub async fn list(who: AdminSession, context: Context) -> Response {
    // Stage 3: until a paired machine gives this page, it says how to pair.
    if let Some(answer) = crate::web::pages::pair_first::needs(&context, None).await {
        return answer;
    }
    let at = now();
    let found = context
        .state
        .db
        .read(move |db| {
            let mut rows = Vec::new();
            for machine in machines::list(db)? {
                let latest = machines::latest(db, &machine.id)?;
                let limits = machines::limits::get(db, &machine.id)?;
                let day = machines::readings_thinned(db, &machine.id, at - 24 * 3600, 3600)?;
                let trouble = conditions::list(db, &machine.id)?;
                rows.push((machine, latest, limits, day, trouble));
            }
            Ok::<_, rusqlite::Error>(rows)
        })
        .await;
    let found = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let ui = Ui::current();
    // The table unless the cards are asked for (approved 2026-12-18).
    let as_list = context.query.get("view") != Some("cards");
    let keep: Vec<(&str, String)> = ["show", "q", "view", "sort", "dir", "all"]
        .into_iter()
        .map(|name| (name, context.query.get(name).unwrap_or("").to_string()))
        .collect();
    if let Some(to) = machines_all::moved(context.query.get("tab").unwrap_or(""), &keep) {
        return redirect(&to);
    }
    let top = machines_all::Top::from_key(context.query.get("tab").unwrap_or(""));
    // C2 task 12: the Updates tab, when some machine allows `update`.
    let machine_list: Vec<Machine> = found.iter().map(|(m, ..)| m.clone()).collect();
    let shows_updates =
        machines::reach::GhostshipReach::from_machines(&machine_list).allows("update");
    let top = if top == machines_all::Top::Updates && !shows_updates {
        machines_all::Top::Machines
    } else {
        top
    };
    let (update_rows, windows) = if top == machines_all::Top::Updates {
        let ids: Vec<String> = machine_list.iter().map(|m| m.id.clone()).collect();
        let read = context
            .state
            .db
            .read(move |db| {
                use machines::update_window;
                let zone = crate::uptime::maintenance::site_zone(db)?;
                let mut windows = std::collections::HashMap::new();
                for id in ids {
                    let mut line = match update_window::get(db, &id)? {
                        Some(window) => update_window::next_open(&window, at, &zone)
                            .map(|next| {
                                words::updates_next_window(&update_window::shown(next, &zone))
                            })
                            .unwrap_or_else(|| words::UPDATES_NO_WINDOW.to_string()),
                        None => words::UPDATES_NO_WINDOW.to_string(),
                    };
                    let waiting = update_window::waiting(db, &id)?;
                    if !waiting.is_empty() {
                        line.push_str(words::SENTENCE_GAP);
                        line.push_str(&words::updates_queued(waiting.len()));
                    }
                    if waiting.iter().any(|item| item.missed) {
                        line.push(' ');
                        line.push_str(words::UPDATES_MISSED);
                    }
                    windows.insert(id, line);
                }
                Ok((machines::updates::all(db)?, windows))
            })
            .await;
        match read {
            Ok(read) => read,
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        }
    } else {
        (Vec::new(), std::collections::HashMap::new())
    };
    let said = context.query.get("answer").and_then(machines::take_answer);
    let usage_part = if top == machines_all::Top::Usage && !found.is_empty() {
        match usage_markup(&context, &found, &ui, at).await {
            Ok(markup) => Some(markup),
            Err(response) => return *response,
        }
    } else {
        None
    };
    // Rows from a host that is offline, or connected but quiet, say when
    // they are from (the same live window as the cards).
    let live = crate::web::pages::machines_services::Freshness {
        connected: found
            .iter()
            .filter(|(machine, ..)| hub.is_connected(&machine.id))
            .map(|(machine, latest, ..)| {
                (
                    machine.id.clone(),
                    latest.as_ref().map(|reading| reading.at),
                )
            })
            .collect(),
        live_within: LIVE_WITHIN,
    };
    // Hosts > Disks and pools: each host's latest disk space and pools.
    let disks_part = (top == machines_all::Top::Disks).then(|| {
        use crate::web::pages::machines_disks::{Show, base, disks_tab};
        let rows: Vec<_> = found
            .iter()
            .map(|(machine, latest, limits, ..)| (machine.clone(), latest.clone(), *limits))
            .collect();
        let show = Show::from_key(context.query.get("show").unwrap_or(""));
        let view = crate::web::pieces::list::View::read(&base(show), |key| {
            context.query.get(key).map(str::to_string)
        });
        disks_tab(&rows, &live, show, &view, at)
    });
    // Hosts > Services: every host's kept system services.
    let services_part = if top == machines_all::Top::Services {
        use crate::web::pages::machines_services::{Show, base, services_tab};
        let machines = machine_list.clone();
        let read = context
            .state
            .db
            .read(move |db| {
                machines
                    .into_iter()
                    .map(|machine| {
                        let rows = machines::units::list(db, &machine.id)?;
                        Ok((machine, rows))
                    })
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await;
        let found = match read {
            Ok(found) => found,
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        };
        let show = Show::from_key(context.query.get("show").unwrap_or(""));
        let view = crate::web::pieces::list::View::read(&base(show), |key| {
            context.query.get(key).map(str::to_string)
        });
        Some(services_tab(&found, &live, show, &view, at))
    } else {
        None
    };
    // Hosts > Containers: the Containers section's own list, for every host.
    let containers_part = if top == machines_all::Top::Containers {
        let shown: Vec<(Machine, Option<Reading>)> = found
            .iter()
            .filter(|(machine, ..)| machine.paired)
            .map(|(machine, latest, ..)| (machine.clone(), latest.clone()))
            .collect();
        crate::web::pages::containers_section::containers_part(&context, &who, &shown, None).await
    } else {
        html! {}
    };
    // Kept system services, counted for the table's column.
    let services_counts = if top == machines_all::Top::Machines && as_list {
        let ids: Vec<String> = machine_list.iter().map(|m| m.id.clone()).collect();
        context
            .state
            .db
            .read(move |db| {
                let mut counts = std::collections::HashMap::new();
                for id in ids {
                    let units = machines::units::list(db, &id)?;
                    let failed = units.iter().filter(|u| u.active == "failed").count();
                    counts.insert(id, (units.len(), failed));
                }
                Ok::<_, rusqlite::Error>(counts)
            })
            .await
            .unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };
    // The bell's panel: one host's alert limits over the list.
    let panel = match context.query.get("alerts") {
        Some(id) => match found.iter().find(|(machine, ..)| machine.id == id) {
            Some((machine, _, limits, ..)) => {
                alerts_panel(&context, who.account_id(), machine, limits, MACHINES).await
            }
            None => html! {},
        },
        None => html! {},
    };
    // Ghostship's version is for a two-step session only.
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let main = html! {
        // M2: no sentence at the top, only the tabs; the name stays for
        // screen readers and the page's outline.
        h1.visually-hidden { (words::SERVERS_TITLE) }
        @if found.is_empty() {
            (empty_state(&ui, Text::MachinesViewNone, Text::MachinesViewNoneAdminHow, Some(ADMIN_MACHINES)))
        } @else {
            (machines_all::nav(top, shows_updates))
            @if let Some((ok, said)) = &said {
                @if *ok { p.notice role="status" { (said) } } @else { p.notice.notice-important role="status" { (said) } }
            }
            @if let Some(part) = &disks_part {
                (part)
            } @else if let Some(part) = &services_part {
                (part)
            } @else if top == machines_all::Top::Updates {
                (crate::web::pages::machines_updates::updates_tab(
                    &update_rows,
                    &machine_list,
                    crate::web::pages::machines_updates::UpdatesShow::from_key(context.query.get("show").unwrap_or("")),
                    context.query.get("q").unwrap_or(""),
                    &windows,
                    context.query.get("all") == Some("1"),
                ))
            } @else if let Some(usage) = usage_part {
                (usage)
            } @else if top == machines_all::Top::Containers {
                (containers_part)
            } @else {
            // M2: the servers at the top and centre; the view and live
            // updates in a side panel on the right. M4: the Usage switch is
            // gone; the Usage tab is the one way there.
            div.servers-layout {
            div.servers-main {
            // The view choice and live updates sit above the list, which
            // keeps the full width (desktop first).
            // Cards: the view choice and live updates above them. The list
            // carries the choice in its own bar.
            div.servers-toolbar {
                @if !as_list { (view_choice(false)) }
                (crate::web::pages::machines_tabs::live_controls())
                a.button.hosts-add href=([crate::web::pages::common::ADMIN_MACHINES, "#add"].concat()) { (words::ADD_HOST_BUTTON) }
            }
            @if as_list {
                // A host whose containers couldn't be read says why here too
                // (#520); the cards carry their own.
                div data-live="hosts-problems" {
                    (machines_cards::read_problems(found.iter().map(|(machine, ..)| machine)))
                }
                @let view = machines::table::View::from_query(|name| context.query.get(name).map(str::to_string));
                @let rows: Vec<machines::table::Row<'_>> = found
                    .iter()
                    .map(|(machine, reading, limits, _, _)| machines::table::Row {
                        machine,
                        reading: reading.as_ref(),
                        state: row_state(&hub, machine),
                        limits: *limits,
                        services: services_counts.get(&machine.id).copied(),
                    })
                    .collect();
                (machines_table(rows, &view, |machine| [MACHINES_ONE, "?id=", machine.id.as_str()].concat(), two_step, view_choice(true), Some(&row_links)))
            } @else {
                (cards_page(&hub, &found, at))
            }
            }
            }
            }
            (panel)
        }
    };
    let title = if top == machines_all::Top::Machines {
        words::SERVERS_TITLE.to_string()
    } else {
        crate::web::ui::tab_title(&ui, top.name(), words::SERVERS_TITLE)
    };
    page_titled(&ui, &title, false, main)
}

/// A row's or card's bell (its alert limits, over the list) and the way to
/// the host's settings: pause, rename, remove.
fn row_links(machine: &Machine) -> Markup {
    use crate::web::pages::admin_machines::panel_address;
    use crate::web::shell::icon;
    let alerts = panel_address(MACHINES, &machine.id, false, None);
    let settings = [ADMIN_MACHINE, "?id=", machine.id.as_str()].concat();
    html! {
        span.ct-qa {
            a href=(alerts) title=(words::HOSTS_ALERTS) aria-label=(words::hosts_alerts_for(&machine.name)) { (icon("bell")) }
            a href=(settings) title=(words::CT_MORE_LABEL) aria-label=(words::hosts_more_for(&machine.name)) { (icon("ellipsis")) }
        }
    }
}

/// The side panel with one host's alert limits, or every host's at once.
/// Saving needs two-step sign-in, which the form's address asks for.
async fn alerts_panel(
    context: &Context,
    account: crate::auth::AccountId,
    machine: &Machine,
    limits: &machines::limits::Limits,
    page: &str,
) -> Markup {
    use crate::web::pages::admin_machines::{limits_all_form, limits_form, panel_address};
    let id = machine.id.as_str();
    let locked =
        crate::web::pages::admin_machines::owners_machine_for_co_admin(context, account, id)
            .await
            .unwrap_or(true);
    let every = context.query.get("every") == Some("1");
    let back = if page == MACHINES { "list" } else { "host" };
    let close = if page == MACHINES {
        MACHINES.to_string()
    } else {
        [MACHINES_ONE, "?id=", id].concat()
    };
    let said = context.query.get("limits");
    let ui = Ui::current();
    html! {
        aside.host-sheet aria-label=(words::HOSTS_ALERTS) {
            div.host-sheet-head {
                h2 { (words::HOSTS_ALERTS) }
                a.button.button-secondary href=(close) data-sheet-close { (words::HOSTS_CLOSE) }
            }
            p.hint { (words::HOSTS_ALERTS_WHERE) (words::SPACE) a href=(crate::web::pages::common::ADMIN_ALERTS_PAGE) { (words::HOSTS_ALERTS_WHERE_LINK) } }
            (crate::web::pieces::tabs::choice(words::HOSTS_ALERTS_FOR, &[
                crate::web::pieces::tabs::Choice {
                    href: panel_address(page, id, false, None),
                    label: &machine.name,
                    count: None,
                    chosen: !every,
                },
                crate::web::pieces::tabs::Choice {
                    href: panel_address(page, id, true, None),
                    label: words::HOSTS_ALL,
                    count: None,
                    chosen: every,
                },
            ]))
            @if every {
                @match said {
                    Some("saved") => p role="status" { (words::LIMITS_SAVED) },
                    Some("refused") => p role="alert" { (words::LIMITS_REFUSED) },
                    _ => {}
                }
                (limits_all_form(&ui, Some((id, back))))
            } @else if locked {
                p.hint { (words::HOST_LIMITS_LOCKED) }
            } @else {
                (limits_form(&ui, machine, limits, said, back))
            }
        }
    }
}

/// Cards or List, as one shared choice.
fn view_choice(as_list: bool) -> Markup {
    use crate::web::pieces::tabs::{Choice, choice};
    choice(
        words::SERVERS_SIDE,
        &[
            Choice {
                href: words::list_address(MACHINES),
                label: words::VIEW_LIST,
                count: None,
                chosen: as_list,
            },
            Choice {
                href: words::cards_address(MACHINES),
                label: words::VIEW_CARDS,
                count: None,
                chosen: !as_list,
            },
        ],
    )
}

/// The Usage tab for all machines: what is busiest, when, and what is
/// filling up. Its own reads, so the other tabs don't pay for them.
async fn usage_markup(
    context: &Context,
    found: &[Found],
    ui: &Ui,
    at: i64,
) -> Result<Markup, Box<Response>> {
    use machines::usage::By;
    let range = machines::range::Range::from_key(context.query.get("range").unwrap_or(""));
    let range = if range == machines::range::Range::Quarter || range == machines::range::Range::Week
    {
        range
    } else {
        machines::range::Range::Day
    };
    let by = By::from_key(context.query.get("by").unwrap_or(""));
    let wanted = context.query.get("id").unwrap_or("").to_string();
    let chosen: Option<String> = found
        .iter()
        .find(|(machine, ..)| machine.id == wanted)
        .map(|(machine, ..)| machine.id.clone());
    let ids: Vec<(String, String)> = found
        .iter()
        .filter(|(machine, ..)| chosen.as_deref().is_none_or(|id| id == machine.id))
        .map(|(machine, ..)| (machine.id.clone(), machine.name.clone()))
        .collect();
    let (pick, ask) = (chosen.clone(), range);
    let read = context
        .state
        .db
        .read(move |db| {
            let top = machines::usage::top(db, pick.as_deref(), at, at - ask.seconds(), by)?;
            let mut readings = Vec::new();
            let mut filling = Vec::new();
            for (id, name) in &ids {
                readings.extend(machines::readings_thinned(
                    db,
                    id,
                    at - 7 * 24 * 3600,
                    3600,
                )?);
                let days: Vec<(i64, f64)> = machines::days(db, id)?
                    .into_iter()
                    .map(|day| (day.day, day.disk_max))
                    .collect();
                filling.push((name.clone(), days));
            }
            Ok::<_, rusqlite::Error>((top, readings, filling))
        })
        .await;
    let (top, readings, filling) = match read {
        Ok(read) => read,
        Err(error) => {
            return Err(Box::new(server_error(crate::auth::AuthError::Db(error))));
        }
    };
    let times = machines_all::hour_of_day(&readings, &ui.time_zone);
    let all: Vec<Machine> = found.iter().map(|(machine, ..)| machine.clone()).collect();
    Ok(html! {
        (machines_all::usage_tab(&machines_all::UsageData {
            machines: &all,
            chosen: chosen.as_deref(),
            range,
            by,
            top: &top,
            times: &times,
            filling: &filling,
        }))
    })
}

/// The containers table's extra columns (C6 Task 10): when each container was made, from the
/// kept inventories, and its writable layer, from each machine's storage answer (kept a minute
/// by the hub). Machines are asked together and waited for at most 3 seconds; a slower answer
/// still fills the hub's copy for the next look.
/// `sizes`: also ask each host for its containers' disk use (Table only;
/// it waits up to 3 seconds).
pub(crate) async fn table_extra(
    context: &Context,
    found: &[Machine],
    sizes: bool,
) -> machines_all::TableExtra {
    use ghostship_proto::storage::FEATURE_CONTAINER_SIZES;
    let mut extra = machines_all::TableExtra::default();
    let ids: Vec<String> = found.iter().map(|machine| machine.id.clone()).collect();
    let created = context
        .state
        .db
        .read(move |db| {
            let (mut out, mut stacks, mut ips) = (
                std::collections::HashMap::new(),
                std::collections::HashMap::new(),
                std::collections::HashMap::new(),
            );
            for id in &ids {
                if let Some(inventory) = machines::inventory::get(db, id)? {
                    for container in inventory.containers {
                        if let Some(project) = container.project {
                            stacks.insert((id.clone(), container.name.clone()), project);
                        }
                        if let Some(ip) = container.networks.iter().find_map(|net| net.ipv4.clone())
                        {
                            ips.insert((id.clone(), container.name.clone()), ip);
                        }
                        out.insert((id.clone(), container.name), container.created);
                    }
                }
            }
            Ok::<_, rusqlite::Error>((out, stacks, ips))
        })
        .await;
    let newer = context.state.db.read(machines::updates::all).await;
    if let Ok(rows) = newer {
        extra.newer = rows
            .into_iter()
            .filter(|row| row.state == ghostship_proto::updates::UpdateState::Newer)
            // Only where updating is still allowed, as on "What is changing".
            .filter(|row| {
                found.iter().any(|machine| {
                    machine.id == row.machine_id
                        && machine.allowed.iter().any(|word| word == "update")
                })
            })
            .map(|row| (row.machine_id, row.container))
            .collect();
    }
    if let Ok((created, stack, ip)) = created {
        extra.created = created;
        extra.stack = stack;
        extra.ip = ip;
    }
    if !sizes {
        return extra;
    }
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    let asks: Vec<_> = found
        .iter()
        .filter(|machine| {
            machine
                .features
                .iter()
                .any(|word| word == FEATURE_CONTAINER_SIZES)
        })
        .map(|machine| {
            let (db, id) = (context.state.db.clone(), machine.id.clone());
            let ask = tokio::spawn(async move { machines::Hub::new(db).storage(&id).await });
            (machine.id.clone(), ask)
        })
        .collect();
    for (id, ask) in asks {
        if let Ok(Ok(Ok(storage))) = tokio::time::timeout_at(deadline, ask).await {
            for space in storage.container_sizes {
                extra.disk.insert((id.clone(), space.name), space.size_rw);
            }
        }
    }
    extra
}

type Found = (
    Machine,
    Option<Reading>,
    machines::limits::Limits,
    Vec<Reading>,
    Vec<conditions::Condition>,
);

fn cards_page(hub: &machines::Hub, found: &[Found], at: i64) -> Markup {
    let link = |machine: &Machine| [MACHINES_ONE, "?id=", machine.id.as_str()].concat();
    let live_of = |machine: &Machine, reading: Option<&Reading>| {
        hub.is_connected(&machine.id) && reading.is_some_and(|r| at - r.at <= LIVE_WITHIN)
    };
    let mut attention: Vec<(&Machine, &conditions::Condition)> = found
        .iter()
        .flat_map(|(machine, _, _, _, trouble)| trouble.iter().map(move |t| (machine, t)))
        .collect();
    attention.sort_by_key(|(_, condition)| condition.level != conditions::Level::Critical);
    html! {
        div data-live="cards" {
        (machines_cards::attention(&attention, link))
        div.machine-cards {
            @for (machine, reading, limits, day, _) in found {
                @let live = live_of(machine, reading.as_ref());
                (machines_cards::card(
                    machine,
                    &link(machine),
                    state_words(hub, machine),
                    live,
                    &machines_cards::Numbers::of(reading.as_ref(), live),
                    limits,
                    &machines_cards::hourly(day, at),
                    at,
                    row_links(machine),
                ))
            }
        }
        (machines_cards::read_problems(found.iter().map(|(machine, ..)| machine)))
        }
    }
}

/// The range to draw: the 1 minute view only where it is on offer (a Ghostship
/// that has it, a tab that shows it), else an hour.
fn live_range(
    range: crate::machines::range::Range,
    tab: crate::web::pages::machines_tabs::Tab,
    machine: &Machine,
    all: bool,
) -> crate::machines::range::Range {
    use crate::machines::range::Range;
    if range == Range::Live && !crate::web::pages::machine_overview::live_here(machine, tab, all) {
        Range::Hour
    } else {
        range
    }
}

/// `GET /machines/one?id=&tab=`: one machine, in tabs (#519). Each tab is a
/// link; an unknown tab is the Overview and an unknown machine is a 404.
pub async fn one(who: AdminSession, context: Context) -> Response {
    // Stage 3: until a paired machine gives this page, it says how to pair.
    if let Some(answer) = crate::web::pages::pair_first::needs(&context, None).await {
        return answer;
    }
    use crate::machines::range::Range;
    use crate::web::pages::machines_tabs::{self as tabs, Tab};
    let id = context.query.get("id").unwrap_or("").to_string();
    // Stacks live under Containers now (five-item menu, 2026-12-17).
    if context.query.get("tab") == Some("stacks") {
        return redirect(&tabs::stacks_address(&id));
    }
    // A host's containers are the Containers section's, filtered to it; so
    // are its old engine tabs, each to the same part there.
    match context.query.get("tab").unwrap_or("") {
        "console" => return redirect(&tabs::containers_address(&id)),
        part @ ("images" | "volumes" | "networks" | "events" | "engine" | "logs") => {
            return redirect(
                &[
                    crate::web::pages::common::CONTAINERS,
                    "?part=",
                    part,
                    "&host=",
                    &crate::web::form::percent_encode(&id),
                ]
                .concat(),
            );
        }
        _ => {}
    }
    let tab = Tab::from_key(context.query.get("tab").unwrap_or(""));
    let range = Range::from_key(context.query.get("range").unwrap_or(""));
    let zone = Ui::current().time_zone.clone();
    let custom = crate::machines::range::Custom::from_query(
        context.query.get("from").unwrap_or(""),
        context.query.get("to").unwrap_or(""),
        &zone,
        now(),
    );
    let pick = machines::Pick::from_key(context.query.get("stat").unwrap_or(""));
    let at = now();
    let view = crate::web::pages::machine_overview::HostView::read(|name| {
        context.query.get(name).map(str::to_string)
    });
    let all_on_one_page = view.all;
    // The 1 minute view's refresh asks for the charts only: nothing else is read.
    let part_wanted = context.query.get("part") == Some("live");
    let open_drive: Option<String> = context.query.get("drive").map(str::to_string);
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(machine) = machines::get(db, &id)? else {
                return Ok(None);
            };
            let range = live_range(range, tab, &machine, all_on_one_page);
            // The 1 minute view's refresh: the machine, its latest reading, its
            // limits and alerts, and nothing else.
            let lean = part_wanted && range == Range::Live;
            let latest = machines::latest(db, &id)?;
            let limits = machines::limits::get(db, &id)?;
            let day = if lean {
                Vec::new()
            } else {
                machines::readings_thinned(db, &id, at - 24 * 3600, 3600)?
            };
            let conditions = conditions::list(db, &id)?;
            let units = if lean {
                Vec::new()
            } else {
                machines::units::list(db, &id)?
            };
            let uplinks = if lean {
                Vec::new()
            } else {
                crate::network::lldp::of(db, &id)?
            };
            let vms = if lean {
                Vec::new()
            } else {
                crate::network::vms::shown(db, &id)?
            };
            let switch_problems = if lean {
                Vec::new()
            } else {
                crate::network::switches::problems_of(db, &id, at)?
            };
            // Only the tab that draws them asks for the long stretches. The
            // 1 minute view's come from the host itself, below, not the database.
            let readings = if range == Range::Live {
                Vec::new()
            } else if let (Tab::Usage, Some(custom)) = (tab, custom) {
                machines::readings_picked(
                    db,
                    &id,
                    custom.since,
                    custom.until,
                    custom.bucket(),
                    pick,
                )?
            } else if tab == Tab::Usage && range != Range::Quarter {
                machines::readings_picked(
                    db,
                    &id,
                    at - range.seconds(),
                    i64::MAX,
                    range.bucket(),
                    pick,
                )?
            } else if crate::web::pages::machine_overview::charted(tab)
                && crate::web::pages::machine_overview::shown_range(range) == Range::Month
            {
                machines::hours::readings(db, &id, at - Range::Month.seconds(), pick)?
            } else if crate::web::pages::machine_overview::charted(tab) {
                let shown = crate::web::pages::machine_overview::shown_range(range);
                machines::readings_picked(
                    db,
                    &id,
                    at - shown.seconds(),
                    i64::MAX,
                    shown.bucket().max(10),
                    pick,
                )?
            } else {
                Vec::new()
            };
            let drive_notes = if lean {
                Vec::new()
            } else {
                machines::drive_notes::all(db, &id)?
            };
            let host_details = if lean {
                Default::default()
            } else {
                machines::host_details::of(db, &id)?
            };
            // Also in a lean answer: they decide how a drive is judged.
            let drive_limits = machines::drive_limits::all(db, &id)?;
            // The attribute table of one drive, when its details are open.
            let attributes = match (tab == Tab::Drives, open_drive.as_deref()) {
                (true, Some(device)) => {
                    let model = machines::latest(db, &id)?
                        .and_then(|r| r.drives.into_iter().find(|d| d.device == device))
                        .map(|d| d.model)
                        .unwrap_or_default();
                    machines::drive_attributes::history(
                        db,
                        &id,
                        device,
                        &model,
                        at - 30 * 24 * 3600,
                    )?
                }
                _ => Vec::new(),
            };
            let week = if tab == Tab::Drives {
                machines::readings_thinned(db, &id, at - 7 * 24 * 3600, 3600)?
            } else {
                Vec::new()
            };
            let days = if tab == Tab::Usage && range == Range::Quarter && custom.is_none() {
                machines::days(db, &id)?
            } else {
                Vec::new()
            };
            Ok::<_, rusqlite::Error>(Some((
                machine,
                latest,
                limits,
                day,
                conditions,
                units,
                uplinks,
                vms,
                switch_problems,
                readings,
                week,
                days,
                drive_notes,
                drive_limits,
                host_details,
                attributes,
            )))
        })
        .await;
    let (
        machine,
        latest,
        limits,
        day,
        conditions,
        units,
        uplinks,
        vms,
        switch_problems,
        readings,
        week,
        days,
        drive_notes,
        drive_limits,
        host_details,
        attributes,
    ) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => return not_found::missing(&context).await,
        Ok(Some(found)) => found,
    };
    let hub = machines::Hub::new(context.state.db.clone());
    // The 1 minute view is only for a Ghostship that offers it, on a tab that has it.
    let range = live_range(range, tab, &machine, all_on_one_page);
    let lean = part_wanted && range == Range::Live;
    // Its figures come from the host a second at a time, and are never stored.
    let (readings, live_failed) = if range == Range::Live {
        match hub.host_live(&machine.id).await {
            Ok(samples) => (samples, false),
            Err(_) => (Vec::new(), true),
        }
    } else {
        (readings, false)
    };
    let containers_every = if range == Range::Live {
        hub.host_live_containers_every(&machine.id)
    } else {
        0
    };
    // Where it is plugged in, for next time (Scanopy P5): at most once a
    // minute, and only for a two-step session, as this is a GET (#390).
    if tab == Tab::Overview
        && !lean
        && machine.allowed.iter().any(|word| word == "lldp")
        && matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)))
        && crate::network::lldp::may_ask(&machine.id, at)
    {
        hub.send(&machine.id, crate::network::lldp::request(at).1);
    }
    // Its virtual machines, for next time (S4): the same.
    if tab == Tab::Overview
        && !lean
        && machine.allowed.iter().any(|word| word == "vms")
        && matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)))
        && crate::network::vms::may_ask(&machine.id, at)
    {
        hub.send(&machine.id, crate::network::vms::request(at).1);
    }
    let live =
        hub.is_connected(&machine.id) && latest.as_ref().is_some_and(|r| at - r.at <= LIVE_WITHIN);
    let hours = machines_cards::hourly(&day, at);
    // A Co-Admin sees the Admin's own drives' names but can't change them (#211).
    let limits_locked = tab == Tab::Drives
        && crate::web::pages::admin_machines::owners_machine_for_co_admin(
            &context,
            who.account_id(),
            &machine.id,
        )
        .await
        .unwrap_or(true);
    // The alert limits are behind the bell, in a panel over the page.
    let host_panel = if context.query.get("alerts").is_some() && machine.paired {
        alerts_panel(&context, who.account_id(), &machine, &limits, MACHINES_ONE).await
    } else {
        html! {}
    };
    let one = tabs::One {
        machine: &machine,
        latest: latest.as_ref(),
        readings: &readings,
        week: &week,
        days: &days,
        units: &units,
        drive_notes: &drive_notes,
        drive_limits: &drive_limits,
        limit_said: context.query.get("limit"),
        details: &host_details,
        two_step: matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_))),
        drive: context.query.get("drive").filter(|_| tab == Tab::Drives),
        attributes: &attributes,
        attributes_all: context.query.get("attributes") == Some("all"),
        uplinks: &uplinks,
        vms: &vms,
        switch_problems: &switch_problems,
        conditions: &conditions,
        limits: &limits,
        hours: &hours,
        live,
        live_failed,
        containers_every,
        range,
        pick,
        custom,
        zone: &zone,
        now: at,
        limits_locked,
        view,
    };
    // The 1 minute view's refresh swaps this one part and nothing else.
    if lean {
        return axum::response::Html(
            html! { div.machine-tab data-live="tab" { (tabs::draw(tab, &one)) } }.into_string(),
        )
        .into_response();
    }
    // The host's containers: their own tab, and under the charts when all is
    // on one page.
    let wants_containers = tab == Tab::Containers || (tab == Tab::Overview && one.view.all);
    let containers = if wants_containers && !machine.allowed.iter().any(|w| w == "containers") {
        // Turned off on that host: say so, not an empty or old list (#520).
        tabs::empty(&tabs::Missing::NotAllowed("containers"))
    } else if wants_containers {
        let shown = [(machine.clone(), latest.clone())];
        crate::web::pages::containers_section::containers_part(
            &context,
            &who,
            &shown,
            Some(&machine.id),
        )
        .await
    } else {
        html! {}
    };
    // Its own address, for a two-step session: the first it reports.
    let address = if one.two_step {
        let id = machine.id.clone();
        context
            .state
            .db
            .read(move |db| crate::uptime::on_host::own_addresses(db, &id))
            .await
            .ok()
            .and_then(|all| all.lines().next().map(str::to_string))
    } else {
        None
    };
    let ui = Ui::current();
    // What an action on this host came to (making a container, a pod, a
    // rename): those come back to this page, so it says so, once.
    let said = context.query.get("answer").and_then(machines::take_answer);
    let main = html! {
        (crate::web::pages::machine_overview::header(&one, tab, &crate::web::pages::machine_overview::Header {
            state: state_words(&hub, &machine),
            up: hub.is_connected(&machine.id),
            address: address.as_deref(),
        }))
        (tabs::nav(&machine.id, tab, &one.counts()))
        @if let Some((ok, said)) = &said {
            @if *ok { p.notice role="status" { (said) } } @else { p.notice.notice-important role="status" { (said) } }
        }
        // Read from the host as it is opened, so never refreshed by itself.
        @if tab == Tab::System {
            (crate::web::pages::machines_system::body(&context, who.account_id(), &one).await)
        } @else { div.machine-tab data-live="tab" {
            (tabs::draw(tab, &one))
            (containers)
            @if tab == Tab::Overview && one.view.all {
                @if let Some(reading) = one.latest { (tabs::host_more(&one, reading)) }
            }
        } }
        (host_panel)
        @if tab == Tab::Drives {
            (crate::web::pages::machines_limits::section(&one))
            (tabs::drive_notes_form(&one))
        }
        p { a href=([ADMIN_MACHINE, "?id=", machine.id.as_str()].concat()) { (ui.t(Text::MachinesViewManageLink)) } }
    };
    let title = if tab == Tab::Overview {
        machine.name.clone()
    } else {
        crate::web::ui::tab_title(&ui, tab.name(), &machine.name)
    };
    page_titled(&ui, &title, false, main)
}
