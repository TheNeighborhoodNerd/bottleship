//! Signing in with Plex (roadmap step 18, f52): the browser goes to Plex's
//! own page to approve a PIN, and comes back.
//!
//! Bottleship never sees a Plex password. The PIN's number stays on the server;
//! the browser holds only a random cookie, so another browser can't finish
//! someone else's PIN. The same pieces serve an admin connecting their own
//! Plex account (`admin_plex`).

use axum::http::header::{CACHE_CONTROL, HeaderName};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{LoginOutcome, PlexLogin};
use crate::plex::{self, Purpose, Started};
use crate::privacy::places::Way;
use crate::streams::events::{Kind, note};
use crate::web::pages::common::{
    SIGN_IN, SIGN_IN_PLEX, SIGN_IN_PLEX_BACK, redirect, server_error, with_cookie, with_status,
};
use crate::web::pages::sign_in;
use crate::web::pages::two_factor::wait_text;
use crate::web::plex_cookie::{clear_cookie, set_cookie};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, page, submit_button};
use crate::web::{Context, now};

/// Seconds between the waiting page's checks.
const CHECK_EVERY: u32 = 2;
/// Checks one address may make in 15 minutes (a person waiting makes 450).
const MAX_CHECKS: u32 = 600;

/// Bottleship's own address for Plex to send the browser back to: the one the
/// browser used to reach Bottleship just now. It carries no secret.
pub(super) fn forward_url(context: &Context, path: &str) -> Option<String> {
    let host = context.host.as_deref()?;
    if host.is_empty()
        || host
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '/')
    {
        return None;
    }
    Some(format!("{}://{host}{path}", context.scheme.as_str()))
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn refresh(mut response: Response, seconds: u32, to: &str) -> Response {
    if let Ok(value) = HeaderValue::from_str(&format!("{seconds};url={to}")) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("refresh"), value);
    }
    response
}

/// The page that sends the browser to Plex's sign-in page: not a redirect,
/// because browsers apply Bottleship's `form-action 'self'` rule to every redirect
/// after a form, so a link and a `Refresh` header do it instead.
pub(super) fn go_to_plex(context: &Context, started: &Started, back: &str) -> Option<Response> {
    let forward = forward_url(context, back)?;
    let link = plex::sign_in_link(&started.client_id, &started.code, &forward);
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::PlexGoingTitle)) }
        p { a href=(link) { (ui.t(Text::PlexWaitingLink)) } }
        p { (ui.t(Text::PlexWaitingWarning)) }
    };
    let response = page(&ui, Text::PlexGoingTitle, false, main);
    let response = refresh(response, 0, &link);
    let response = with_cookie(
        response,
        &set_cookie(context.scheme, &started.browser_token),
    );
    Some(no_store(response))
}

/// "Waiting for Plex": the page checks again by itself, and has the link to
/// Plex's page again for anyone whose browser wasn't sent.
pub(super) async fn waiting_page(
    context: &Context,
    code: &str,
    back: &str,
    start_again: &str,
) -> Response {
    let ui = Ui::current();
    let link = match (
        context.state.plex.client_id().await,
        forward_url(context, back),
    ) {
        (Ok(client_id), Some(forward)) => Some(plex::sign_in_link(&client_id, code, &forward)),
        _ => None,
    };
    let main: Markup = html! {
        h1 { (ui.t(Text::PlexWaitingTitle)) }
        p { (ui.t(Text::PlexWaitingBody)) }
        @if let Some(link) = &link {
            p { a href=(link) { (ui.t(Text::PlexWaitingLink)) } }
        }
        p { (ui.t(Text::PlexWaitingWarning)) }
        form method="post" action=(start_again) {
            (submit_button(&ui, Text::PlexStartAgainButton))
        }
    };
    let response = page(&ui, Text::PlexWaitingTitle, false, main);
    no_store(refresh(response, CHECK_EVERY, back))
}

/// The sign-in screen with a message, and the status that goes with it.
async fn problem(context: &Context, status: StatusCode, text: Text) -> Response {
    with_status(
        status,
        sign_in::plex_problem(context, Some((NoticeKind::Important, text))).await,
    )
}

/// `POST /login/plex`: ask Plex for a PIN and send the browser to Plex's
/// page to approve it.
pub async fn start(posted: crate::web::Posted) -> Response {
    let context = posted.context;
    if !context.state.plex.is_connected().await {
        return redirect(SIGN_IN);
    }
    match context
        .state
        .auth
        .count_plex_start(context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(wait_seconds)) => {
            return problem(
                &context,
                StatusCode::TOO_MANY_REQUESTS,
                wait_text(wait_seconds),
            )
            .await;
        }
        Ok(None) => {}
    }
    let started = match context
        .state
        .plex
        .start_pin(Purpose::SignIn, None, now())
        .await
    {
        Ok(started) => started,
        Err(error) => {
            plex::log_failure(&error);
            return problem(
                &context,
                StatusCode::SERVICE_UNAVAILABLE,
                Text::PlexUnreachable,
            )
            .await;
        }
    };
    match go_to_plex(&context, &started, SIGN_IN_PLEX_BACK) {
        Some(response) => response,
        None => problem(&context, StatusCode::BAD_REQUEST, Text::PlexNoAddress).await,
    }
}

/// `GET /login/plex/back`: Plex sent the browser back (or the waiting page
/// checked again). Not approved yet: wait. Approved: the person is checked
/// and signed in.
pub async fn back(context: Context) -> Response {
    let scheme = context.scheme;
    let Some(browser) = context.plex_cookie.clone() else {
        return redirect("/login?notice=plex_expired");
    };
    match context
        .state
        .auth
        .count_plex_checks(context.from, now(), MAX_CHECKS)
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(wait_seconds)) => {
            return with_status(
                StatusCode::TOO_MANY_REQUESTS,
                sign_in::plex_problem(
                    &context,
                    Some((NoticeKind::Important, wait_text(wait_seconds))),
                )
                .await,
            );
        }
        Ok(None) => {}
    }
    let outcome = context
        .state
        .auth
        .finish_plex_login(&context.state.plex, &browser, context.from, now())
        .await;
    let (status, text) = match outcome {
        Err(error) => return server_error(error),
        Ok(PlexLogin::Waiting { code }) => {
            return waiting_page(&context, &code, SIGN_IN_PLEX_BACK, SIGN_IN_PLEX).await;
        }
        Ok(PlexLogin::NothingWaiting) => {
            return with_cookie(
                redirect("/login?notice=plex_expired"),
                &clear_cookie(scheme),
            );
        }
        Ok(PlexLogin::NotConnected) => return redirect(SIGN_IN),
        Ok(PlexLogin::Login(LoginOutcome::LoggedIn(done))) => {
            return with_cookie(
                sign_in::signed_in(&context, &done, "", crate::privacy::places::Way::Plex).await,
                &clear_cookie(scheme),
            );
        }
        Ok(PlexLogin::Login(LoginOutcome::CodeNeeded { pending })) => {
            return with_cookie(
                sign_in::code_form(&Ui::current(), &pending, "", None),
                &clear_cookie(scheme),
            );
        }
        Ok(PlexLogin::Login(LoginOutcome::PasskeyNeeded)) => {
            return redirect("/login?notice=use_passkey");
        }
        Ok(PlexLogin::Login(LoginOutcome::SetUpNeeded { pending })) => {
            return with_cookie(
                sign_in::set_up_at_login(&context, &pending, None, "").await,
                &clear_cookie(scheme),
            );
        }
        Ok(PlexLogin::Login(LoginOutcome::WrongUsernameOrPassword)) => {
            (StatusCode::OK, Text::PlexUnreachable)
        }
        Ok(PlexLogin::Login(
            LoginOutcome::TooManyTries { wait_seconds }
            | LoginOutcome::AccountBlocked { wait_seconds },
        )) => {
            note(Kind::Blocked, context.from, None, Way::Plex.word());
            (StatusCode::TOO_MANY_REQUESTS, wait_text(wait_seconds))
        }
        Ok(PlexLogin::Login(LoginOutcome::AccessEnded)) => (StatusCode::OK, Text::AccessEnded),
        Ok(PlexLogin::NotShared) => (StatusCode::FORBIDDEN, Text::PlexNotShared),
        Ok(PlexLogin::NameTaken) => (StatusCode::OK, Text::PlexNameTaken),
        Ok(PlexLogin::BadName) => (StatusCode::OK, Text::PlexBadName),
        Ok(PlexLogin::Unreachable) => (StatusCode::SERVICE_UNAVAILABLE, Text::PlexUnreachable),
    };
    with_cookie(
        with_status(
            status,
            sign_in::plex_problem(&context, Some((NoticeKind::Important, text))).await,
        ),
        &clear_cookie(scheme),
    )
}
