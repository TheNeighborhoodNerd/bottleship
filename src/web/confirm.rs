//! "Confirm it's you": the password again before a major admin change
//! (2026-11-16, issue #14): deleting accounts, changing ranks, new
//! passwords, invite links, sign-in services, connected services (Mail,
//! Plex, Jellyfin, Caddy) and backups.
//!
//! A handler asks for [`Confirmed`] instead of [`Posted`]. If this browser
//! signed in or confirmed its password in the last 10 minutes, the form goes
//! through as it is. If not, the person gets a page with the password box,
//! and the form they sent rides along in hidden fields: sending it posts
//! the same form again, to the same address, with the password added. So
//! nothing they typed is lost, and no script is needed.

use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::response::Response;
use maud::html;

use super::pages::common::{SIGN_IN, redirect, server_error, with_status};
use super::pages::two_factor::wait_text;
use super::text::Text;
use super::ui::{InputKind, NoticeKind, TextField, Ui, notice, page, submit_button, text_field};
use super::{AppState, Posted, now};
use crate::auth::Proof;

/// The password box's name. Never a name another form uses.
const FIELD: &str = "confirm_it_is_you";

/// A form for a major admin change, from a browser that confirmed its
/// password lately. The form's answers never include the password.
pub struct Confirmed(pub Posted);

impl FromRequest<AppState> for Confirmed {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        // With the query, so the site being edited (`?site=`) survives.
        let path = request.uri().path_and_query().map_or_else(
            || request.uri().path().to_string(),
            |at| at.as_str().to_string(),
        );
        let posted = Posted::from_request(request, state).await?;
        let context = &posted.context;
        let (Some(session), Some(token)) = (&context.session, &context.token) else {
            return Err(redirect(SIGN_IN));
        };
        let auth = &context.state.auth;
        let now = now();
        match auth.confirmed_lately(token.as_str(), now).await {
            Err(error) => return Err(server_error(error)),
            Ok(true) => return Ok(Self(without_password(posted))),
            Ok(false) => {}
        }
        let problem = match posted.answers.get(FIELD) {
            None => None,
            Some(typed) => {
                let proof = auth
                    .confirm_it_is_you(
                        session.account_id(),
                        token.as_str(),
                        typed,
                        context.from,
                        now,
                    )
                    .await;
                match proof {
                    Err(error) => return Err(server_error(error)),
                    Ok(Proof::Proved) => return Ok(Self(without_password(posted))),
                    Ok(Proof::WrongPassword) => Some(Text::WrongPassword),
                    Ok(Proof::TooManyTries { wait_seconds }) => Some(wait_text(wait_seconds)),
                    Ok(Proof::SignInAgain) => Some(Text::SignInAgainNotice),
                }
            }
        };
        // A passkey for this address can confirm too (step 39).
        let passkey = auth
            .passkeys_of(session.account_id())
            .await
            .is_ok_and(|passkeys| passkeys.iter().any(|passkey| passkey.here));
        Err(confirm_page(&path, &posted, problem, passkey))
    }
}

fn without_password(posted: Posted) -> Posted {
    let pairs = posted
        .answers
        .pairs()
        .filter(|(name, _)| *name != FIELD)
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    Posted {
        context: posted.context,
        answers: super::form::FormAnswers::from_pairs(pairs),
    }
}

fn confirm_page(path: &str, posted: &Posted, problem: Option<Text>, passkey: bool) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::ConfirmTitle)) }
        p { (ui.t(Text::ConfirmIntro)) }
        @if let Some(problem) = problem {
            (notice(&ui, NoticeKind::Important, problem))
        }
        form method="post" action=(path) novalidate {
            @for (name, value) in posted.answers.pairs().filter(|(name, _)| *name != FIELD) {
                input type="hidden" name=(name) value=(value);
            }
            (text_field(&ui, &TextField {
                name: FIELD,
                label: Text::CurrentPasswordLabel,
                hint: Some(Text::ConfirmHint),
                value: "",
                problem: None,
                autocomplete: "current-password",
                input: InputKind::Password,
            }))
            (submit_button(&ui, Text::ConfirmButton))
            @if passkey {
                (crate::web::pages::passkeys::confirm_button(&ui))
            }
        }
        p { a href="/admin" { (ui.t(Text::ConfirmCancel)) } }
    };
    let status = if problem.is_some() {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::OK
    };
    with_status(
        status,
        page(&ui, Text::ConfirmTitle, problem.is_some(), main),
    )
}
