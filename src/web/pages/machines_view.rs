//! Machines as a view (#323): how each machine is doing, for admins. A
//! password is enough (it only shows); pairing, removing, containers,
//! services, logs and powers stay on Settings → Hosts, behind two-step.
//! Members never see it (2026-11-28).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::machines::{self, Machine, Reading, conditions, words};
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, MACHINES, MACHINES_ONE, server_error,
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
/// as Settings → Hosts).
pub async fn list(_who: AdminSession, context: Context) -> Response {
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
    let as_list = context.query.get("view") == Some("list");
    let top = machines_all::Top::from_key(context.query.get("tab").unwrap_or(""));
    let container_count: usize = found.iter().map(|(m, ..)| m.containers.len()).sum();
    // C2 task 12: the Updates tab, when some machine allows `update`.
    let machine_list: Vec<Machine> = found.iter().map(|(m, ..)| m.clone()).collect();
    let shows_updates =
        machines::reach::GhostshipReach::from_machines(&machine_list).allows("update");
    // C3: the Stacks tab, when some machine shows its stacks.
    let shows_stacks = machine_list
        .iter()
        .any(crate::web::pages::machines_stacks::shown);
    let top = if (top == machines_all::Top::Updates && !shows_updates)
        || (top == machines_all::Top::Stacks && !shows_stacks)
    {
        machines_all::Top::Machines
    } else {
        top
    };
    let stack_rows = if top == machines_all::Top::Stacks {
        let list = machine_list.clone();
        let read = context
            .state
            .db
            .read(move |db| {
                let mut rows = Vec::new();
                for machine in list {
                    let seat = crate::stacks::store::seat_of(db, &machine.id)?;
                    let stored = crate::stacks::store::get(db, &machine.id)?;
                    rows.push(crate::web::pages::machines_stacks::Row {
                        machine,
                        seat,
                        stored,
                    });
                }
                Ok::<_, rusqlite::Error>(rows)
            })
            .await;
        match read {
            Ok(rows) => rows,
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        }
    } else {
        Vec::new()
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
    let arrange = machines_all::Arrange::from_query(
        context.query.get("view").unwrap_or(""),
        context.query.get("sort").unwrap_or(""),
        context.query.get("dir").unwrap_or(""),
    );
    let extra =
        if top == machines_all::Top::Containers && arrange.layout == machines_all::Layout::Table {
            table_extra(&context, &found).await
        } else {
            machines_all::TableExtra::default()
        };
    let main = html! {
        // M2: no sentence at the top, only the tabs; the name stays for
        // screen readers and the page's outline.
        h1.visually-hidden { (words::SERVERS_TITLE) }
        @if found.is_empty() {
            (empty_state(&ui, Text::MachinesViewNone, Text::MachinesViewNoneAdminHow, Some(ADMIN_MACHINES)))
        } @else {
            (machines_all::nav(top, container_count, shows_updates, shows_stacks))
            @if let Some((ok, said)) = &said {
                @if *ok { p.notice role="status" { (said) } } @else { p.notice.notice-important role="status" { (said) } }
            }
            @if top.is_soon() {
                (machines_all::soon_tab(top))
            } @else if top == machines_all::Top::Stacks {
                (crate::web::pages::machines_stacks::all_stacks(&ui, &stack_rows, context.query.get("q").unwrap_or("")))
            } @else if top == machines_all::Top::Updates {
                (crate::web::pages::machines_updates::updates_tab(
                    &update_rows,
                    &machine_list,
                    crate::web::pages::machines_updates::UpdatesShow::from_key(context.query.get("show").unwrap_or("")),
                    context.query.get("q").unwrap_or(""),
                    &windows,
                    context.query.get("all") == Some("1"),
                ))
            } @else if top == machines_all::Top::Containers {
                @let rows: Vec<(Machine, Option<Reading>)> = found.iter().map(|(m, r, ..)| (m.clone(), r.clone())).collect();
                (crate::web::pages::machines_tabs::live_controls())
                div data-live="all-containers" {
                    (machines_all::containers(
                        &rows,
                        &|machine, reading| hub.is_connected(&machine.id) && reading.is_some_and(|r| at - r.at <= LIVE_WITHIN),
                        machines_all::Show::from_key(context.query.get("show").unwrap_or("")),
                        context.query.get("q").unwrap_or(""),
                        arrange,
                        context.query.get("all") == Some("1"),
                        &extra,
                    ))
                }
            } @else if let Some(usage) = usage_part {
                (usage)
            } @else {
            // M2: the servers at the top and centre; the view and live
            // updates in a side panel on the right. M4: the Usage switch is
            // gone; the Usage tab is the one way there.
            div.servers-layout {
            div.servers-main {
            @if as_list {
                @let view = machines::table::View::from_query(|name| context.query.get(name).map(str::to_string));
                @let rows: Vec<machines::table::Row<'_>> = found
                    .iter()
                    .map(|(machine, reading, limits, _, _)| machines::table::Row {
                        machine,
                        reading: reading.as_ref(),
                        state: row_state(&hub, machine),
                        limits: *limits,
                    })
                    .collect();
                (machines_table(&ui, rows, &view, |machine| [MACHINES_ONE, "?id=", machine.id.as_str()].concat(), false))
            } @else {
                (cards_page(&hub, &found, at))
            }
            }
            aside.servers-side aria-labelledby="servers-side-title" {
                h2 #servers-side-title { (words::SERVERS_SIDE) }
                p.view-choice {
                    @if as_list {
                        a href=(MACHINES) { (words::VIEW_CARDS) } (words::DOT) strong { (words::VIEW_LIST) }
                    } @else {
                        strong { (words::VIEW_CARDS) } (words::DOT) a href=(words::list_address(MACHINES)) { (words::VIEW_LIST) }
                    }
                }
                @if !as_list {
                    (crate::web::pages::machines_tabs::live_controls())
                }
            }
            }
            }
        }
    };
    page_titled(&ui, words::SERVERS_TITLE, false, main)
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
async fn table_extra(context: &Context, found: &[Found]) -> machines_all::TableExtra {
    use ghostship_proto::storage::FEATURE_CONTAINER_SIZES;
    let mut extra = machines_all::TableExtra::default();
    let ids: Vec<String> = found
        .iter()
        .map(|(machine, ..)| machine.id.clone())
        .collect();
    let created = context
        .state
        .db
        .read(move |db| {
            let mut out = std::collections::HashMap::new();
            for id in &ids {
                if let Some(inventory) = machines::inventory::get(db, id)? {
                    for container in inventory.containers {
                        out.insert((id.clone(), container.name), container.created);
                    }
                }
            }
            Ok::<_, rusqlite::Error>(out)
        })
        .await;
    if let Ok(created) = created {
        extra.created = created;
    }
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    let asks: Vec<_> = found
        .iter()
        .filter(|(machine, ..)| {
            machine
                .features
                .iter()
                .any(|word| word == FEATURE_CONTAINER_SIZES)
        })
        .map(|(machine, ..)| {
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
    let tiles: Vec<machines_cards::MachineContainers<'_>> = found
        .iter()
        .map(|(machine, reading, _, _, _)| {
            let live = live_of(machine, reading.as_ref());
            let list = machine
                .containers
                .iter()
                .map(|container| {
                    let cpu = reading.as_ref().filter(|_| live).and_then(|r| {
                        r.container_usage
                            .iter()
                            .find(|usage| usage.name == container.name)
                            .map(|usage| usage.cpu_percent)
                    });
                    (container.clone(), cpu)
                })
                .collect();
            (machine, list)
        })
        .collect();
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
                ))
            }
        }
        (machines_cards::container_tiles(&tiles, 12))
        }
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
    use crate::web::pages::machines_tabs::{self as tabs, Show, Tab};
    let id = context.query.get("id").unwrap_or("").to_string();
    let tab = Tab::from_key(context.query.get("tab").unwrap_or(""));
    let range = Range::from_key(context.query.get("range").unwrap_or(""));
    let zone = Ui::current().time_zone.clone();
    let custom = crate::machines::range::Custom::from_query(
        context.query.get("from").unwrap_or(""),
        context.query.get("to").unwrap_or(""),
        &zone,
        now(),
    );
    let show = Show::from_key(context.query.get("show").unwrap_or(""));
    let pick = machines::Pick::from_key(context.query.get("stat").unwrap_or(""));
    let at = now();
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(machine) = machines::get(db, &id)? else {
                return Ok(None);
            };
            let latest = machines::latest(db, &id)?;
            let limits = machines::limits::get(db, &id)?;
            let day = machines::readings_thinned(db, &id, at - 24 * 3600, 3600)?;
            let conditions = conditions::list(db, &id)?;
            let units = machines::units::list(db, &id)?;
            let uplinks = crate::network::lldp::of(db, &id)?;
            // Only the tab that draws them asks for the long stretches.
            let readings = if let (Tab::Usage, Some(custom)) = (tab, custom) {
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
            } else {
                Vec::new()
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
            // C3: only the Stacks tab reads the stored stacks.
            let stacks = if tab == Tab::Stacks {
                let stored = crate::stacks::store::get(db, &id)?;
                let same_host = match crate::stacks::store::seat_of(db, &id)? {
                    Some(seat) => crate::stacks::store::same_host(db, &seat.host)?,
                    None => Vec::new(),
                };
                (stored, same_host)
            } else {
                (None, Vec::new())
            };
            Ok::<_, rusqlite::Error>(Some((
                machine, latest, limits, day, conditions, units, uplinks, readings, week, days,
                stacks,
            )))
        })
        .await;
    let (machine, latest, limits, day, conditions, units, uplinks, readings, week, days, stacks) =
        match found {
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
            Ok(None) => return not_found::missing(&context).await,
            Ok(Some(found)) => found,
        };
    let hub = machines::Hub::new(context.state.db.clone());
    // Where it is plugged in, for next time (Scanopy P5): at most once a
    // minute, and only for a two-step session, as this is a GET (#390).
    if tab == Tab::Overview
        && machine.allowed.iter().any(|word| word == "lldp")
        && matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)))
        && crate::network::lldp::may_ask(&machine.id, at)
    {
        hub.send(&machine.id, crate::network::lldp::request(at).1);
    }
    let live =
        hub.is_connected(&machine.id) && latest.as_ref().is_some_and(|r| at - r.at <= LIVE_WITHIN);
    let hours = machines_cards::hourly(&day, at);
    let one = tabs::One {
        machine: &machine,
        latest: latest.as_ref(),
        readings: &readings,
        week: &week,
        days: &days,
        units: &units,
        uplinks: &uplinks,
        conditions: &conditions,
        limits: &limits,
        hours: &hours,
        live,
        range,
        pick,
        custom,
        zone: &zone,
        now: at,
        stacks: stacks.0.as_ref(),
        same_host: &stacks.1,
    };
    // C5 Task 2b: the machine's pods under its containers, asked on a full
    // load only (not on the tab's live refresh).
    // C5 Task 4: Add container, on a full load of the Containers tab.
    let make_ways = if tab == Tab::Containers {
        Some(crate::web::pages::container_new::ways_for(&context, &machine).await)
    } else {
        None
    };
    let pods = if tab == Tab::Containers && crate::web::pages::machine_pods::shown(&machine) {
        let locked = crate::web::pages::admin_machines::owners_machine_for_co_admin(
            &context,
            who.account_id(),
            &machine.id,
        )
        .await
        .unwrap_or(true);
        Some((hub.pods(&machine.id).await, locked))
    } else {
        None
    };
    let ui = Ui::current();
    let main = html! {
        (tabs::head(&machine, state_words(&hub, &machine), latest.as_ref().map(|r| r.at), at))
        (tabs::nav(&machine.id, tab, &one.counts()))
        div.machine-tab data-live="tab" {
            @if tab == Tab::Containers {
                (tabs::containers_filtered(&one, show, context.query.get("all") == Some("1"), &crate::web::pages::container_list_view::View::from_query(&context.query)))
            } @else {
                (tabs::draw(tab, &one))
            }
        }
        @if let Some(make_ways) = make_ways {
            (crate::web::pages::container_new::add_link(&machine, make_ways))
        }
        @if let Some((pods, locked)) = &pods {
            (crate::web::pages::machine_pods::section(&machine, pods, *locked))
        }
        p { a href=([ADMIN_MACHINE, "?id=", machine.id.as_str()].concat()) { (ui.t(Text::MachinesViewManageLink)) } }
    };
    page_titled(&ui, &machine.name, false, main)
}
