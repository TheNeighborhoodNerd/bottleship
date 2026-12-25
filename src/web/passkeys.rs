//! The passkey ceremonies' two steps, for `static/passkeys.js` (step 39):
//! each takes a form post and answers JSON (`{"ceremony", "options"}` to
//! start, then `{"next"}`, `{"confirmed": true}` or `{"error"}`). Only this
//! site's own pages may call them.

use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::auth::{LoginOutcome, PasskeyAdded, PasskeyStarted, Proof, UserSession};
use crate::web::pages::common::{answer, next_page, start_session, with_cookie};
use crate::web::request::Posted;
use crate::web::text::Text;
use crate::web::ui::Ui;

fn json(body: &serde_json::Value) -> Response {
    (
        [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
        ],
        body.to_string(),
    )
        .into_response()
}

fn error(text: Text) -> Response {
    json(&serde_json::json!({ "error": Ui::current().t(text) }))
}

fn failed() -> Response {
    error(Text::PasskeyFailed)
}

/// Refuses a request another site's page started (only this site's own
/// script calls these).
fn from_another_site(posted: &Posted) -> Option<Response> {
    posted
        .context
        .fetch_site
        .as_deref()
        .is_some_and(|site| site != "same-origin")
        .then(|| StatusCode::FORBIDDEN.into_response())
}

/// What the browser is asked to sign to change a host's allow list (#610).
/// The host checks the answer, so nothing is kept here.
pub(crate) fn approve_options(domain: &str, challenge: &[u8], ids: &[&str]) -> Response {
    let allow: Vec<serde_json::Value> = ids
        .iter()
        .map(|id| serde_json::json!({ "type": "public-key", "id": id }))
        .collect();
    json(&serde_json::json!({ "options": { "publicKey": {
        "challenge": URL_SAFE_NO_PAD.encode(challenge),
        "rpId": domain,
        "allowCredentials": allow,
        "userVerification": "required",
        "timeout": 300_000,
    } } }))
}

pub(crate) fn plain_error(words: &str) -> Response {
    json(&serde_json::json!({ "error": words }))
}

/// A started ceremony as the script wants it.
fn started(started: PasskeyStarted, section: &str) -> Response {
    match started {
        PasskeyStarted::Options { ceremony, options } => {
            let Ok(options) = serde_json::from_str::<serde_json::Value>(&options) else {
                return failed();
            };
            json(&serde_json::json!({ "ceremony": ceremony, "options": options }))
        }
        PasskeyStarted::NotOnline => error(Text::PasskeyNotOnline),
        PasskeyStarted::NameMissing => error(Text::PasskeyNameMissing),
        PasskeyStarted::Full => error(Text::PasskeyFull),
        PasskeyStarted::NotProved(Proof::SignInAgain) => json(&serde_json::json!({
            "next": format!("/account?notice=sign_in_again#{section}")
        })),
        PasskeyStarted::NotProved(Proof::WrongPassword) => error(Text::WrongPassword),
        PasskeyStarted::WrongCode => error(Text::WrongCode),
        PasskeyStarted::NotProved(Proof::TooManyTries { wait_seconds })
        | PasskeyStarted::TooManyTries { wait_seconds } => {
            error(crate::web::pages::two_factor::wait_text(wait_seconds))
        }
        PasskeyStarted::NotProved(Proof::Proved) | PasskeyStarted::NoPasskey => failed(),
    }
}

/// `POST /account/passkeys/start`: proof it's you, a name, then the options
/// for making a passkey.
pub async fn add_start(who: UserSession, posted: Posted) -> Response {
    if let Some(refused) = from_another_site(&posted) {
        return refused;
    }
    let Some(token) = posted.context.token.clone() else {
        return failed();
    };
    let context = &posted.context;
    match context
        .state
        .auth
        .passkey_add_start(
            &who,
            token.as_str(),
            answer(&posted.answers, "passkey_name"),
            (
                answer(&posted.answers, "passkey_proof"),
                answer(&posted.answers, "passkey_code"),
            ),
            context.from,
            crate::web::now(),
        )
        .await
    {
        Err(problem) => crate::web::pages::common::server_error(problem),
        Ok(done) => started(done, "passkeys"),
    }
}

/// `POST /account/passkeys/finish`: the browser's new passkey.
pub async fn add_finish(who: UserSession, posted: Posted) -> Response {
    if let Some(refused) = from_another_site(&posted) {
        return refused;
    }
    let context = &posted.context;
    match context
        .state
        .auth
        .passkey_add_finish(
            &who,
            answer(&posted.answers, "ceremony"),
            answer(&posted.answers, "answer"),
            context.from,
            crate::web::now(),
        )
        .await
    {
        Err(problem) => crate::web::pages::common::server_error(problem),
        Ok(PasskeyAdded::Added) => {
            json(&serde_json::json!({ "next": "/account?notice=passkey_added#passkeys" }))
        }
        Ok(PasskeyAdded::Failed) => failed(),
    }
}

/// `POST /login/passkey/start`: the options for signing in as a name.
pub async fn sign_in_start(posted: Posted) -> Response {
    if let Some(refused) = from_another_site(&posted) {
        return refused;
    }
    let context = &posted.context;
    match context
        .state
        .auth
        .passkey_sign_in_start(
            answer(&posted.answers, "username"),
            context.from,
            crate::web::now(),
        )
        .await
    {
        Err(problem) => crate::web::pages::common::server_error(problem),
        Ok(done) => started(done, "passkeys"),
    }
}

/// What the username box asks the browser to fill in: a name, or a passkey it
/// holds for this site.
pub const USERNAME_OR_PASSKEY: &str = "username webauthn";

/// `POST /login/passkey/any/start`: the options for passkey autofill, which
/// name nobody (the browser offers the passkeys it holds for this site).
pub async fn sign_in_any_start(posted: Posted) -> Response {
    if let Some(refused) = from_another_site(&posted) {
        return refused;
    }
    let context = &posted.context;
    match context
        .state
        .auth
        .passkey_sign_in_any_start(context.from, crate::web::now())
        .await
    {
        Err(problem) => crate::web::pages::common::server_error(problem),
        Ok(done) => started(done, "passkeys"),
    }
}

/// `POST /login/passkey/finish`: signs in, setting the session cookie, and
/// says where to go.
pub async fn sign_in_finish(posted: Posted) -> Response {
    finish_sign_in(posted, false).await
}

/// `POST /login/passkey/any/finish`: the same, for the passkey the browser
/// offered on the username field.
pub async fn sign_in_any_finish(posted: Posted) -> Response {
    finish_sign_in(posted, true).await
}

async fn finish_sign_in(posted: Posted, any: bool) -> Response {
    if let Some(refused) = from_another_site(&posted) {
        return refused;
    }
    let context = &posted.context;
    let (ceremony, answer_text) = (
        answer(&posted.answers, "ceremony"),
        answer(&posted.answers, "answer"),
    );
    let outcome = if any {
        context
            .state
            .auth
            .passkey_sign_in_any_finish(ceremony, answer_text, context.from, crate::web::now())
            .await
    } else {
        context
            .state
            .auth
            .passkey_sign_in_finish(ceremony, answer_text, context.from, crate::web::now())
            .await
    };
    match outcome {
        Err(problem) => crate::web::pages::common::server_error(problem),
        Ok(LoginOutcome::LoggedIn(done)) => {
            // A `next` address (checked) wins; else the start page, else Home.
            let to = match next_page(answer(&posted.answers, "next")) {
                Some(next) => next,
                None => crate::web::pages::start_page::landing(context, &done.session).await,
            };
            match start_session(
                context,
                &done,
                context.token.as_ref(),
                crate::privacy::places::Way::Passkey,
            )
            .await
            {
                Ok(cookie) => with_cookie(json(&serde_json::json!({ "next": to })), &cookie),
                Err(problem) => crate::web::pages::common::server_error(problem),
            }
        }
        Ok(LoginOutcome::TooManyTries { wait_seconds }) => {
            crate::streams::events::note(
                crate::streams::events::Kind::Blocked,
                context.from,
                None,
                crate::privacy::places::Way::Passkey.word(),
            );
            error(crate::web::pages::two_factor::wait_text(wait_seconds))
        }
        // Said only after the passkey was proved (#315).
        Ok(LoginOutcome::AccessEnded) => error(Text::AccessEnded),
        // A passkey sign-in never asks for more steps; every other answer
        // is the one failure, named here so a new outcome can't be swallowed.
        Ok(
            LoginOutcome::CodeNeeded { .. }
            | LoginOutcome::SetUpNeeded { .. }
            | LoginOutcome::PasskeyNeeded
            | LoginOutcome::AccountBlocked { .. }
            | LoginOutcome::WrongUsernameOrPassword,
        ) => failed(),
    }
}

/// `POST /confirm/passkey/start`: the options for confirming it's you.
pub async fn confirm_start(who: UserSession, posted: Posted) -> Response {
    if let Some(refused) = from_another_site(&posted) {
        return refused;
    }
    match posted
        .context
        .state
        .auth
        .passkey_confirm_start(who.account_id(), crate::web::now())
        .await
    {
        Err(problem) => crate::web::pages::common::server_error(problem),
        Ok(done) => started(done, "passkeys"),
    }
}

/// `POST /confirm/passkey/finish`: this browser counts as confirmed for 10
/// minutes; the script then sends the form that asked.
pub async fn confirm_finish(who: UserSession, posted: Posted) -> Response {
    finish_confirming(who, posted, false).await
}

/// `POST /confirm/passkey/finish-high-risk`: the same, before one high-risk
/// change (#514).
pub async fn confirm_high_risk_finish(who: UserSession, posted: Posted) -> Response {
    finish_confirming(who, posted, true).await
}

async fn finish_confirming(who: UserSession, posted: Posted, high_risk: bool) -> Response {
    if let Some(refused) = from_another_site(&posted) {
        return refused;
    }
    let context = &posted.context;
    let Some(token) = context.token.clone() else {
        return failed();
    };
    let confirmed = context
        .state
        .auth
        .passkey_confirm_finish(
            who.account_id(),
            token.as_str(),
            answer(&posted.answers, "ceremony"),
            answer(&posted.answers, "answer"),
            context.from,
            crate::web::now(),
        )
        .await;
    let confirmed = match confirmed {
        Ok(true) if high_risk => context
            .state
            .auth
            .note_passkey_proof(who.account_id(), token.as_str(), crate::web::now())
            .await
            .map(|()| true),
        other => other,
    };
    match confirmed {
        Err(problem) => crate::web::pages::common::server_error(problem),
        Ok(true) => json(&serde_json::json!({ "confirmed": true })),
        Ok(false) => failed(),
    }
}
