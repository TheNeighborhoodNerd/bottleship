//! "Forgot your password?" (roadmap step 16, f41; E3, 2026-11-15).
//!
//! Two ways, both always giving the same answer whatever was typed, so the
//! page never tells whether an address or a name is known:
//!
//! - **Your email address:** a confirmed address gets a reset link (1 hour,
//!   once). Shown only once mail is set up.
//! - **No email address:** the Admin and Co-Admins are alerted, and an admin
//!   makes a new password from the Users page.
//!
//! Mail is sent after the answer, in the background, so answering doesn't
//! take longer when there is something to send.

use axum::http::StatusCode;
use axum::response::Response;
use maud::html;

use crate::auth::{AlertAsked, LinkReset, MIN_PASSWORD_CHARS, ResetAsked};
use crate::mail::Message;
use crate::web::pages::common::{
    FORGOT, FORGOT_ADMIN, FORGOT_EMAIL, RESET, answer, problem_for, redirect, server_error,
    with_status,
};
use crate::web::pages::email_links::{full_link, link_message, private, send_in_background};
use crate::web::pages::setup::password_problem;
use crate::web::pages::two_factor::wait_text;
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, hidden_field, notice, page, problem_list,
    submit_button, text_field,
};
use crate::web::{AppState, Context, Posted, now};

/// `GET /login/forgot`.
pub async fn show(context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("email_asked") => Some((NoticeKind::Done, Text::ForgotEmailAskedNotice)),
        Some("admin_told") => Some((NoticeKind::Done, Text::ForgotAdminToldNotice)),
        _ => None,
    };
    forgot_page(&context, message, &[]).await
}

async fn forgot_page(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let mail = matches!(context.state.mail.is_set_up().await, Ok(true));
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (ui.t(Text::ForgotTitle)) }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if mail {
            h2 { (ui.t(Text::ForgotEmailHeading)) }
            p { (ui.t(Text::ForgotEmailIntro)) }
            form method="post" action=(FORGOT_EMAIL) novalidate {
                (text_field(&ui, &TextField {
                    name: "email",
                    label: Text::EmailLabel,
                    hint: None,
                    value: "",
                    problem: problem_for(problems, "email"),
                    autocomplete: "email",
                    input: InputKind::Username,
                }))
                (submit_button(&ui, Text::ForgotEmailButton))
            }
        }
        h2 { (ui.t(Text::ForgotAdminHeading)) }
        p { (ui.t(Text::ForgotAdminIntro)) }
        form method="post" action=(FORGOT_ADMIN) novalidate {
            (text_field(&ui, &TextField {
                name: "username",
                label: Text::UsernameLabel,
                hint: None,
                value: "",
                problem: problem_for(problems, "username"),
                autocomplete: "username",
                input: InputKind::Username,
            }))
            (submit_button(&ui, Text::ForgotAdminButton))
        }
    };
    page(&ui, Text::ForgotTitle, !problems.is_empty(), main)
}

fn waiting(field: &'static str, wait_seconds: i64) -> [Problem; 1] {
    [Problem {
        field,
        text: wait_text(wait_seconds),
    }]
}

/// Builds the reset email and sends it after the answer has gone, so a
/// known address takes no longer to answer than an unknown one. The words
/// are the visitor's (`ui` is taken here: the spawned task can't see the
/// request's).
fn send_reset_later(state: AppState, to: String, code: String) {
    let ui = Ui::current();
    tokio::spawn(async move {
        let Some(link) = full_link(&state, &format!("/login/reset?code={code}")).await else {
            crate::mail::log_no_address();
            return;
        };
        let message = link_message(
            &ui,
            &to,
            Text::ResetMailSubject,
            Text::ResetMailBody,
            &link,
            Text::ResetMailFooter,
        );
        if let Some(message) = message
            && let Err(error) = state.mail.send(message, now()).await
        {
            crate::mail::log_failure(&error);
        }
    });
}

/// `POST /login/forgot/email`.
pub async fn ask_by_email(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    // With no mail, nothing can be sent: the same answer, and no link made
    // (the form isn't even shown then).
    if !matches!(context.state.mail.is_set_up().await, Ok(true)) {
        return redirect("/login/forgot?notice=email_asked");
    }
    let asked = context
        .state
        .auth
        .ask_for_reset(answer(&answers, "email"), context.from, now())
        .await;
    match asked {
        Err(error) => server_error(error),
        Ok(ResetAsked::TooManyTries { wait_seconds }) => with_status(
            StatusCode::TOO_MANY_REQUESTS,
            forgot_page(&context, None, &waiting("email", wait_seconds)).await,
        ),
        Ok(ResetAsked::Nothing) => redirect("/login/forgot?notice=email_asked"),
        Ok(ResetAsked::Send { to, code }) => {
            send_reset_later(context.state.clone(), to, code);
            redirect("/login/forgot?notice=email_asked")
        }
    }
}

/// `POST /login/forgot/admin`: "I have no email address: tell an admin".
pub async fn tell_an_admin(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let username = answer(&answers, "username").trim();
    // Asked on every path, so the answer takes the same time.
    let mail = matches!(context.state.mail.is_set_up().await, Ok(true));
    let asked = context
        .state
        .auth
        .alert_admins(username, context.from, now())
        .await;
    match asked {
        Err(error) => server_error(error),
        Ok(AlertAsked::TooManyTries { wait_seconds }) => with_status(
            StatusCode::TOO_MANY_REQUESTS,
            forgot_page(&context, None, &waiting("username", wait_seconds)).await,
        ),
        Ok(AlertAsked::Nothing) => redirect("/login/forgot?notice=admin_told"),
        Ok(AlertAsked::Raised {
            admins_to_email,
            for_owner,
            username,
        }) => {
            if mail && !admins_to_email.is_empty() {
                let ui = Ui::current();
                let advice = if for_owner {
                    Text::AlertMailOwnerAdvice
                } else {
                    Text::AlertMailAdvice
                };
                let body = format!(
                    "{}\n\n{username}\n\n{}",
                    ui.t(Text::AlertMailBody),
                    ui.t(advice)
                );
                let messages = admins_to_email
                    .iter()
                    .filter_map(|to| Message::new(to, &ui.t(Text::AlertMailSubject), &body).ok())
                    .collect();
                send_in_background(context.state.mail.clone(), messages);
            }
            redirect("/login/forgot?notice=admin_told")
        }
    }
}

/// `GET /login/reset?code=…`: the form for a new password. Opening it
/// changes nothing (mail scanners open links).
pub async fn reset_form(context: Context) -> Response {
    let code = context.query.get("code").unwrap_or("").to_string();
    match context.state.auth.reset_link_is_good(&code, now()).await {
        Err(error) => server_error(error),
        Ok(false) => not_valid(),
        Ok(true) => reset_page(&code, &[]),
    }
}

fn reset_page(code: &str, problems: &[Problem]) -> Response {
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (ui.t(Text::ResetTitle)) }
        p { (ui.t(Text::ResetIntro)) }
        form method="post" action=(RESET) novalidate {
            (hidden_field("code", code))
            (text_field(&ui, &TextField {
                name: "new_password",
                label: Text::NewPasswordLabel,
                hint: Some(Text::PasswordHintNew { min: MIN_PASSWORD_CHARS }),
                value: "",
                problem: problem_for(problems, "new_password"),
                autocomplete: "new-password",
                input: InputKind::Password,
            }))
            (text_field(&ui, &TextField {
                name: "new_password_again",
                label: Text::PasswordAgainLabel,
                hint: None,
                value: "",
                problem: problem_for(problems, "new_password_again"),
                autocomplete: "new-password",
                input: InputKind::Password,
            }))
            (submit_button(&ui, Text::ResetButton))
        }
    };
    private(page(&ui, Text::ResetTitle, !problems.is_empty(), main))
}

fn not_valid() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::ResetNotValidTitle)) }
        p { (ui.t(Text::ResetNotValidBody)) }
        p { a href=(FORGOT) { (ui.t(Text::ForgotPasswordLink)) } }
    };
    private(page(&ui, Text::ResetNotValidTitle, false, main))
}

/// `POST /login/reset`.
pub async fn reset(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let code = answer(&answers, "code");
    let new = answer(&answers, "new_password");
    if new != answer(&answers, "new_password_again") {
        let problems = [Problem {
            field: "new_password_again",
            text: Text::PasswordsDiffer,
        }];
        return reset_page(code, &problems);
    }
    match context
        .state
        .auth
        .reset_with_link(code, new, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(LinkReset::Done) => redirect("/login?notice=password_reset"),
        Ok(LinkReset::NotValid) => not_valid(),
        Ok(LinkReset::Refused(refused)) => reset_page(
            code,
            &[Problem {
                field: "new_password",
                text: password_problem(refused),
            }],
        ),
        Ok(LinkReset::TooManyTries { wait_seconds }) => with_status(
            StatusCode::TOO_MANY_REQUESTS,
            reset_page(code, &waiting("new_password", wait_seconds)),
        ),
    }
}
