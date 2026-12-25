//! A board item's app actions (step s64, 64f): the page that lists what can
//! be asked, and asking it. Two-factor admins only, on the
//! main site, for an item they can see. See `boards::acts` for the rest.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::TwoStepAdminSession;
use crate::boards::acts::{self, Offer};
use crate::dashboards::{DashboardId, Tile};
use crate::hub_site::HubSiteId;
use crate::integrations::Action;
use crate::integrations::act::{self, Outcome};
use crate::web::pages::common::{ADMIN_BOARD_ACTIONS, answer, redirect, server_error};
use crate::web::pages::dashboards::{dashboard_url, not_found};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page};
use crate::web::{Context, Posted, now};

/// Where an item's actions are.
pub fn address(board: DashboardId, tile: i64) -> String {
    [
        ADMIN_BOARD_ACTIONS,
        "?board=",
        &board.get().to_string(),
        "&tile=",
        &tile.to_string(),
    ]
    .concat()
}

/// The item, and what it offers, or `None` for anything that isn't there for
/// this admin (a board that isn't theirs to see, a gone item).
async fn found(
    context: &Context,
    board: i64,
    tile: i64,
) -> Result<Option<(Tile, Vec<Offer>)>, crate::auth::AuthError> {
    if Ui::chosen_site() != HubSiteId::MAIN {
        return Ok(None);
    }
    let state = &context.state;
    let viewer = state.sites().viewer_for(context.session.as_ref()).await?;
    let Some(dashboard) = state
        .dashboards()
        .view(DashboardId::new(board), &viewer, context.at_home)
        .await?
    else {
        return Ok(None);
    };
    let Some(tile) = dashboard.tiles.into_iter().find(|one| one.id.get() == tile) else {
        return Ok(None);
    };
    let sealer = state.auth.widget_sealer();
    let asked = tile.clone();
    let offers = state
        .db
        .read(move |db| acts::offers(db, &sealer, &asked))
        .await
        .map_err(crate::auth::AuthError::Db)?;
    Ok(Some((tile, offers)))
}

/// `GET /admin/dashboards/actions`.
pub async fn show(_who: TwoStepAdminSession, context: Context) -> Response {
    let number = |name: &str| {
        context
            .query
            .get(name)
            .and_then(|id| id.parse::<i64>().ok())
    };
    let (Some(board), Some(tile)) = (number("board"), number("tile")) else {
        return not_found();
    };
    let (tile, offers) = match found(&context, board, tile).await {
        Err(error) => return server_error(error),
        Ok(None) => return not_found(),
        Ok(Some(found)) => found,
    };
    let ui = Ui::current();
    let said = match context.query.get("said") {
        Some("done") => Some((NoticeKind::Done, Text::ActionDone)),
        Some("not_sent") => Some((NoticeKind::Important, Text::ActionNotSent)),
        Some("refused") => Some((NoticeKind::Important, Text::ActionRefused)),
        Some("unknown") => Some((NoticeKind::Important, Text::ActionUnknown)),
        Some("too_many") => Some((NoticeKind::Important, Text::ActionTooMany)),
        _ => None,
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::BoardActionsTitle), crate::web::ui::PageHead::lead(ui.t(Text::BoardActionsIntro)).id("actions-title")))
        @if let Some((kind, text)) = said {
            (notice(&ui, kind, text))
        }
        @if offers.is_empty() {
            p { (ui.t(Text::BoardActionsNone)) }
        }
        @for offer in &offers {
            (offer_section(board, tile.id.get(), offer))
        }
        p { a href=(dashboard_url(DashboardId::new(board))) { (ui.t(Text::BoardActionsBack)) } }
    };
    page(&ui, Text::BoardActionsTitle, false, main)
}

fn offer_section(board: i64, tile: i64, offer: &Offer) -> Markup {
    let id = format!("app-{}", offer.connection);
    let word = |key: &str| {
        offer
            .integration
            .words
            .get(key)
            .map(String::as_str)
            .unwrap_or_default()
    };
    crate::web::ui::section_titled(
        &id,
        &offer.name,
        None,
        html! {
            @for action in &offer.actions {
                form method="post" action=(ADMIN_BOARD_ACTIONS) {
                    (hidden_field("board", &board.to_string()))
                    (hidden_field("tile", &tile.to_string()))
                    (hidden_field("connection", &offer.connection.to_string()))
                    (hidden_field("action", &action.id))
                    @if let Some(confirm) = &action.confirm {
                        p.hint { (word(confirm)) }
                    }
                    button.button.button-secondary type="submit" { (word(&action.words)) }
                }
            }
        },
    )
}

/// `POST /admin/dashboards/actions`.
pub async fn ask(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let number = |name: &str| answer(&answers, name).parse::<i64>().ok();
    let (Some(board), Some(tile), Some(connection)) =
        (number("board"), number("tile"), number("connection"))
    else {
        return not_found();
    };
    // Checked again: the item, the app and its file may have changed since
    // the page was drawn.
    let (tile, offers) = match found(&context, board, tile).await {
        Err(error) => return server_error(error),
        Ok(None) => return not_found(),
        Ok(Some((tile, offers))) => (tile, offers),
    };
    let Some(offer) = offers
        .into_iter()
        .find(|offer| offer.connection == connection)
    else {
        return not_found();
    };
    let Some(action) = offer
        .actions
        .iter()
        .find(|action| action.id == answer(&answers, "action"))
        .cloned()
    else {
        return not_found();
    };
    // Pressed on the item itself, where its warning isn't shown: show it
    // first, and send nothing yet.
    if answer(&answers, "from") == "item" {
        return warning(board, tile.id.get(), &offer, &action);
    }
    let words = offer
        .integration
        .words
        .get(&action.words)
        .cloned()
        .unwrap_or_default();
    let what = acts::named(&offer.name, &words);
    let back = address(DashboardId::new(board), tile.id.get());
    let (db, admin, from) = (context.state.db.clone(), who.as_admin(), context.from);
    let (sealer, id) = (context.state.auth.widget_sealer(), action.id.clone());
    // In a task of its own: a browser that leaves early can't stop the log.
    let asked = tokio::spawn(async move {
        let (by, about) = (admin.clone(), what.clone());
        let room = db
            .call(move |db| {
                let transaction = db.transaction()?;
                // As it is now: switched off or moved since, it isn't asked.
                let still = acts::offers(&transaction, &sealer, &tile)?
                    .into_iter()
                    .find(|offer| offer.connection == connection)
                    .filter(|offer| offer.actions.iter().any(|action| action.id == id));
                let Some(offer) = still else {
                    return Ok(Reserved::Gone);
                };
                if !acts::reserve(&transaction, &by, &about, from, now())? {
                    return Ok(Reserved::TooMany);
                }
                transaction.commit()?;
                Ok(Reserved::Go(Box::new(offer)))
            })
            .await
            .map_err(crate::auth::AuthError::Db)?;
        let offer = match room {
            Reserved::Go(offer) => offer,
            Reserved::TooMany => return Ok(Asked::TooMany),
            Reserved::Gone => return Ok(Asked::Gone),
        };
        let outcome = match &offer.key {
            Err(()) => Outcome::NotSent,
            Ok(key) => act::run(&offer.integration, &action, &offer.target, key.as_deref()).await,
        };
        // It was asked, whatever becomes of the entry: the page still says how
        // it went (an "asked" alone in the log means it isn't known).
        if let Err(error) = db
            .call(move |db| acts::record(db, &admin, &what, outcome, from, now()))
            .await
        {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
        }
        Ok(Asked::Came(outcome))
    })
    .await;
    let said = match asked {
        Ok(Ok(Asked::Came(outcome))) => outcome.word(),
        Ok(Ok(Asked::TooMany)) => "too_many",
        Ok(Ok(Asked::Gone)) => return not_found(),
        Ok(Err(error)) => return server_error(error),
        Err(_) => Outcome::Unknown.word(),
    };
    redirect(&[&back, "&said=", said].concat())
}

enum Reserved {
    Go(Box<Offer>),
    TooMany,
    Gone,
}

enum Asked {
    Came(Outcome),
    TooMany,
    Gone,
}

/// The DNS blocking item's own buttons, a row for each blocker it reads.
/// What is offered is checked again when one is pressed.
pub fn buttons(board: i64, tile: &Tile) -> Markup {
    // Only the built-in file acts (see `boards::acts`).
    let Some(integration) = crate::integrations::built_in("pihole") else {
        return html! {};
    };
    let word = |key: &str| {
        integration
            .words
            .get(key)
            .map(String::as_str)
            .unwrap_or_default()
    };
    let mut blockers: Vec<(i64, &str)> = Vec::new();
    for read in &tile.reads {
        if !blockers.iter().any(|(id, _)| *id == read.connection) {
            blockers.push((read.connection, &read.name));
        }
    }
    let actions = || {
        integration
            .actions
            .iter()
            .filter(|action| action.on.as_deref() == Some("dnshole"))
    };
    html! {
        @for (connection, name) in &blockers {
            div.item-actions role="group" aria-label=(name) {
                @if blockers.len() > 1 {
                    span.widget-sub { (name) }
                }
                @for action in actions() {
                    form method="post" action=(ADMIN_BOARD_ACTIONS) {
                        (hidden_field("board", &board.to_string()))
                        (hidden_field("tile", &tile.id.get().to_string()))
                        (hidden_field("connection", &connection.to_string()))
                        (hidden_field("action", &action.id))
                        (hidden_field("from", "item"))
                        button.button.button-secondary type="submit" { (word(&action.words)) }
                    }
                }
            }
        }
    }
}

/// What a button on the item leads to first: the same words the actions page
/// shows beside it, and the button again.
fn warning(board: i64, tile: i64, offer: &Offer, action: &Action) -> Response {
    let ui = Ui::current();
    let word = |key: &str| {
        offer
            .integration
            .words
            .get(key)
            .map(String::as_str)
            .unwrap_or_default()
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::BoardActionsTitle), crate::web::ui::PageHead::lead(offer.name.clone()).id("actions-title")))
        form method="post" action=(ADMIN_BOARD_ACTIONS) {
            (hidden_field("board", &board.to_string()))
            (hidden_field("tile", &tile.to_string()))
            (hidden_field("connection", &offer.connection.to_string()))
            (hidden_field("action", &action.id))
            @if let Some(confirm) = &action.confirm {
                p { (word(confirm)) }
            }
            button.button type="submit" { (word(&action.words)) }
        }
        p { a href=(dashboard_url(DashboardId::new(board))) { (ui.t(Text::BoardActionsBack)) } }
    };
    page(&ui, Text::BoardActionsTitle, false, main)
}

/// The item's link to its actions, for its own board's page.
pub fn link(ui: &Ui, board: i64, tile: &Tile) -> Markup {
    html! {
        p.board-actions {
            a href=(address(DashboardId::new(board), tile.id.get())) {
                (ui.t(Text::BoardActionsLink))
                (crate::web::ui::screen_reader_context(ui, Text::ForName, &tile.title))
            }
        }
    }
}
