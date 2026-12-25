//! The map as at a past time (0.0.6): the bar that picks a date, and the
//! moments saved with a name. `network-graph.js` draws the map and shows the
//! bar: without that script there is no drawn map to change.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::network::past::{self, Moment};
use crate::web::pages::admin_network::log;
use crate::web::pages::common::{
    ADMIN_NETWORK, ADMIN_NETWORK_MAP, ADMIN_NETWORK_MOMENT_REMOVE, ADMIN_NETWORK_MOMENTS, answer,
    redirect, server_error,
};
use crate::web::ui::{Ui, hidden_field};
use crate::web::{Posted, now};

const SAVED: &str = "moment-saved";
const REMOVED: &str = "moment-removed";
const REFUSED: &str = "moment-refused";

/// What came of saving or removing one.
pub fn notice(word: &str) -> Markup {
    let (said, bad) = match word {
        SAVED => (past::NOTICE_SAVED, false),
        REMOVED => (past::NOTICE_REMOVED, false),
        REFUSED => (past::NOTICE_REFUSED, true),
        _ => return html! {},
    };
    html! { p.notice.notice-important[bad] role="status" { (said) } }
}

/// Nothing while the history is off: the bar below the map says so.
pub fn bar(ui: &Ui, days: i64, moments: &[Moment], at: i64) -> Markup {
    if days == 0 {
        return html! {};
    }
    html! {
        section.card.net-past-box data-net-past-box hidden {
        div.net-past data-net-past data-now=(at) data-days=(days) {
            label.net-past-field {
                span { (past::SHOW_AS_WAS) }
                input.text-input type="datetime-local" data-net-past-at;
            }
            button.button type="button" data-net-past-show { (past::SHOW) }
            @if !moments.is_empty() {
                label.net-past-field {
                    span { (past::SAVED) }
                    select.text-input data-net-past-moments autocomplete="off" {
                        option value="" { (past::PICK) }
                        @for moment in moments {
                            option value=(moment.at) data-id=(moment.id) {
                                (moment.name) (' ') "(" (crate::web::clock::day(moment.at, &ui.time_zone)) ")"
                            }
                        }
                    }
                }
                form method="post" action=(ADMIN_NETWORK_MOMENT_REMOVE) data-net-past-remove hidden {
                    (hidden_field("id", ""))
                    button.button.button-secondary type="submit" { (past::REMOVE) }
                }
            }
            details.net-past-new {
                summary.button.button-secondary { (past::SAVE_THIS) }
                form method="post" action=(ADMIN_NETWORK_MOMENTS) data-net-past-save {
                    (hidden_field("at", &at.to_string()))
                    label.net-past-field {
                        span { (past::NAME) }
                        input.text-input type="text" name="name" required maxlength=(past::MOST_NAME);
                    }
                    button.button type="submit" { (past::SAVE) }
                    p.hint { (past::HOW) }
                }
            }
            button.button.button-secondary type="button" data-net-past-back hidden { (past::BACK) }
            p.hint { (past::kept_for(days)) (' ') a href=(ADMIN_NETWORK) { (past::CHANGE) } }
        }
        p.notice.notice-important data-net-past-note role="status" hidden
            data-later=(past::LATER_ONE) data-laters=(past::LATER_MANY)
            data-moved=(past::MOVED_ONE) data-moveds=(past::MOVED_MANY)
            data-no-links=(past::LINKS_NOT_KEPT) data-same=(past::AS_NOW)
            data-too-old=(past::TOO_OLD) {}
        }
    }
}

fn back(notice: &str) -> Response {
    redirect(&[ADMIN_NETWORK_MAP, "?notice=", notice].concat())
}

/// `POST /admin/network/moments`: saves the moment on the map with a name.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(when) = answer(&answers, "at").trim().parse::<i64>() else {
        return back(REFUSED);
    };
    let name = answer(&answers, "name").to_string();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            // Pressed just now by a clock a little ahead is still now.
            let when = if when <= at + 300 { when.min(at) } else { when };
            let saved = past::save(&db, at, when, &name)?;
            if let Some(name) = &saved {
                log(&db, &who, at, from, &past::saved_log(name))?;
            }
            db.commit()?;
            Ok(saved.is_some())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(saved) => back(if saved { SAVED } else { REFUSED }),
    }
}

/// `POST /admin/network/moments/remove`.
pub async fn remove(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").trim().parse::<i64>().unwrap_or(0);
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            if let Some(name) = past::remove(&db, id)? {
                log(&db, &who, at, from, &past::removed_log(&name))?;
            }
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => back(REMOVED),
    }
}
