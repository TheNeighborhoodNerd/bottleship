//! "Confirm it's you": the password again before a major admin change
//! (2026-11-16, issue #14): deleting accounts, changing ranks, new
//! passwords, invite links, sign-in services, connected services (Mail,
//! Plex, Jellyfin, Caddy) and backups.
//!
//! A handler asks for [`Confirmed`] instead of [`Posted`]. If this browser
//! signed in or confirmed its password lately, the form goes through as it is:
//! within 10 minutes of the last thing an admin did here, and an hour at most
//! (#636). Everyday actions and ones that make things safer don't ask. If not, the person gets a page with the password box,
//! and the form they sent rides along in hidden fields: sending it posts
//! the same form again, to the same address, with the password added. So
//! nothing they typed is lost, and no script is needed.
//!
//! **High-risk changes** (2026-12-10, #514) go through [`HighRisk`] or
//! [`high_risk`] instead: the same, and a new two-factor code every time, or
//! a passkey in place of both. So a stolen password and a signed-in browser
//! together still aren't enough. An account with neither is asked for its
//! password only; whatever must never happen without two-factor checks that
//! itself.

use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::response::Response;
use maud::html;

use super::pages::common::{
    CONFIRM_PASSKEY_FINISH, CONFIRM_PASSKEY_HIGH_RISK, SIGN_IN, redirect, server_error, with_status,
};
use super::pages::two_factor::wait_text;
use super::text::Text;
use super::ui::{InputKind, NoticeKind, TextField, Ui, notice, page, submit_button, text_field};
use super::{AppState, Posted, now};
use crate::auth::{CodeProof, Proof};

/// The password box's name. Never a name another form uses.
pub const FIELD: &str = "confirm_it_is_you";
/// The two-factor code's box.
pub const CODE_FIELD: &str = "confirm_code";
/// Where the form came from, kept in a hidden field so a wrong password does not lose it
/// and Cancel can go back there. Never passed on to the handler.
const BACK_FIELD: &str = "confirm_back";
/// Where Cancel goes when no page the form came from is known.
const CANCEL_FALLBACK: &str = "/admin";

/// A form for a major admin change, from a browser that confirmed its
/// password lately. The form's answers never include the password.
pub struct Confirmed(pub Posted);

impl FromRequest<AppState> for Confirmed {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let path = path_of(&request);
        let posted = Posted::from_request(request, state).await?;
        check(posted, &path, &[], Sure::Lately).await.map(Self)
    }
}

/// How sure [`check`] has to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sure {
    /// The password lately ([`crate::auth::Auth::confirmed_lately`]).
    Lately,
    /// The password (or a passkey) this time, however lately it was typed.
    PasswordNow,
    /// And a two-factor code.
    HighRisk,
}

/// For a form whose answer shows secrets (the Caddyfile, #515): the password
/// every time, so a stolen cookie shows nothing even right after a sign-in.
// The error is the page to answer with, as it is.
#[allow(clippy::result_large_err)]
pub async fn password_now(posted: Posted, path: &str) -> Result<Posted, Response> {
    check(posted, path, &[], Sure::PasswordNow).await
}

/// [`Confirmed`] for a handler that only sometimes needs more.
// The error is the page to answer with, as it is.
#[allow(clippy::result_large_err)]
pub async fn confirmed(posted: Posted, path: &str) -> Result<Posted, Response> {
    check(posted, path, &[], Sure::Lately).await
}

/// [`confirmed`], except when `safe`: an everyday action, or the side of a
/// switch that makes things safer (#636). Asked again at the form's own
/// address.
// The error is the page to answer with, as it is.
#[allow(clippy::result_large_err)]
pub async fn confirmed_unless(posted: Posted, safe: bool) -> Result<Posted, Response> {
    if safe {
        return Ok(posted);
    }
    let path = posted.context.here.clone();
    check(posted, &path, &[], Sure::Lately).await
}

/// A form for a high-risk change (#514), from someone who just proved it's
/// them. The form's answers never include the password or the code.
pub struct HighRisk(pub Posted);

impl FromRequest<AppState> for HighRisk {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let path = path_of(&request);
        let posted = Posted::from_request(request, state).await?;
        check(posted, &path, &[], Sure::HighRisk).await.map(Self)
    }
}

/// The same for a handler that only sometimes does something high-risk.
/// `path` is where the form was sent, and is asked again at.
// The error is the page to answer with, as it is.
#[allow(clippy::result_large_err)]
pub async fn high_risk(posted: Posted, path: &str) -> Result<Posted, Response> {
    check(posted, path, &[], Sure::HighRisk).await
}

/// [`high_risk`] with what is about to happen said on the page, a paragraph
/// each, the first as its question.
// The error is the page to answer with, as it is.
#[allow(clippy::result_large_err)]
pub async fn high_risk_about(
    posted: Posted,
    path: &str,
    about: &[String],
) -> Result<Posted, Response> {
    check(posted, path, about, Sure::HighRisk).await
}

/// [`high_risk`] for an account that has a second step; any other goes
/// through as it is.
// The error is the page to answer with, as it is.
#[allow(clippy::result_large_err)]
pub async fn if_it_has_a_second_step(posted: Posted, path: &str) -> Result<Posted, Response> {
    let Some(session) = &posted.context.session else {
        return Err(redirect(SIGN_IN));
    };
    let (auth, account) = (&posted.context.state.auth, session.account_id());
    let has_one = match (
        auth.has_codes(account).await,
        auth.passkeys_of(account).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return Err(server_error(error)),
        (Ok(codes), Ok(passkeys)) => codes || passkeys.iter().any(|passkey| passkey.here),
    };
    if has_one {
        high_risk(posted, path).await
    } else {
        Ok(posted)
    }
}

// With the query, so the site being edited (`?site=`) survives.
fn path_of(request: &Request) -> String {
    request.uri().path_and_query().map_or_else(
        || request.uri().path().to_string(),
        |at| at.as_str().to_string(),
    )
}

// The error is the page to answer with, as it is.
#[allow(clippy::result_large_err)]
async fn check(
    posted: Posted,
    path: &str,
    about: &[String],
    sure: Sure,
) -> Result<Posted, Response> {
    let high_risk = sure == Sure::HighRisk;
    let context = &posted.context;
    let (Some(session), Some(token)) = (&context.session, &context.token) else {
        return Err(redirect(SIGN_IN));
    };
    let auth = &context.state.auth;
    let account = session.account_id();
    let now = now();

    // A passkey stands in for the password and the code.
    if sure != Sure::Lately {
        match auth.use_passkey_proof(account, token.as_str(), now).await {
            Err(error) => return Err(server_error(error)),
            Ok(true) => return Ok(without_proof(posted)),
            Ok(false) => {}
        }
    }

    let mut ask = Ask {
        high_risk,
        one_use: sure != Sure::Lately,
        ..Ask::default()
    };
    let lately = if sure == Sure::PasswordNow {
        Ok(false)
    } else {
        auth.confirmed_lately(token.as_str(), now).await
    };
    match lately {
        Err(error) => return Err(server_error(error)),
        Ok(true) => {}
        Ok(false) => match posted.answers.get(FIELD) {
            None => ask.password = true,
            Some(typed) => {
                let proof = auth
                    .confirm_it_is_you(account, token.as_str(), typed, context.from, now)
                    .await;
                ask.problem = match proof {
                    Err(error) => return Err(server_error(error)),
                    Ok(Proof::Proved) => None,
                    Ok(Proof::WrongPassword) => Some(Text::WrongPassword),
                    Ok(Proof::TooManyTries { wait_seconds }) => Some(wait_text(wait_seconds)),
                    Ok(Proof::SignInAgain) => Some(Text::SignInAgainNotice),
                };
                ask.password = ask.problem.is_some();
            }
        },
    }
    // A passkey for this address can confirm too (step 39). When the list
    // can't be read, a high-risk change must not go through as if there
    // were none.
    let has_passkey = match auth.passkeys_of(account).await {
        Ok(passkeys) => passkeys.iter().any(|passkey| passkey.here),
        Err(error) if high_risk => return Err(server_error(error)),
        Err(_) => false,
    };
    if high_risk {
        let has_codes = match auth.has_codes(account).await {
            Err(error) => return Err(server_error(error)),
            Ok(has_codes) => has_codes,
        };
        if has_codes {
            ask.code = true;
            // The password first: a wrong one must not use a code up.
            if !ask.password
                && let Some(typed) = posted.answers.get(CODE_FIELD)
            {
                match auth
                    .confirm_with_code(account, typed, context.from, now)
                    .await
                {
                    Err(error) => return Err(server_error(error)),
                    Ok(CodeProof::Proved) => ask.code = false,
                    Ok(CodeProof::WrongCode) => ask.problem = Some(Text::WrongCode),
                    Ok(CodeProof::TooManyTries { wait_seconds }) => {
                        ask.problem = Some(wait_text(wait_seconds));
                    }
                }
            }
        } else if has_passkey {
            // Passkeys only: nothing to type will do.
            ask.password = false;
            ask.passkey_only = true;
        }
    }
    if ask.password || ask.code || ask.passkey_only {
        return Err(confirm_page(path, &posted, about, &ask, has_passkey));
    }
    Ok(if sure != Sure::Lately {
        without_proof(posted)
    } else {
        // A code stays: the handler may be about to ask for one
        // ([`high_risk`]).
        without(posted, |name| name == FIELD)
    })
}

/// What the "Confirm it's you" page asks for.
#[derive(Default)]
struct Ask {
    high_risk: bool,
    /// A passkey confirms this one form, not the next 10 minutes.
    one_use: bool,
    password: bool,
    code: bool,
    passkey_only: bool,
    problem: Option<Text>,
}

fn is_proof(name: &str) -> bool {
    name == FIELD || name == CODE_FIELD || name == BACK_FIELD
}

/// A path on this site and nothing else: it starts with one slash, so it can't be another
/// site (`//host`, `/\host`, `https:…`), and holds no control characters.
fn local_path(value: &str) -> Option<&str> {
    let ok = value.len() <= 2000
        && value.starts_with('/')
        && !value.starts_with("//")
        && !value.contains('\\')
        && !value.chars().any(char::is_control);
    ok.then_some(value)
}

/// Where Cancel goes back to: the page the form was sent from. A hidden field kept from the
/// first confirm page wins (the browser's own `Referer` is then the confirm page); otherwise
/// the `Referer`, when it names this same site. Only a safe local path, else `None`.
fn return_address(
    field: Option<&str>,
    referrer: Option<&str>,
    host: Option<&str>,
) -> Option<String> {
    if let Some(kept) = field.and_then(local_path) {
        return Some(kept.to_string());
    }
    let referrer = referrer?.trim();
    let rest = referrer
        .strip_prefix("https://")
        .or_else(|| referrer.strip_prefix("http://"))?;
    let (site, path) = rest.split_at(rest.find('/')?);
    host.filter(|host| host.eq_ignore_ascii_case(site))?;
    local_path(path).map(str::to_string)
}

/// The page someone is on: the one asked for, or the one a form was sent
/// from. `None` when a form doesn't say.
pub fn page_behind(request: &Request) -> Option<String> {
    if request.method() == axum::http::Method::GET {
        return local_path(&path_of(request)).map(str::to_string);
    }
    let header = |name| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
    };
    return_address(
        None,
        header(axum::http::header::REFERER),
        header(axum::http::header::HOST),
    )
}

fn without_proof(posted: Posted) -> Posted {
    without(posted, is_proof)
}

fn without(posted: Posted, left_out: impl Fn(&str) -> bool) -> Posted {
    let pairs = posted
        .answers
        .pairs()
        .filter(|(name, _)| !left_out(name))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    Posted {
        context: posted.context,
        answers: super::form::FormAnswers::from_pairs(pairs),
    }
}

/// The shell for the confirm page: it answers at the form's own address (a page that only
/// accepts posts), so the menu marking and its tint would be those of whatever section that
/// address belongs to. With a return page, the page is drawn as if opened there, so coming from
/// a container keeps Containers marked.
fn shell_for(ui: Ui, back: Option<&str>) -> Ui {
    match back {
        Some(back) => Ui {
            here: back.into(),
            ..ui
        },
        None => ui,
    }
}

fn confirm_page(
    path: &str,
    posted: &Posted,
    about: &[String],
    ask: &Ask,
    passkey: bool,
) -> Response {
    let intro = if ask.passkey_only {
        Text::ConfirmIntroPasskey
    } else if ask.high_risk {
        Text::ConfirmIntroHighRisk
    } else {
        Text::ConfirmIntro
    };
    let back = return_address(
        posted.answers.get(BACK_FIELD),
        posted.context.referrer.as_deref(),
        posted.context.host.as_deref(),
    );
    let ui = shell_for(Ui::current(), back.as_deref());
    let main = html! {
        h1 { (ui.t(Text::ConfirmTitle)) }
        @for (n, said) in about.iter().enumerate() {
            p { @if n == 0 { strong { (said) } } @else { (said) } }
        }
        p { (ui.t(intro)) }
        @if let Some(problem) = ask.problem {
            (notice(&ui, NoticeKind::Important, problem))
        }
        form method="post" action=(path) novalidate {
            @for (name, value) in posted.answers.pairs().filter(|(name, _)| !is_proof(name)) {
                input type="hidden" name=(name) value=(value);
            }
            @if let Some(back) = &back {
                input type="hidden" name=(BACK_FIELD) value=(back);
            }
            @if ask.password {
                (text_field(&ui, &TextField {
                    name: FIELD,
                    label: Text::CurrentPasswordLabel,
                    hint: Some(Text::ConfirmHint),
                    value: "",
                    problem: None,
                    autocomplete: "current-password",
                    input: InputKind::Password,
                }))
            }
            @if ask.code {
                (text_field(&ui, &TextField {
                    name: CODE_FIELD,
                    label: Text::CodeLabel,
                    hint: Some(Text::ConfirmCodeHint),
                    value: "",
                    problem: None,
                    autocomplete: "one-time-code",
                    input: InputKind::Code,
                }))
            }
            @if ask.password || ask.code {
                (submit_button(&ui, Text::ConfirmButton))
            }
            @if passkey {
                (crate::web::pages::passkeys::confirm_button(
                    &ui,
                    if ask.one_use { CONFIRM_PASSKEY_HIGH_RISK } else { CONFIRM_PASSKEY_FINISH },
                ))
            }
        }
        p { a href=(back.as_deref().unwrap_or(CANCEL_FALLBACK)) { (ui.t(Text::ConfirmCancel)) } }
    };
    let status = if ask.problem.is_some() {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::OK
    };
    with_status(
        status,
        page(&ui, Text::ConfirmTitle, ask.problem.is_some(), main),
    )
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
