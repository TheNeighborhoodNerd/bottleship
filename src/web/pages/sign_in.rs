//! Signing in (roadmap steps 4 and 5, f26 and f28).
//!
//! The password comes first. After a right password Bottleship may still owe a
//! second step, and which one is decided by the rules in [`crate::auth`], not
//! here: this page only shows whatever the back end says comes next.
//!
//! A sign-in that is waiting for its code is carried between pages by a
//! hidden form field. That token is good for nothing except finishing this one
//! sign-in, lasts ten minutes, and is useless without the code, so it needs no
//! more protection than the form it sits in.
//!
//! "No such username" and "wrong password" get the same answer on purpose
//! (see `Auth::start_login`), and so does this page.

use axum::http::StatusCode;
use axum::response::Response;
use maud::{Markup, html};

use crate::access::Viewer;
use crate::auth::{CodeOutcome, JellyfinLogin, LoggedIn, LoginOutcome, SetUpConfirm, SetUpStart};
use crate::privacy::places::Way;
use crate::streams::events::{Kind, note};
use crate::web::log_problem;
use crate::web::pages::common::{
    FORGOT, HOME, JOIN, SETUP, SIGN_IN, SIGN_IN_CODE, SIGN_IN_JELLYFIN, SIGN_IN_PLEX,
    SIGN_IN_SET_UP, answer, next_page, problem_for, redirect, server_error, start_session,
    with_cookie, with_status,
};
use crate::web::pages::site_pages::{draw_message, page_url};
use crate::web::pages::two_factor::{
    SetUpView, account_wait_text, recovery_page, set_up_page, wait_text,
};
use crate::web::text::Text;
use crate::web::ui::{
    Brand, InputKind, NoticeKind, Problem, TextField, Ui, brand_button, hidden_field, notice, page,
    page_with_meta, problem_list, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// `GET /login`.
pub async fn show(context: Context) -> Response {
    match context.state.auth.needs_first_admin().await {
        Err(error) => return server_error(error),
        Ok(true) => return redirect(SETUP),
        Ok(false) => {}
    }
    let next = next_page(context.query.get("next").unwrap_or("")).unwrap_or_default();
    if context.session.is_some() {
        return redirect(if next.is_empty() { HOME } else { &next });
    }
    // Only these exact words are understood, so the address can't be used to
    // put a message of someone's choosing on the page.
    let message = match context.query.get("notice") {
        Some("signed_out") => Some((NoticeKind::Done, Text::SignedOutNotice)),
        Some("signed_out_everywhere") => Some((NoticeKind::Done, Text::SignedOutEverywhereNotice)),
        Some("expired") => Some((NoticeKind::Important, Text::SignInExpired)),
        Some("use_passkey") => Some((NoticeKind::Important, Text::UsePasskeyNotice)),
        Some("jellyfin_off") => Some((NoticeKind::Important, Text::JellyfinOffNotice)),
        Some("plex_expired") => Some((NoticeKind::Important, Text::PlexExpiredNotice)),
        Some("provider_expired") => Some((NoticeKind::Important, Text::ProviderExpiredNotice)),
        Some("password_reset") => Some((NoticeKind::Done, Text::PasswordResetDoneNotice)),
        Some("account_deleted") => Some((NoticeKind::Done, Text::AccountDeletedNotice)),
        _ => None,
    };
    let shown = Shown {
        shared: true,
        more_open: matches!(message, Some((_, Text::PlexExpiredNotice))),
    };
    form_with(&context, &Ui::current(), message, "", &next, &[], shown).await
}

/// `POST /login`: the username and password.
pub async fn submit(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let ui = Ui::current();
    let next = next_page(answer(&answers, "next")).unwrap_or_default();
    let username = answer(&answers, "username").trim();
    // Strict account limits (#498): read on each sign-in. If it can't be
    // read, be strict.
    let strict = context
        .state
        .caddy
        .strict_account_limits()
        .await
        .unwrap_or(true);
    let outcome = context
        .state
        .auth
        .start_login_at(
            username,
            answer(&answers, "password"),
            context.from,
            crate::auth::home_gets_higher_account_limit(
                context.at_home,
                context.state.caddy.addresses_look_masked(),
                strict,
            ),
            now(),
        )
        .await;

    let problem = |text: Text| {
        [Problem {
            field: "username",
            text,
        }]
    };
    match outcome {
        Err(error) => server_error(error),
        Ok(LoginOutcome::LoggedIn(done)) => signed_in(&context, &done, &next, Way::Password).await,
        Ok(LoginOutcome::CodeNeeded { pending }) => code_form(&ui, &pending, &next, None),
        Ok(LoginOutcome::SetUpNeeded { pending }) => {
            set_up_at_login(&context, &pending, None, &next).await
        }
        Ok(LoginOutcome::PasskeyNeeded) => redirect("/login?notice=use_passkey"),
        Ok(LoginOutcome::WrongUsernameOrPassword) => {
            note(Kind::Failed, context.from, None, Way::Password.word());
            form(
                &context,
                &ui,
                None,
                username,
                &next,
                &problem(Text::WrongUsernameOrPassword),
            )
            .await
        }
        Ok(LoginOutcome::TooManyTries { wait_seconds }) => {
            note(Kind::Blocked, context.from, None, Way::Password.word());
            with_status(
                StatusCode::TOO_MANY_REQUESTS,
                form(
                    &context,
                    &ui,
                    None,
                    username,
                    &next,
                    &problem(wait_text(wait_seconds)),
                )
                .await,
            )
        }
        Ok(LoginOutcome::AccountBlocked { wait_seconds }) => {
            note(Kind::Blocked, context.from, None, Way::Password.word());
            with_status(
                StatusCode::TOO_MANY_REQUESTS,
                form(
                    &context,
                    &ui,
                    None,
                    username,
                    &next,
                    &problem(account_wait_text(wait_seconds)),
                )
                .await,
            )
        }
        // Said only after the password (and code) were right.
        Ok(LoginOutcome::AccessEnded) => {
            form(
                &context,
                &ui,
                None,
                username,
                &next,
                &problem(Text::AccessEnded),
            )
            .await
        }
    }
}

/// `POST /login/jellyfin`: Jellyfin checks the password (f53).
pub async fn submit_jellyfin(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let ui = Ui::current();
    let next = next_page(answer(&answers, "next")).unwrap_or_default();
    let outcome = context
        .state
        .auth
        .start_jellyfin_login(
            &context.state.jellyfin,
            answer(&answers, "jellyfin_username"),
            answer(&answers, "jellyfin_password"),
            context.from,
            now(),
        )
        .await;
    let problem = |text: Text| {
        [Problem {
            field: "jellyfin_username",
            text,
        }]
    };
    let text = match outcome {
        Err(error) => return server_error(error),
        Ok(JellyfinLogin::NotConnected) => return redirect("/login?notice=jellyfin_off"),
        Ok(JellyfinLogin::Login(LoginOutcome::LoggedIn(done))) => {
            return signed_in(&context, &done, &next, Way::Jellyfin).await;
        }
        Ok(JellyfinLogin::Login(LoginOutcome::CodeNeeded { pending })) => {
            return code_form(&ui, &pending, &next, None);
        }
        Ok(JellyfinLogin::Login(LoginOutcome::PasskeyNeeded)) => {
            return redirect("/login?notice=use_passkey");
        }
        Ok(JellyfinLogin::Login(LoginOutcome::SetUpNeeded { pending })) => {
            return set_up_at_login(&context, &pending, None, &next).await;
        }
        Ok(JellyfinLogin::Login(LoginOutcome::WrongUsernameOrPassword)) => {
            note(Kind::Failed, context.from, None, Way::Jellyfin.word());
            (StatusCode::OK, Text::JellyfinWrongPassword)
        }
        Ok(JellyfinLogin::Login(
            LoginOutcome::TooManyTries { wait_seconds }
            | LoginOutcome::AccountBlocked { wait_seconds },
        )) => {
            note(Kind::Blocked, context.from, None, Way::Jellyfin.word());
            (StatusCode::TOO_MANY_REQUESTS, wait_text(wait_seconds))
        }
        Ok(JellyfinLogin::Login(LoginOutcome::AccessEnded)) => (StatusCode::OK, Text::AccessEnded),
        Ok(JellyfinLogin::NameTaken) => (StatusCode::OK, Text::JellyfinNameTaken),
        Ok(JellyfinLogin::BadName) => (StatusCode::OK, Text::JellyfinBadName),
        Ok(JellyfinLogin::Unreachable) => {
            (StatusCode::SERVICE_UNAVAILABLE, Text::JellyfinUnreachable)
        }
    };
    let (status, text) = text;
    with_status(
        status,
        form(&context, &ui, None, "", &next, &problem(text)).await,
    )
}

/// The sign-in screen again, with a message about signing in with Plex.
pub(super) async fn plex_problem(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
) -> Response {
    let shown = Shown {
        shared: false,
        more_open: true,
    };
    form_with(context, &Ui::current(), message, "", "", &[], shown).await
}

/// The same with a message about another service, whose button is never folded.
pub(super) async fn provider_problem(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
) -> Response {
    form(context, &Ui::current(), message, "", "", &[]).await
}

/// `POST /login/code`: the second step.
pub async fn submit_code(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let ui = Ui::current();
    let pending = answer(&answers, "pending");
    let next = next_page(answer(&answers, "next")).unwrap_or_default();
    let code = answer(&answers, "code").trim();
    if code.is_empty() {
        return code_form(&ui, pending, &next, Some(Text::CodeMissing));
    }

    let outcome = context
        .state
        .auth
        .finish_login_with_code(pending, code, context.from, now())
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(CodeOutcome::LoggedIn(done)) => signed_in(&context, &done, &next, Way::Password).await,
        Ok(CodeOutcome::WrongCode) => {
            note(Kind::Failed, context.from, None, Way::Password.word());
            code_form(&ui, pending, &next, Some(Text::WrongCode))
        }
        Ok(CodeOutcome::TooManyTries { wait_seconds }) => {
            note(Kind::Blocked, context.from, None, Way::Password.word());
            with_status(
                StatusCode::TOO_MANY_REQUESTS,
                code_form(&ui, pending, &next, Some(wait_text(wait_seconds))),
            )
        }
        // The limit is silent (#498): the page is the wrong-code page, the
        // same as before and after. Only the owner is told, by email, once.
        Ok(CodeOutcome::WrongCodeLimitReached { tell }) => {
            note(Kind::Failed, context.from, None, Way::Password.word());
            if let Some(to) = tell {
                send_code_limit_mail(&context, &to);
            }
            code_form(&ui, pending, &next, Some(Text::WrongCode))
        }
        Ok(CodeOutcome::Expired) => start_again(),
        // The code was right: now it may be said (back at the first form).
        Ok(CodeOutcome::AccessEnded) => {
            form(
                &context,
                &ui,
                None,
                "",
                &next,
                &[Problem {
                    field: "username",
                    text: Text::AccessEnded,
                }],
            )
            .await
        }
    }
}

/// `POST /login/set-up`: an admin on an online Bottleship, set up as they sign in.
pub async fn submit_set_up(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let pending = answer(&answers, "pending");
    let next = next_page(answer(&answers, "next")).unwrap_or_default();
    let code = answer(&answers, "code").trim();
    if code.is_empty() {
        return set_up_at_login(&context, pending, Some(Text::CodeMissing), &next).await;
    }

    let outcome = context
        .state
        .auth
        .confirm_second_step_at_login(pending, code, context.from, now())
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(SetUpConfirm::Done {
            result,
            recovery_codes,
        }) => match start_session(&context, &result, context.token.as_ref(), Way::Password).await {
            // Signed in, and shown the recovery codes before anything else.
            Ok(cookie) => {
                let onward = if next.is_empty() {
                    super::start_page::landing(&context, &result.session).await
                } else {
                    next.clone()
                };
                with_cookie(recovery_page(&recovery_codes, &onward), &cookie)
            }
            Err(error) => server_error(error),
        },
        Ok(SetUpConfirm::WrongCode) => {
            set_up_at_login(&context, pending, Some(Text::SetUpWrongCode), &next).await
        }
        Ok(SetUpConfirm::TooManyTries { wait_seconds }) => with_status(
            StatusCode::TOO_MANY_REQUESTS,
            set_up_at_login(&context, pending, Some(wait_text(wait_seconds)), &next).await,
        ),
        Ok(SetUpConfirm::NothingToConfirm) => start_again(),
    }
}

/// The sign-in is complete: set the cookie and go on, back to the page the
/// visitor was trying to open if there was one (`next`, already checked to
/// be a page on Bottleship itself).
pub(super) async fn signed_in(
    context: &Context,
    done: &LoggedIn,
    next: &str,
    way: crate::privacy::places::Way,
) -> Response {
    // No `next` address: the person's start page, else Home. A `next`
    // address (checked to be a page here) always wins.
    let to = if next.is_empty() {
        super::start_page::landing(context, &done.session).await
    } else {
        next.to_string()
    };
    match start_session(context, done, context.token.as_ref(), way).await {
        Ok(cookie) => with_cookie(redirect(&to), &cookie),
        Err(error) => server_error(error),
    }
}

/// Emails the account's owner that the wrong-code limit was reached.
fn send_code_limit_mail(context: &Context, to: &str) {
    let ui = Ui::current();
    if let Ok(message) = crate::mail::Message::new(
        to,
        &ui.t(Text::CodeLimitMailSubject),
        &ui.t(Text::CodeLimitMailBody),
    ) {
        crate::web::pages::email_links::send_in_background(
            context.state.mail.clone(),
            vec![message],
        );
    }
}

/// The half-finished sign-in is gone (too old, or already used).
fn start_again() -> Response {
    redirect("/login?notice=expired")
}

/// Shows the set-up page for an admin who is stopped at sign-in. The key is
/// made the first time; after a mistake the same key is shown again.
pub(super) async fn set_up_at_login(
    context: &Context,
    pending: &str,
    problem: Option<Text>,
    next: &str,
) -> Response {
    let auth = &context.state.auth;
    let details = if problem.is_some() {
        auth.second_step_in_progress_at_login(pending, now()).await
    } else {
        match auth.start_second_step_at_login(pending, now()).await {
            Ok(SetUpStart::Started(details)) => Ok(Some(details)),
            Ok(SetUpStart::AlreadySetUp | SetUpStart::Expired) => Ok(None),
            Err(error) => Err(error),
        }
    };
    match details {
        Err(error) => server_error(error),
        Ok(None) => start_again(),
        Ok(Some(details)) => set_up_page(&SetUpView {
            title: Text::SetUpTitleRequired,
            intro: Some(Text::SetUpRequiredIntro),
            details: &details,
            action: SIGN_IN_SET_UP,
            pending: Some(pending),
            next,
            problem,
        }),
    }
}

/// The sign-in screen. Also Bottleship's front door for everyone not signed in
/// (there is no homepage, 2026-11-13), so it carries the admin's message
/// (who runs this, how to get an account, who to ask when stuck, any
/// maintenance) and links to every page open to everyone, in the admin's
/// order. If those can't be read, the form still shows: signing in must
/// always work.
async fn form(
    context: &Context,
    ui: &Ui,
    message: Option<(NoticeKind, Text)>,
    username: &str,
    next: &str,
    problems: &[Problem],
) -> Response {
    let shown = Shown::default();
    form_with(context, ui, message, username, next, problems, shown).await
}

/// How the sign-in screen is shown.
#[derive(Clone, Copy, Default)]
struct Shown {
    /// A plain visit to the page, not an answer to a form.
    shared: bool,
    /// "More ways to sign in" is open: Plex sent the person back, and the way
    /// to try again is in there.
    more_open: bool,
}

/// The sign-in screen. When shared it also carries the tags for search
/// engines and link previews: the screen is public, and is listed in the
/// sitemap.
async fn form_with(
    context: &Context,
    ui: &Ui,
    message: Option<(NoticeKind, Text)>,
    username: &str,
    next: &str,
    problems: &[Problem],
    shown: Shown,
) -> Response {
    let main = form_main(
        context,
        ui,
        message,
        username,
        next,
        problems,
        shown.more_open,
    )
    .await;
    if shown.shared {
        let title = ui.t(Text::SignInTitle);
        let meta = crate::web::seo::public_meta(context, ui, SIGN_IN, &title, "").await;
        return crate::web::seo::indexable(page_with_meta(
            ui,
            &title,
            !problems.is_empty(),
            main,
            &meta,
        ));
    }
    page(ui, Text::SignInTitle, !problems.is_empty(), main)
}

/// A page whose HTML asks for the sign-in box (`<bottleship-sign-in>`,
/// #461), for someone not signed in: the page fills the window in its
/// sandboxed frame, and Bottleship's own sign-in box sits over it. The box
/// is Bottleship's, never the page's: the page can't see what is typed.
pub(super) async fn over_page(
    context: &Context,
    title: &str,
    secret: &str,
    place: crate::home::templates::BoxPlace,
) -> Response {
    let ui = Ui::current();
    let path = context.here.split('?').next().unwrap_or("/");
    let next = if path == "/" { "" } else { path };
    let main = form_main(context, &ui, None, "", next, &[], false).await;
    let body = html! {
        main #main.sign-in-box.(place.class()) tabindex="-1" {
            (main)
        }
        iframe.page-behind src=(crate::web::page_files::files_url(secret)) title=(title)
            sandbox=(crate::web::page_files::FRAME_SANDBOX) referrerpolicy="no-referrer" {}
    };
    let mut response = crate::web::ui::bare_page(&ui, title, "sign-in-over", body);
    if let Some(policy) = crate::web::page_policy_with_own_frames() {
        response
            .headers_mut()
            .insert(axum::http::header::CONTENT_SECURITY_POLICY, policy);
        response.extensions_mut().insert(crate::web::OwnPolicy);
    }
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

/// What the sign-in screen holds: the admin's message, the forms for each
/// way of signing in, and the pages open to everyone. Also the box over a
/// page that asks for it (#461).
pub(super) async fn form_main(
    context: &Context,
    ui: &Ui,
    message: Option<(NoticeKind, Text)>,
    username: &str,
    next: &str,
    problems: &[Problem],
    more_open: bool,
) -> Markup {
    // Passkeys only once Bottleship is online with its domain (step 39).
    let passkeys_here = matches!(context.state.auth.passkey_domain().await, Ok(Some(_)));
    let owner_message = match context.state.auth.sign_in_message().await {
        Ok(text) => text,
        Err(error) => {
            log_problem(&error);
            String::new()
        }
    };
    // "Sign in with Jellyfin" shows only while Jellyfin is connected
    // (2026-11-15); without it, the usual name, password and two-factor.
    let jellyfin = context.state.jellyfin.is_connected().await;
    let plex = context.state.plex.is_connected().await;
    let providers = match context.state.oidc.providers().await {
        Ok(list) => list,
        Err(error) => {
            crate::oidc::log_failure(&error);
            Vec::new()
        }
    };
    let public_pages = match context.state.pages().menu(&Viewer::Anonymous).await {
        Ok(pages) => pages,
        Err(error) => {
            log_problem(&error);
            Vec::new()
        }
    };
    html! {
        (problem_list(ui, problems))
        h1 { (ui.t(Text::SignInTitle)) }
        @if let Some((kind, text)) = message {
            (notice(ui, kind, text))
        }
        @if !owner_message.trim().is_empty() {
            div.sign-in-message { (draw_message(&owner_message)) }
        }
        form method="post" action=(SIGN_IN) novalidate {
            @if !next.is_empty() {
                (hidden_field("next", next))
            }
            (text_field(ui, &TextField {
                name: "username",
                label: Text::UsernameLabel,
                hint: None,
                value: username,
                problem: problem_for(problems, "username"),
                // "webauthn" lets the browser offer its passkeys here
                // (passkey autofill) once the script has started that.
                autocomplete: if passkeys_here { crate::web::passkeys::USERNAME_OR_PASSKEY } else { "username" },
                input: InputKind::Username,
            }))
            (text_field(ui, &TextField {
                name: "password",
                label: Text::PasswordLabel,
                hint: None,
                value: "",
                problem: None,
                autocomplete: "current-password",
                input: InputKind::Password,
            }))
            (submit_button(ui, Text::SignInButton))
            @if passkeys_here {
                (super::passkeys::sign_in_button(ui))
            }
        }
        p { a href=(FORGOT) { (ui.t(Text::ForgotPasswordLink)) } }
        p { a href=(JOIN) { (ui.t(Text::HaveInviteCodeLink)) } }
        // Folded, so Sign in leads; open again when Jellyfin's own form has
        // something to say, or Plex sent the person back.
        @if jellyfin || plex {
            details.more-ways open[more_open || problems.iter().any(|problem| problem.field.starts_with("jellyfin_"))] {
                summary { (ui.t(Text::SignInMoreWays { jellyfin, plex })) }
                @if jellyfin {
                    h2 #jellyfin-heading { (ui.t(Text::JellyfinSignInHeading)) }
                    p { (ui.t(Text::JellyfinSignInIntro)) }
                    form method="post" action=(SIGN_IN_JELLYFIN) novalidate {
                        @if !next.is_empty() {
                            (hidden_field("next", next))
                        }
                        (text_field(ui, &TextField {
                            name: "jellyfin_username",
                            label: Text::JellyfinUsernameLabel,
                            hint: None,
                            value: "",
                            problem: problem_for(problems, "jellyfin_username"),
                            autocomplete: "username",
                            input: InputKind::Username,
                        }))
                        (text_field(ui, &TextField {
                            name: "jellyfin_password",
                            label: Text::JellyfinPasswordLabel,
                            hint: None,
                            value: "",
                            problem: problem_for(problems, "jellyfin_password"),
                            autocomplete: "current-password",
                            input: InputKind::Password,
                        }))
                        (brand_button(ui, Brand::Jellyfin, Text::JellyfinSignInButton))
                    }
                }
                @if plex {
                    h2 #plex-heading { (ui.t(Text::PlexSignInHeading)) }
                    p { (ui.t(Text::PlexSignInIntro)) }
                    form method="post" action=(SIGN_IN_PLEX) novalidate {
                        (brand_button(ui, Brand::Plex, Text::PlexSignInButton))
                    }
                }
            }
        }
        (super::other_logins::sign_in_buttons(ui, &providers))
        @if !public_pages.is_empty() {
            nav.sign-in-pages aria-labelledby="sign-in-pages-heading" {
                h2 #sign-in-pages-heading { (ui.t(Text::SignInPagesHeading)) }
                ul {
                    @for found in &public_pages {
                        li { a href=(page_url(&found.slug)) { (found.title) } }
                    }
                }
            }
        }
    }
}

pub(super) fn code_form(ui: &Ui, pending: &str, next: &str, problem: Option<Text>) -> Response {
    let problems: Vec<Problem> = problem
        .map(|text| Problem {
            field: "code",
            text,
        })
        .into_iter()
        .collect();
    let main = html! {
        (problem_list(ui, &problems))
        h1 { (ui.t(Text::CodeTitle)) }
        p { (ui.t(Text::CodeIntro)) }
        form method="post" action=(SIGN_IN_CODE) novalidate {
            (hidden_field("pending", pending))
            @if !next.is_empty() {
                (hidden_field("next", next))
            }
            (text_field(ui, &TextField {
                name: "code",
                label: Text::CodeLabel,
                hint: Some(Text::CodeHintSignIn),
                value: "",
                problem,
                autocomplete: "one-time-code",
                input: InputKind::Code,
            }))
            (submit_button(ui, Text::CodeContinueButton))
        }
    };
    page(ui, Text::CodeTitle, !problems.is_empty(), main)
}
