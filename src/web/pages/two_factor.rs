//! Setting up and turning off two-factor (roadmap step 5, f44), from the
//! account page and from the sign-in screens.
//!
//! The pages that show the key and the recovery codes are shared, so the two
//! routes in can't drift apart. Neither is ever cached or kept in the browser
//! history (every page is sent with `no-store`, see [`crate::web`]).

use axum::http::StatusCode;
use axum::response::Response;
use maud::html;

use crate::auth::{RemoveOutcome, SetUpConfirm, SetUpDetails, SetUpStart, UserSession};
use crate::web::confirm::HighRisk;
use crate::web::pages::account;
use crate::web::pages::common::{
    ACCOUNT, HOME, SIGN_IN, TWO_FACTOR_CONFIRM, answer, next_page, redirect, server_error,
    start_session, with_cookie, with_status,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, hidden_field, notice, page, problem_list,
    qr_code, submit_button, text_field,
};
use crate::web::{Posted, now};

/// What the set-up page shows.
pub struct SetUpView<'a> {
    pub title: Text,
    /// A sentence of explanation above the steps, when the visitor needs to
    /// know why they are here.
    pub intro: Option<Text>,
    pub details: &'a SetUpDetails,
    /// Where the code form is sent.
    pub action: &'static str,
    /// The half-finished sign-in this belongs to, when there is one.
    pub pending: Option<&'a str>,
    /// The page to open afterwards (already checked), or "" for none.
    pub next: &'a str,
    pub problem: Option<Text>,
}

/// The key to type into an authenticator app, and the form for the first code.
pub fn set_up_page(view: &SetUpView<'_>) -> Response {
    let ui = Ui::current();
    let problems: Vec<Problem> = view
        .problem
        .map(|text| Problem {
            field: "code",
            text,
        })
        .into_iter()
        .collect();
    let key = spaced(&view.details.secret.as_text());
    let app_address = view
        .details
        .secret
        .app_address(&ui.site_name, &view.details.username);

    let main = html! {
        (problem_list(&ui, &problems))
        h1 { (ui.t(view.title)) }
        @if let Some(intro) = view.intro {
            p { (ui.t(intro)) }
        }
        h2 { (ui.t(Text::SetUpStep1Heading)) }
        p { (ui.t(Text::SetUpStep1Body)) }
        @if let Some(qr) = qr_code(&ui, &app_address, Text::SetUpQrLabel) {
            p { (qr) }
        }
        p {
            span.label { (ui.t(Text::SetUpKeyLabel)) }
            br;
            code.key { (key) }
        }
        p { a href=(app_address) { (ui.t(Text::SetUpOpenInApp)) } }

        h2 { (ui.t(Text::SetUpStep2Heading)) }
        form method="post" action=(view.action) novalidate {
            @if !view.next.is_empty() {
                (hidden_field("next", view.next))
            }
            @if let Some(pending) = view.pending {
                (hidden_field("pending", pending))
            }
            (text_field(&ui, &TextField {
                name: "code",
                label: Text::SetUpCodeLabel,
                hint: Some(Text::SetUpCodeHint),
                value: "",
                problem: view.problem,
                autocomplete: "one-time-code",
                input: InputKind::Digits,
            }))
            (submit_button(&ui, Text::SetUpConfirmButton))
        }
    };
    page(&ui, view.title, !problems.is_empty(), main)
}

/// The recovery codes, shown once. Only reached right after two-factor was
/// switched on, so nothing here can be asked for again.
/// `next` is where the way on goes (already checked), or "" for Bottleship's
/// usual start page.
pub fn recovery_page(codes: &[String], next: &str) -> Response {
    let onward = if next.is_empty() { HOME } else { next };
    let ui = Ui::current();
    let main = html! {
        (notice(&ui, NoticeKind::Done, Text::TwoFactorNowOn))
        h1 { (ui.t(Text::RecoveryTitle)) }
        (notice(&ui, NoticeKind::Important, Text::RecoveryWarning))
        p { (ui.t(Text::RecoverySaveAdvice)) }
        p { (ui.t(Text::RecoveryExplain)) }
        ol.recovery-codes {
            @for code in codes {
                li { code { (code) } }
            }
        }
        p { a.button href=(onward) { (ui.t(Text::RecoveryContinue)) } }
    };
    page(&ui, Text::RecoveryTitle, false, main)
}

/// `AB12CD34` becomes `AB12 CD34`: easier to read aloud and to type from.
fn spaced(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + key.len() / 4);
    for (position, character) in key.chars().enumerate() {
        if position > 0 && position % 4 == 0 {
            out.push(' ');
        }
        out.push(character);
    }
    out
}

/// How long to wait, as a sentence. Short waits are counted in seconds,
/// longer ones in minutes rounded up, so "Wait 1 minutes" can't happen.
pub fn wait_text(wait_seconds: i64) -> Text {
    if wait_seconds < 90 {
        Text::TooManyTriesSeconds {
            seconds: wait_seconds.max(1),
        }
    } else {
        Text::TooManyTriesMinutes {
            minutes: (wait_seconds + 59) / 60,
        }
    }
}

/// The wait for a password sign-in stopped by the account's own count:
/// says that a passkey or the home network still work (#498).
pub fn account_wait_text(wait_seconds: i64) -> Text {
    if wait_seconds < 90 {
        Text::TooManyTriesAccountSeconds {
            seconds: wait_seconds.max(1),
        }
    } else {
        Text::TooManyTriesAccountMinutes {
            minutes: (wait_seconds + 59) / 60,
        }
    }
}

// ----- from the account page ------------------------------------------------

/// `POST /account/two-factor/start`: makes a key and shows it, after proof
/// that it is really the account holder asking.
pub async fn start(who: UserSession, posted: Posted) -> Response {
    // Codes for an account that so far only has a passkey: the passkey must
    // agree (#514), or a stolen password could add its own way past it.
    let here = posted.context.here.clone();
    let posted = match crate::web::confirm::if_it_has_a_second_step(posted, &here).await {
        Err(ask) => return ask,
        Ok(posted) => posted,
    };
    let Posted { context, answers } = posted;
    if let Err(response) = super::other_logins::proved(
        &who,
        &context,
        answer(&answers, "two_factor_proof"),
        "two_factor_proof",
        "two-factor-heading",
    )
    .await
    {
        return *response;
    }
    let auth = &context.state.auth;
    let then = next_page(context.query.get("then").unwrap_or("")).unwrap_or_default();
    match auth.start_second_step(&who, now()).await {
        Err(error) => server_error(error),
        Ok(SetUpStart::Started(details)) => set_up_page(&SetUpView {
            title: Text::SetUpTitleAccount,
            intro: None,
            details: &details,
            action: TWO_FACTOR_CONFIRM,
            pending: None,
            next: &then,
            problem: None,
        }),
        Ok(SetUpStart::AlreadySetUp) => redirect(ACCOUNT),
        Ok(SetUpStart::Expired) => redirect(SIGN_IN),
    }
}

/// `POST /account/two-factor/confirm`: checks the first code and, if right,
/// switches two-factor on, rotates the session cookie, and shows the recovery codes.
pub async fn confirm(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(token) = context.token.as_ref() else {
        return redirect(SIGN_IN);
    };
    let code = answer(&answers, "code").trim();
    let then = next_page(answer(&answers, "next")).unwrap_or_default();
    let auth = &context.state.auth;

    let problem = if code.is_empty() {
        Text::CodeMissing
    } else {
        match auth
            .confirm_second_step(token.as_str(), code, context.from, now())
            .await
        {
            Err(error) => return server_error(error),
            Ok(SetUpConfirm::Done {
                result,
                recovery_codes,
            }) => {
                // `confirm_second_step` already deleted the old session token in
                // the same transaction, so pass `None` for `previous`.
                return match start_session(
                    &context,
                    &result,
                    None,
                    crate::privacy::places::Way::Password,
                )
                .await
                {
                    Ok(cookie) => with_cookie(recovery_page(&recovery_codes, &then), &cookie),
                    Err(error) => server_error(error),
                };
            }
            Ok(SetUpConfirm::WrongCode) => Text::SetUpWrongCode,
            Ok(SetUpConfirm::TooManyTries { wait_seconds }) => {
                return with_status(
                    StatusCode::TOO_MANY_REQUESTS,
                    again(&context, &who, &then, wait_text(wait_seconds)).await,
                );
            }
            Ok(SetUpConfirm::NothingToConfirm) => return redirect(ACCOUNT),
        }
    };
    again(&context, &who, &then, problem).await
}

/// The set-up page again, with the same key, and what went wrong.
async fn again(
    context: &crate::web::Context,
    who: &UserSession,
    then: &str,
    problem: Text,
) -> Response {
    match context.state.auth.second_step_in_progress(who, now()).await {
        Err(error) => server_error(error),
        Ok(None) => redirect(ACCOUNT),
        Ok(Some(details)) => set_up_page(&SetUpView {
            title: Text::SetUpTitleAccount,
            intro: None,
            details: &details,
            action: TWO_FACTOR_CONFIRM,
            pending: None,
            next: then,
            problem: Some(problem),
        }),
    }
}

/// `POST /account/two-factor/remove`: switches two-factor off, after asking
/// for the password again. Being signed in isn't enough.
/// High risk too (#514): else a stolen password could swap the codes for new
/// ones and then pass every other check.
pub async fn remove(who: UserSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    let password = answer(&answers, "remove_password");
    let outcome = context
        .state
        .auth
        .remove_second_step(&who, password, context.from, now())
        .await;
    let (status, notice_text, problem) = match outcome {
        Err(error) => return server_error(error),
        Ok(RemoveOutcome::Removed) => return redirect("/account?notice=two_factor_removed"),
        Ok(RemoveOutcome::NotSetUp) => return redirect(ACCOUNT),
        Ok(RemoveOutcome::Refused(_)) => (
            StatusCode::FORBIDDEN,
            Some((NoticeKind::Important, Text::RemoveOnlineRefused)),
            None,
        ),
        Ok(RemoveOutcome::WrongPassword) => (StatusCode::OK, None, Some(Text::WrongPassword)),
        Ok(RemoveOutcome::TooManyTries { wait_seconds }) => (
            StatusCode::TOO_MANY_REQUESTS,
            None,
            Some(wait_text(wait_seconds)),
        ),
    };
    let problems: Vec<Problem> = problem
        .map(|text| Problem {
            field: "remove_password",
            text,
        })
        .into_iter()
        .collect();
    with_status(
        status,
        account::render(&who, &context, notice_text, &problems, "").await,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_shown_in_groups_of_four() {
        let groups =
            |key: &str| -> Vec<String> { spaced(key).split(' ').map(str::to_string).collect() };
        assert_eq!(groups("abcdefghij"), ["abcd", "efgh", "ij"]);
        assert_eq!(groups("abcd"), ["abcd"]);
        assert_eq!(spaced(""), String::new());
    }

    #[test]
    fn short_waits_are_in_seconds_and_long_ones_in_minutes() {
        assert_eq!(wait_text(0), Text::TooManyTriesSeconds { seconds: 1 });
        assert_eq!(wait_text(30), Text::TooManyTriesSeconds { seconds: 30 });
        assert_eq!(wait_text(89), Text::TooManyTriesSeconds { seconds: 89 });
        assert_eq!(wait_text(90), Text::TooManyTriesMinutes { minutes: 2 });
        assert_eq!(wait_text(600), Text::TooManyTriesMinutes { minutes: 10 });
        assert_eq!(wait_text(601), Text::TooManyTriesMinutes { minutes: 11 });
    }
}
