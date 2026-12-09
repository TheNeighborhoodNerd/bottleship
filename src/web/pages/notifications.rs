//! `/notifications` (#323): each person's own notifications, newest first.
//! Alerts for admins; "your access ends" for anyone. A person only ever sees,
//! marks or deletes their own rows.

use axum::response::Response;
use maud::html;

use crate::auth::{AuthError, Session, UserSession};
use crate::web::pages::common::{
    NOTIFICATIONS, NOTIFICATIONS_DELETE, NOTIFICATIONS_DELETE_READ, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, empty_state, hidden_field, page, page_head, secondary_button};
use crate::web::{Context, Posted, now};

fn is_admin(context: &Context) -> bool {
    matches!(
        context.session,
        Some(Session::Admin(_) | Session::TwoStepAdmin(_))
    )
}

/// `GET /notifications`: this page's rows are marked read as they are shown.
pub async fn show(who: UserSession, context: Context) -> Response {
    let account = who.account_id().get();
    let admin = is_admin(&context);
    let before: Option<i64> = context.query.get("before").and_then(|v| v.parse().ok());
    let at = now();
    let found = context
        .state
        .db
        .call(move |db| {
            let (rows, more) = crate::notifications::page(db, account, admin, before)?;
            let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
            crate::notifications::mark_read(db, account, &ids, at)?;
            let unread = crate::notifications::unread_count(db, account, admin)?;
            Ok((rows, more, unread))
        })
        .await;
    let (rows, more, unread) = match found {
        Ok(found) => found,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    // The frame was built before the rows were marked: show the new count.
    let mut ui = Ui::current();
    ui.shell.notifications_unread = unread;
    let oldest = rows.last().map(|row| row.id);
    let main = html! {
        (page_head(&ui, &ui.t(Text::NotificationsTitle), PageHead::lead(ui.t(Text::NotificationsIntro))))
        @if rows.is_empty() {
            (empty_state(&ui, Text::NotificationsNone, Text::NotificationsNoneHow, None))
        } @else {
            form method="post" action=(NOTIFICATIONS_DELETE_READ) {
                (secondary_button(&ui, Text::NotificationsDeleteRead, None))
            }
            ul.messages {
                @for row in &rows {
                    @let when = crate::web::clock::Moment::in_zone(row.created_at, &ui.time_zone);
                    li.message.message-new[row.unread] {
                        p.message-about {
                            @if row.unread {
                                strong { (ui.t(Text::NotificationsNewBadge)) } (' ')
                            }
                            strong { (row.title) }
                            (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
                        }
                        p.message-body { (row.body) }
                        div.message-actions {
                            form method="post" action=(NOTIFICATIONS_DELETE) {
                                (hidden_field("id", &row.id.to_string()))
                                (secondary_button(&ui, Text::NotificationsDelete, Some((Text::ForName, &row.title))))
                            }
                        }
                    }
                }
            }
            @if let (true, Some(oldest)) = (more, oldest) {
                p { a href=([NOTIFICATIONS, "?before=", &oldest.to_string()].concat()) { (ui.t(Text::NotificationsOlder)) } }
            }
        }
    };
    page(&ui, Text::NotificationsTitle, false, main)
}

/// `POST /notifications/delete`: one of the person's own.
pub async fn delete(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let account = who.account_id().get();
    if let Ok(id) = answer(&answers, "id").parse::<i64>() {
        let done = context
            .state
            .db
            .call(move |db| crate::notifications::delete(db, account, id))
            .await;
        if let Err(error) = done {
            return server_error(AuthError::Db(error));
        }
    }
    redirect(NOTIFICATIONS)
}

/// `POST /notifications/delete-read`: all of the person's own read ones.
pub async fn delete_read(who: UserSession, posted: Posted) -> Response {
    let account = who.account_id().get();
    let done = posted
        .context
        .state
        .db
        .call(move |db| crate::notifications::delete_read(db, account))
        .await;
    match done {
        Ok(()) => redirect(NOTIFICATIONS),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

/// `GET /notifications`: the page's old address (#467), kept so bookmarks
/// keep working. Always to the Alerts page, with the same query.
pub async fn moved(uri: axum::http::Uri) -> axum::response::Response {
    use axum::response::IntoResponse;
    let to = match uri.query() {
        Some(query) => [super::common::NOTIFICATIONS, "?", query].concat(),
        None => super::common::NOTIFICATIONS.to_string(),
    };
    (
        axum::http::StatusCode::PERMANENT_REDIRECT,
        [(axum::http::header::LOCATION, to)],
    )
        .into_response()
}
