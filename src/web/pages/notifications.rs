//! `/notifications` (#323): each person's own notifications, newest first.
//! Alerts for admins; "your access ends" for anyone. A person only ever sees,
//! marks or deletes their own rows.

use axum::response::Response;
use maud::html;

use crate::auth::{AuthError, Session, UserSession};
use crate::web::pages::common::{
    NOTIFICATIONS, NOTIFICATIONS_DELETE, NOTIFICATIONS_DELETE_READ, answer, next_page, redirect,
    server_error,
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
                        // Only a path on this server (the report it is about).
                        @if own_link(&row.link) {
                            p { a href=(row.link) { (ui.t(Text::ReportOpenLink)) } }
                        }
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

/// `POST /alerts/read-all`: the bell's "Mark all read" (UI overhaul A1).
/// Marks every alert the person can see read and goes back to the page the
/// bell was opened on (a path on this server only), else to Alerts.
pub async fn read_all(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let account = who.account_id().get();
    let admin = is_admin(&context);
    let at = now();
    let done = context
        .state
        .db
        .call(move |db| crate::notifications::mark_all_read(db, account, admin, at))
        .await;
    match done {
        Ok(()) => redirect(
            &next_page(answer(&answers, "back")).unwrap_or_else(|| NOTIFICATIONS.to_string()),
        ),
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

/// Whether `link` is a page on this server and nothing else: `//host`,
/// `/\host` (browsers read the backslash as a slash), a control character or
/// a very long address are not.
fn own_link(link: &str) -> bool {
    crate::web::pages::common::next_page(link).is_some()
}

#[cfg(test)]
mod tests {
    use super::own_link;

    #[test]
    fn only_a_path_on_this_server_is_linked() {
        for good in ["/reports/3", "/admin/visits?x=1"] {
            assert!(own_link(good), "{good}");
        }
        for bad in [
            "",
            "reports/3",
            "//evil.example",
            "/\\evil.example",
            "https://evil.example/",
            "javascript:alert(1)",
            "/a\nb",
        ] {
            assert!(!own_link(bad), "{bad:?}");
        }
    }
}
