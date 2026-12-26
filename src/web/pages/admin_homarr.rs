//! Import from Homarr's own database (#261), reached from the dashboards'
//! import page: shows what each board becomes and what is left out, and
//! saves nothing until Confirm. The file is read in memory and never kept;
//! what was read waits under a one-time ticket, for its admin only.
//!
//! It adds app connections, so Confirm asks what adding one by hand asks:
//! an admin with two-factor, "Confirm it's you", and the Admin told when a
//! Co-Admin does it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use axum::response::Response;
use maud::html;

use crate::auth::{AdminSession, TwoStepAdminSession};
use crate::boards::widgets::choice_words;
use crate::dashboards::check::{LookUps, LookedUp, look_up_all};
use crate::homepage::homarr_db::{self, App, Engine, Homarr, Refused};
use crate::homepage::homarr_plan::{self, BoardPlan, Connection, What, Why};
use crate::integrations::Login;
use crate::web::confirm::Confirmed;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_connections::connection_form_url;
use crate::web::pages::common::{
    ADMIN_DASHBOARDS, ADMIN_HOMARR_IMPORT_CONFIRM, ADMIN_IMPORT, answer, redirect, server_error,
    tell_admin_after,
};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, submit_button};
use crate::web::{Context, Posted, now};

/// A read database waiting for Confirm.
struct Pending {
    account: i64,
    made: i64,
    apps: Vec<App>,
    engines: Vec<Engine>,
    plans: Vec<BoardPlan>,
}

static WAITING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Mutex::default);
const WAIT_SECONDS: i64 = 30 * 60;
const MOST_WAITING: usize = 5;
/// How long fetching the icons may take, all together.
const ICONS: Duration = Duration::from_secs(45);

fn keep_waiting(pending: Pending) -> Option<String> {
    let ticket = crate::auth::random_bytes::<16>()
        .ok()
        .map(|bytes| crate::auth::hex(&bytes))?;
    let mut waiting = WAITING.lock().ok()?;
    let at = pending.made;
    waiting.retain(|_, kept| at - kept.made < WAIT_SECONDS && kept.account != pending.account);
    if waiting.len() >= MOST_WAITING {
        let oldest = waiting
            .iter()
            .min_by_key(|(_, kept)| kept.made)
            .map(|(ticket, _)| ticket.clone())?;
        waiting.remove(&oldest);
    }
    waiting.insert(ticket.clone(), pending);
    Some(ticket)
}

fn take_waiting(ticket: &str, account: i64, at: i64) -> Option<Pending> {
    let mut waiting = WAITING.lock().ok()?;
    if waiting.get(ticket)?.account != account {
        return None;
    }
    let pending = waiting.remove(ticket)?;
    (at - pending.made < WAIT_SECONDS).then_some(pending)
}

/// An app's address, as the machine and port its light asks.
fn app_at(address: &str) -> Option<(String, u16)> {
    crate::dashboards::check::target(address)
}

/// Any other address, as a connection's machine and port.
fn connection_at(address: &str) -> Option<(String, u16)> {
    crate::fetch::AppAddress::parse_connection(address).map(|at| (at.host, at.port))
}

/// Every machine and port the file's addresses lead to, each read as it is
/// where it is used.
fn places(homarr: &Homarr) -> Vec<(String, u16)> {
    let mut asked: Vec<(String, u16)> = Vec::new();
    for app in &homarr.apps {
        asked.extend(app_at(&app.address));
        asked.extend(connection_at(&app.ping));
    }
    for integration in &homarr.integrations {
        asked.extend(connection_at(&integration.address));
    }
    let items = || homarr.boards.iter().flat_map(|board| &board.items);
    for item in items() {
        asked.extend(item.feeds().filter_map(connection_at));
    }
    asked
}

/// Forgets every address Bottleship never reads from (looked up as when one
/// is typed). A name that doesn't resolve, or wasn't looked up in time, is
/// let through: every read checks again. One never asked is forgotten too.
fn forget_forbidden(homarr: &mut Homarr, looked: &LookUps) {
    let bad = |at: Option<(String, u16)>| {
        at.is_some_and(|(host, port)| {
            !matches!(
                looked.of(&host, port),
                Some(LookedUp::Fine | LookedUp::NotInTime)
            )
        })
    };
    for app in &mut homarr.apps {
        if bad(app_at(&app.address)) {
            app.address.clear();
        }
        if bad(connection_at(&app.ping)) {
            app.ping.clear();
        }
    }
    for integration in &mut homarr.integrations {
        if bad(connection_at(&integration.address)) {
            integration.address.clear();
        }
    }
    for item in homarr.boards.iter_mut().flat_map(|board| &mut board.items) {
        item.keep_feeds(|url| !bad(connection_at(url)));
    }
}

fn why_text(why: Why) -> Text {
    match why {
        Why::NoSuchItem => Text::HomarrWhyNoSuchItem,
        Why::NothingToShow => Text::HomarrWhyNothing,
        Why::Address => Text::HomarrWhyAddress,
        Why::Empty => Text::HomarrWhyEmpty,
        Why::TooMany => Text::HomarrWhyTooMany,
        Why::Removed => Text::HomarrWhyRemoved,
    }
}

/// The connections the plans need, once each.
fn connections(plans: &[BoardPlan]) -> Vec<&Connection> {
    let mut all: Vec<&Connection> = Vec::new();
    for item in plans.iter().flat_map(|plan| &plan.items) {
        let some: &[Connection] = match &item.what {
            What::Widget { connection, .. } => std::slice::from_ref(connection),
            What::Item { connections, .. } => connections,
            What::App { .. } => &[],
        };
        for connection in some {
            if !all.contains(&connection) {
                all.push(connection);
            }
        }
    }
    all
}

/// Reads an uploaded database and shows what it would become. `Err`: the
/// words for the upload form.
pub async fn read(who: &AdminSession, context: &Context, bytes: Vec<u8>) -> Result<Response, Text> {
    let found = tokio::task::spawn_blocking(move || homarr_db::read(&bytes)).await;
    let mut homarr = match found {
        Ok(Ok(homarr)) => homarr,
        Ok(Err(Refused::TooMuch)) => return Err(Text::HomarrTooMuch),
        Ok(Err(Refused::NotHomarr)) => return Err(Text::HomarrNotHomarr),
        Ok(Err(Refused::NotADatabase)) => return Err(Text::HomarrNotADatabase),
        Err(_) => return Ok(server_error(crate::auth::AuthError::Interrupted)),
    };
    if homarr.boards.is_empty() {
        return Err(Text::HomarrNoBoards);
    }
    let looked = look_up_all(places(&homarr)).await;
    forget_forbidden(&mut homarr, &looked);
    let not_checked = looked.not_in_time();
    let ui = Ui::current();
    let dashboards = context.dashboards();
    let available = match dashboards.integrations_on().await {
        Ok(available) => available,
        Err(error) => return Ok(server_error(error)),
    };
    let here = match dashboards.all(who).await {
        Ok(here) => here,
        Err(error) => return Ok(server_error(error)),
    };
    // Finding every item a place is work: off the request threads.
    let zone = ui.time_zone.clone();
    let planned = tokio::task::spawn_blocking(move || {
        let plans: Vec<BoardPlan> = homarr
            .boards
            .iter()
            .map(|board| homarr_plan::plan(&homarr, board, &available, &zone))
            .collect();
        (plans, homarr.apps, homarr.engines)
    })
    .await;
    let Ok((plans, apps, all_engines)) = planned else {
        return Ok(server_error(crate::auth::AuthError::Interrupted));
    };
    let shown = plans.clone();
    let engines = all_engines.len();
    let Some(ticket) = keep_waiting(Pending {
        account: who.account_id().get(),
        made: now(),
        apps,
        engines: all_engines,
        plans,
    }) else {
        return Ok(server_error(crate::auth::AuthError::Interrupted));
    };
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let needed = connections(&shown);
    let main = html! {
        p { a href=(ADMIN_IMPORT) { (ui.t(Text::ImportPageTitle)) } }
        h1 { (ui.t(Text::HomarrBoardsTitle)) }
        p { (ui.t(Text::HomarrBoardsIntro)) }
        @if not_checked > 0 {
            p { (ui.t(Text::ImportNotChecked { count: not_checked })) }
        }
        @if !two_step {
            (crate::web::ui::two_factor_gate(&ui, Text::HomarrNeedsTwoStep))
        }
        form method="post" action=(ADMIN_HOMARR_IMPORT_CONFIRM) {
            (hidden_field("ticket", &ticket))
            @for (index, plan) in shown.iter().enumerate() {
                @let id = ["board-", &index.to_string()].concat();
                section.card.part aria-labelledby=(id) {
                    h2 id=(id) { (plan.name) }
                    div.field.choice {
                        @let tick = ["bring-", &index.to_string()].concat();
                        input type="checkbox" id=(tick) name="board" value=(index) checked;
                        label for=(tick) { (ui.t(Text::HomarrBringBoard { items: plan.items.len() })) }
                    }
                    @if here.iter().any(|board| board.name == plan.name) {
                        p { (ui.t(Text::HomarrBoardThere)) }
                    }
                    @if !plan.left_out.is_empty() {
                        h3 { (ui.t(Text::HomarrLeftOut)) }
                        ul {
                            @for ((kind, why), count) in counted(&plan.left_out) {
                                li {
                                    (choice_words(kind))
                                    @if count > 1 { (' ') (ui.t(Text::HomarrTimes { count })) }
                                    (ui.t(Text::ChoiceSeparator))
                                    (ui.t(why_text(why)))
                                }
                            }
                        }
                    }
                    @if plan.background_left_out { p { (ui.t(Text::HomarrBackgroundLeftOut)) } }
                    @if plan.css_left_out { p { (ui.t(Text::HomarrCssLeftOut)) } }
                    @if plan.colours_left_out { p { (ui.t(Text::HomarrColoursLeftOut)) } }
                }
            }
            @if !needed.is_empty() {
                section.card.part aria-labelledby="connections-heading" {
                    h2 #connections-heading { (ui.t(Text::AdminConnectionsLink)) }
                    p { (ui.t(Text::HomarrConnectionsIntro)) }
                    (table_box("connections-heading", html! {
                        table {
                            thead { tr {
                                th scope="col" { (ui.t(Text::ColumnName)) }
                                th scope="col" { (ui.t(Text::ColumnBoardAppAddress)) }
                            } }
                            tbody {
                                @for connection in &needed {
                                    tr {
                                        th scope="row" { (connection.name) }
                                        td { code { (connection.address) } }
                                    }
                                }
                            }
                        }
                    }))
                }
            }
            @if engines > 0 {
                p { (ui.t(Text::HomarrEngines { count: engines })) }
            }
            @if two_step {
                (submit_button(&ui, Text::HomarrConfirmButton))
            }
        }
    };
    Ok(page(&ui, Text::HomarrBoardsTitle, false, main))
}

/// The same thing left out several times is one line.
fn counted(left_out: &[(String, Why)]) -> Vec<((&str, Why), usize)> {
    let mut counts: BTreeMap<(&str, Why), usize> = BTreeMap::new();
    for (kind, why) in left_out {
        *counts.entry((kind.as_str(), *why)).or_default() += 1;
    }
    counts.into_iter().collect()
}

/// Gives the new app items their icons: the library's own, by name, kept as
/// when an admin picks one, else the app's own favicon (and only downloaded
/// while icon downloads are switched on). Nothing is fetched from the icon
/// addresses Homarr had. An app with neither, or not done in time, is left
/// without.
async fn fetch_icons(
    who: &TwoStepAdminSession,
    context: &Context,
    apps: &[(Vec<String>, String)],
    items: &[(i64, usize)],
) -> usize {
    let who = who.as_admin();
    let mut given = 0;
    let Ok(on) = context.state.auth.icon_downloads_on().await else {
        return given;
    };
    let until = tokio::time::Instant::now() + ICONS;
    // Only the apps that have an item.
    let wanted: Vec<usize> = items
        .iter()
        .map(|(_, app)| *app)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|app| *app < apps.len())
        .collect();
    let asked: Vec<(Vec<String>, String)> = wanted.iter().map(|app| apps[*app].clone()).collect();
    let icons = context
        .state
        .icons
        .find_all(&who, &asked, on, until, now())
        .await;
    let found: HashMap<usize, String> = wanted
        .into_iter()
        .zip(icons)
        .filter_map(|(app, icon)| Some((app, icon?)))
        .collect();
    for (tile, app) in items {
        if let Some(icon) = found.get(app) {
            let tile = crate::dashboards::TileId::new(*tile);
            if let Err(error) = context
                .dashboards()
                .set_tile_icon(&who, tile, Some(icon))
                .await
            {
                crate::web::log_problem(&error);
                return given;
            }
            given += 1;
        }
    }
    given
}

/// `POST /admin/dashboards/import/homarr`: saves the ticked boards.
pub async fn confirm(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let Some(pending) = take_waiting(answer(&answers, "ticket"), who.account_id().get(), now())
    else {
        return redirect(&[ADMIN_IMPORT, "?notice=expired"].concat());
    };
    let ticked: BTreeSet<usize> = answers
        .all("board")
        .filter_map(|index| index.parse().ok())
        .collect();
    let plans: Vec<BoardPlan> = pending
        .plans
        .into_iter()
        .enumerate()
        .filter(|(index, _)| ticked.contains(index))
        .map(|(_, plan)| plan)
        .collect();
    if plans.is_empty() {
        return redirect(&[ADMIN_IMPORT, "?notice=none_kept"].concat());
    }
    let app_icons: Vec<(Vec<String>, String)> = pending
        .apps
        .iter()
        .map(|app| {
            let names = crate::icons::names_for(&app.icon, &app.name);
            (names, app.address.clone())
        })
        .collect();
    let made = match context
        .dashboards()
        .import_homarr(
            &who,
            plans,
            pending.apps,
            pending.engines,
            context.from,
            now(),
        )
        .await
    {
        Ok(made) => made,
        Err(error) => return server_error(error),
    };
    let with_icons = fetch_icons(&who, &context, &app_icons, &made.app_items).await;
    for name in made.connections.iter().map(|made| made.name.clone()) {
        tell_admin_after(&context, who.account_id(), move |co_admin| {
            crate::auth::co_admin::said::connection(
                co_admin,
                crate::auth::co_admin::said::Connection::Added,
                &name,
            )
        })
        .await;
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::HomarrDoneTitle)) }
        (notice(&ui, NoticeKind::Done, Text::HomarrDone {
            boards: made.boards,
            items: made.items,
            apps: made.apps,
            engines: made.engines,
        }))
        @if with_icons < made.app_items.len() {
            p { (ui.t(Text::HomarrDoneIcons { given: with_icons, of: made.app_items.len() })) }
        }
        @if made.connections.iter().any(|new| new.login.is_some()) {
            h2 { (ui.t(Text::AdminConnectionsLink)) }
            p { (ui.t(Text::HomarrDoneKeys)) }
            ul {
                @for new in &made.connections {
                    @if let Some(login) = new.login {
                        li {
                            a href=(connection_form_url(new.id)) {
                                @let add = match login {
                                    Login::Key => Text::HomarrAddKey,
                                    Login::NameAndPassword => Text::HomarrAddNameAndPassword,
                                };
                                (ui.t_with(add, &new.name))
                            }
                        }
                    }
                }
            }
        }
        p { (ui.t(Text::HomarrDoneAccess)) }
        @if let Some(board) = made.board {
            p { a href=(dashboard_url(crate::dashboards::DashboardId::new(board))) { (ui.t(Text::HomarrOpenBoard)) } }
        }
        p { a href=(ADMIN_DASHBOARDS) { (ui.t(Text::DashboardsTitle)) } }
    };
    page(&ui, Text::HomarrDoneTitle, false, main)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::dashboards::check::{look_up_all, look_up_all_unanswered};

    #[tokio::test]
    async fn forbidden_addresses_are_forgotten_and_unchecked_ones_kept_and_counted() {
        let app = |address: &str, ping: &str| App {
            address: address.to_string(),
            ping: ping.to_string(),
            ..App::default()
        };
        let mut homarr = Homarr {
            apps: vec![
                app("http://169.254.169.254/", "http://nas.lan"),
                app("http://wiki.lan", ""),
            ],
            ..Homarr::default()
        };
        let looked = look_up_all_unanswered(places(&homarr)).await;
        forget_forbidden(&mut homarr, &looked);
        assert_eq!(homarr.apps[0].address, "");
        assert_eq!(homarr.apps[0].ping, "http://nas.lan");
        assert_eq!(homarr.apps[1].address, "http://wiki.lan");
        assert_eq!(looked.not_in_time(), 2);
        // An address nobody asked about isn't taken either.
        let nothing = look_up_all(Vec::new()).await;
        forget_forbidden(&mut homarr, &nothing);
        assert_eq!(homarr.apps[1].address, "");
    }
}
