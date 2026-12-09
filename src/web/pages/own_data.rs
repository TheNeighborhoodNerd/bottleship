//! A person's own data (roadmap step 21, f34): downloading it, and deleting
//! their own account.
//!
//! Both are forms sent from the account page (so they pass the global
//! cross-site check), and both need the same fresh proof as changing a way
//! to sign in: the Bottleship password, or a sign-in in the last 10 minutes. The
//! first Admin is refused in the auth code ([`crate::auth::OwnDelete`]), not
//! only left out of the page.

use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};

use crate::auth::{DOWNLOAD_DISPOSITION, DOWNLOAD_TYPE, OwnDelete, UserSession};
use crate::web::pages::common::{
    SIGN_IN, answer, end_session_cookie, redirect, server_error, with_cookie,
};
use crate::web::pages::email_links::send_in_background;
use crate::web::pages::other_logins::proved;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Problem, Ui};
use crate::web::{Context, Posted, now};

/// `POST /account/data`: the person's data as a JSON file.
pub async fn download(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Err(response) = proved(
        &who,
        &context,
        answer(&answers, "data_proof"),
        "data_proof",
        "data-heading",
    )
    .await
    {
        return *response;
    }
    match context
        .state
        .auth
        .export_own_data(&who, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(None) => redirect(SIGN_IN),
        Ok(Some(text)) => (
            [
                (CONTENT_TYPE, DOWNLOAD_TYPE),
                (CONTENT_DISPOSITION, DOWNLOAD_DISPOSITION),
                // Private, and not kept by the browser or anything between.
                (CACHE_CONTROL, "no-store"),
            ],
            text,
        )
            .into_response(),
    }
}

/// `POST /account/delete`: deletes the person's own account, at once.
pub async fn delete(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Err(response) = proved(
        &who,
        &context,
        answer(&answers, "delete_proof"),
        "delete_proof",
        "delete-heading",
    )
    .await
    {
        return *response;
    }
    // Checked here, not only on the page: a hand-made form can't skip it.
    if answer(&answers, "understand") != "1" {
        let problems = [Problem {
            field: "understand",
            text: Text::DeleteAccountNeedsTick,
        }];
        return super::account::render(&who, &context, None, &problems, "").await;
    }
    // The address is read before the account goes.
    let email = match context
        .state
        .auth
        .confirmed_email_of(who.account_id())
        .await
    {
        Err(error) => return server_error(error),
        Ok(email) => email,
    };
    match context
        .state
        .auth
        .delete_own_account(&who, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(OwnDelete::Gone) => redirect(SIGN_IN),
        Ok(OwnDelete::IsOwner) => {
            let message = Some((NoticeKind::Important, Text::DeleteAccountOwner));
            super::account::render(&who, &context, message, &[], "").await
        }
        Ok(OwnDelete::Deleted { .. }) => {
            if let Some(email) = email {
                tell_them(&context, &email).await;
            }
            match end_session_cookie(&context.state).await {
                Ok(cookie) => with_cookie(redirect("/login?notice=account_deleted"), &cookie),
                Err(error) => server_error(error),
            }
        }
    }
}

/// Emails a confirmed address that the account was deleted, if email is set
/// up. Sent after the answer (like the other emails), and failing to send
/// never undoes the deletion.
async fn tell_them(context: &Context, email: &str) {
    if !matches!(context.state.mail.is_set_up().await, Ok(true)) {
        return;
    }
    let ui = Ui::current();
    match crate::mail::Message::new(
        email,
        &ui.t(Text::DeleteAccountMailSubject),
        &ui.t(Text::DeleteAccountMailBody),
    ) {
        Ok(message) => send_in_background(context.state.mail.clone(), vec![message]),
        Err(_) => crate::mail::log_no_address(),
    }
}
