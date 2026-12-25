//! Each person's own notifications (#323), in the bell at the top of every
//! page: what its forms post to, and those of Activity → Alerts (#619).
//! `/alerts` and the older `/notifications` send an admin's saved links
//! there, and anyone else's to the home page with the bell open on every
//! alert. A person only ever marks or deletes their own rows.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};

use crate::auth::{AuthError, Session, UserSession};
use crate::web::pages::common::{
    ADMIN_ACTIVITY_ALERTS, HOME, NOTIFICATIONS_GONE_TO, answer, next_page, redirect, server_error,
};
use crate::web::{Context, Posted, now};

fn is_admin(context: &Context) -> bool {
    matches!(
        context.session,
        Some(Session::Admin(_) | Session::TwoStepAdmin(_))
    )
}

/// Back to the page the bell was opened on (a path on this server only),
/// else home.
fn back(answers: &crate::web::form::FormAnswers) -> Response {
    redirect(&next_page(answer(answers, "back")).unwrap_or_else(|| HOME.to_string()))
}

/// The ids of one line of the bell (the same alert, grouped): at most a
/// person's keep of them (a card of Activity → Alerts can hold many).
fn ids(answers: &crate::web::form::FormAnswers) -> Vec<i64> {
    answer(answers, "ids")
        .split(',')
        .filter_map(|id| id.trim().parse().ok())
        .take(usize::try_from(crate::notifications::KEEP).unwrap_or(0))
        .collect()
}

/// `GET /alerts` and `GET /notifications`: the old page's addresses. An
/// admin goes to Activity → Alerts; anyone else, signed in or not, to the
/// home page with the bell open on every alert.
pub async fn gone(context: Context) -> Response {
    if is_admin(&context) {
        redirect(ADMIN_ACTIVITY_ALERTS)
    } else {
        redirect(NOTIFICATIONS_GONE_TO)
    }
}

/// `GET /alerts/latest.json`: the person's own newest notification's id and
/// time, for the sound on an open page (#587).
pub async fn latest(who: UserSession, context: Context) -> Response {
    let account = who.account_id().get();
    let admin = is_admin(&context);
    let done = context
        .state
        .db
        .read(move |db| crate::notifications::latest(db, account, admin))
        .await;
    match done {
        Ok((latest, at)) => (
            [
                (CONTENT_TYPE, "application/json"),
                (CACHE_CONTROL, "no-store"),
            ],
            serde_json::json!({ "latest": latest, "at": at }).to_string(),
        )
            .into_response(),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

/// `POST /alerts/read`: the bell's "Mark read", the person's own only.
pub async fn read(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let account = who.account_id().get();
    let ids = ids(&answers);
    let at = now();
    let done = context
        .state
        .db
        .call(move |db| crate::notifications::mark_read(db, account, &ids, at))
        .await;
    match done {
        Ok(()) => back(&answers),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

/// `POST /alerts/delete`: the bell's "Delete", the person's own only.
pub async fn delete(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let account = who.account_id().get();
    let ids = ids(&answers);
    let done = context
        .state
        .db
        .call(move |db| {
            for id in ids {
                crate::notifications::delete(db, account, id)?;
            }
            Ok(())
        })
        .await;
    match done {
        Ok(()) => back(&answers),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

/// `POST /alerts/delete-read`: all of the person's own read ones.
pub async fn delete_read(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let account = who.account_id().get();
    let done = context
        .state
        .db
        .call(move |db| crate::notifications::delete_read(db, account))
        .await;
    match done {
        Ok(()) => back(&answers),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

/// `POST /alerts/read-all`: the bell's "Mark all read" (UI overhaul A1).
/// Marks every alert the person can see read.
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
        Ok(()) => back(&answers),
        Err(error) => server_error(AuthError::Db(error)),
    }
}

#[cfg(test)]
mod tests {
    /// The bell links an alert only to a path on this server: `//host`,
    /// `/\host` (browsers read the backslash as a slash), a control
    /// character or a very long address are not.
    fn own_link(link: &str) -> bool {
        crate::web::pages::common::next_page(link).is_some()
    }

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
