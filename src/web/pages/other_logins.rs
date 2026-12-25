//! Signing in with a sign-in service (roadmap step 19, f56), and the
//! account page's "Ways to sign in" (f57): add Jellyfin, Plex or a sign-in
//! service to an account, remove one (never the last), or give an account
//! made from another service its first Bottleship password.
//!
//! Every change needs proof the account is the person's: their Bottleship
//! password, or, with none, a sign-in in the last 10 minutes. Each one is
//! logged, and emailed to the account's confirmed address.

use axum::http::StatusCode;
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{
    FirstPassword, JellyfinLink, LinkOutcome, LoginOutcome, PlexLink, Proof, ProviderLogin,
    UnlinkOutcome, UserSession, Ways,
};
use crate::oidc::{self, FinishFailed, Provider};
use crate::plex::{self, Purpose};
use crate::web::pages::common::{
    ACCOUNT, ACCOUNT_WAYS_JELLYFIN, ACCOUNT_WAYS_PASSWORD, ACCOUNT_WAYS_PLEX,
    ACCOUNT_WAYS_PLEX_BACK, ACCOUNT_WAYS_PROVIDER, ACCOUNT_WAYS_REMOVE, SIGN_IN, SIGN_IN_PROVIDER,
    SIGN_IN_PROVIDER_BACK, answer, redirect, server_error, with_cookie, with_status,
};
use crate::web::pages::plex_login::{forward_url, go_to_plex, waiting_page};
use crate::web::pages::setup::password_problem;
use crate::web::pages::sign_in;
use crate::web::pages::two_factor::wait_text;
use crate::web::plex_cookie::{clear_cookie, set_cookie};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, hidden_field, page, secondary_button,
    submit_button, text_field, text_field_as,
};
use crate::web::{Context, Posted, log_problem, now};

/// The buttons on the sign-in page, one per sign-in service.
pub fn sign_in_buttons(ui: &Ui, providers: &[Provider]) -> Markup {
    html! {
        @if !providers.is_empty() {
            h2 #providers-heading { (ui.t(Text::ProvidersSignInHeading)) }
            @for provider in providers {
                form method="post" action=(SIGN_IN_PROVIDER) {
                    (hidden_field("provider", &provider.id.to_string()))
                    button.button.button-secondary type="submit" {
                        (ui.t_with(Text::ProviderSignInButton, &provider.label))
                    }
                }
            }
        }
    }
}

/// The page that sends the browser to the service: a link and a `Refresh`
/// header (Bottleship's `form-action 'self'` rule applies to redirects after a
/// form), as for Plex.
fn go_to_service(context: &Context, started: &oidc::Started) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::ProviderGoingTitle)) }
        p { a href=(started.go_to) { (ui.t(Text::ProviderGoingLink)) } }
    };
    let mut response = page(&ui, Text::ProviderGoingTitle, false, main);
    if let Ok(value) = axum::http::HeaderValue::from_str(&format!("0;url={}", started.go_to)) {
        response
            .headers_mut()
            .insert(axum::http::HeaderName::from_static("refresh"), value);
    }
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    with_cookie(
        response,
        &set_cookie(context.scheme, &started.browser_token),
    )
}

async fn sign_in_problem(context: &Context, status: StatusCode, text: Text) -> Response {
    with_cookie(
        with_status(
            status,
            sign_in::provider_problem(context, Some((NoticeKind::Important, text))).await,
        ),
        &clear_cookie(context.scheme),
    )
}

fn provider_id(text: &str) -> Option<i64> {
    text.parse().ok().filter(|id| *id > 0)
}

/// `POST /login/with`: start signing in with a sign-in service.
pub async fn start(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = provider_id(answer(&answers, "provider")) else {
        return redirect(SIGN_IN);
    };
    // The same count as Plex's starts, so nobody can make the service
    // refuse Bottleship.
    match context
        .state
        .auth
        .count_plex_start(context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(wait_seconds)) => {
            return sign_in_problem(
                &context,
                StatusCode::TOO_MANY_REQUESTS,
                wait_text(wait_seconds),
            )
            .await;
        }
        Ok(None) => {}
    }
    let Some(back) = forward_url(&context, SIGN_IN_PROVIDER_BACK) else {
        return sign_in_problem(&context, StatusCode::BAD_REQUEST, Text::PlexNoAddress).await;
    };
    match context.state.oidc.start(id, None, &back, now()).await {
        Ok(started) => go_to_service(&context, &started),
        Err(error) => {
            oidc::log_failure(&error);
            sign_in_problem(
                &context,
                StatusCode::SERVICE_UNAVAILABLE,
                Text::ProviderUnreachable,
            )
            .await
        }
    }
}

/// `GET /login/with/back`: the service sent the browser back. For a
/// sign-in, the person is found and signed in; for adding the service to
/// an account, it is linked (only for that account's own browser).
pub async fn back(context: Context) -> Response {
    let scheme = context.scheme;
    let Some(browser) = context.plex_cookie.clone() else {
        return redirect("/login?notice=provider_expired");
    };
    let Some(back) = forward_url(&context, SIGN_IN_PROVIDER_BACK) else {
        return sign_in_problem(&context, StatusCode::BAD_REQUEST, Text::PlexNoAddress).await;
    };
    let state = context.query.get("state").unwrap_or("").to_string();
    let code = context.query.get("code").map(str::to_string);
    let finished = context
        .state
        .oidc
        .finish(&browser, &state, code.as_deref(), &back, now())
        .await;
    let finished = match finished {
        Ok(finished) => finished,
        Err(FinishFailed::NothingWaiting) => {
            return with_cookie(
                redirect("/login?notice=provider_expired"),
                &clear_cookie(scheme),
            );
        }
        Err(FinishFailed::Declined) => {
            return sign_in_problem(&context, StatusCode::FORBIDDEN, Text::ProviderDeclined).await;
        }
        Err(FinishFailed::Failed(error)) => {
            oidc::log_failure(&error);
            return sign_in_problem(
                &context,
                StatusCode::SERVICE_UNAVAILABLE,
                Text::ProviderUnreachable,
            )
            .await;
        }
    };
    if let Some(account) = finished.account_id {
        // Adding the service to an account: only that account's browser.
        let Some(session) = context.session.as_ref() else {
            return with_cookie(redirect(SIGN_IN), &clear_cookie(scheme));
        };
        let who = session.account_id();
        if who.get() != account {
            return with_cookie(redirect(ACCOUNT), &clear_cookie(scheme));
        }
        let service = format!("provider:{}", finished.provider.id);
        let outcome = context
            .state
            .auth
            .add_way_in(who, &service, &finished.person.subject, context.from, now())
            .await;
        let response = match outcome {
            Err(error) => return server_error(error),
            Ok(outcome) => {
                if outcome == LinkOutcome::Linked {
                    tell_owner(&context, who, &finished.provider.label, true).await;
                }
                redirect(link_notice(outcome))
            }
        };
        return with_cookie(response, &clear_cookie(scheme));
    }
    let outcome = context
        .state
        .auth
        .finish_provider_login(&finished, context.from, now())
        .await;
    let (status, text) = match outcome {
        Err(error) => return server_error(error),
        Ok(ProviderLogin::Login(LoginOutcome::LoggedIn(done))) => {
            return with_cookie(
                sign_in::signed_in(&context, &done, "", crate::privacy::places::Way::OtherLogin)
                    .await,
                &clear_cookie(scheme),
            );
        }
        Ok(ProviderLogin::Login(LoginOutcome::CodeNeeded { pending })) => {
            return with_cookie(
                sign_in::code_form(&Ui::current(), &pending, "", None),
                &clear_cookie(scheme),
            );
        }
        Ok(ProviderLogin::Login(LoginOutcome::PasskeyNeeded)) => {
            return redirect("/login?notice=use_passkey");
        }
        Ok(ProviderLogin::Login(LoginOutcome::SetUpNeeded { pending })) => {
            return with_cookie(
                sign_in::set_up_at_login(&context, &pending, None, "").await,
                &clear_cookie(scheme),
            );
        }
        Ok(ProviderLogin::Login(LoginOutcome::WrongUsernameOrPassword)) => {
            (StatusCode::OK, Text::ProviderNotLinked)
        }
        Ok(ProviderLogin::Login(
            LoginOutcome::TooManyTries { wait_seconds }
            | LoginOutcome::AccountBlocked { wait_seconds },
        )) => (StatusCode::TOO_MANY_REQUESTS, wait_text(wait_seconds)),
        Ok(ProviderLogin::Login(LoginOutcome::AccessEnded)) => (StatusCode::OK, Text::AccessEnded),
        Ok(ProviderLogin::NotLinked) => (StatusCode::FORBIDDEN, Text::ProviderNotLinked),
        Ok(ProviderLogin::NotAllowed) => (StatusCode::FORBIDDEN, Text::ProviderNotAllowed),
        Ok(ProviderLogin::NameTaken) => (StatusCode::OK, Text::ProviderNameTaken),
        Ok(ProviderLogin::BadName) => (StatusCode::OK, Text::ProviderBadName),
    };
    sign_in_problem(&context, status, text).await
}

// ----- The account page -------------------------------------------------------------

fn link_notice(outcome: LinkOutcome) -> &'static str {
    match outcome {
        LinkOutcome::Linked => "/account?notice=way_added#ways-heading",
        LinkOutcome::AlreadyYours => "/account?notice=way_already#ways-heading",
        LinkOutcome::TakenByOther => "/account?notice=way_taken#ways-heading",
        LinkOutcome::Gone => SIGN_IN,
    }
}

/// The account page's notices for this section.
pub fn notice_for(word: &str) -> Option<(NoticeKind, Text)> {
    Some(match word {
        "way_added" => (NoticeKind::Done, Text::WayAddedNotice),
        "way_already" => (NoticeKind::Important, Text::WayAlreadyNotice),
        "way_taken" => (NoticeKind::Important, Text::WayTakenNotice),
        "way_removed" => (NoticeKind::Done, Text::WayRemovedNotice),
        "way_last" => (NoticeKind::Important, Text::WayLastNotice),
        "way_expired" => (NoticeKind::Important, Text::PlexExpiredNotice),
        "way_unreachable" => (NoticeKind::Important, Text::ProviderUnreachable),
        "password_set" => (NoticeKind::Done, Text::PasswordSetNotice),
        "sign_in_again" => (NoticeKind::Important, Text::SignInAgainNotice),
        _ => return None,
    })
}

/// The name of a way in, as the page says it.
fn way_name(ui: &Ui, service: &str, providers: &[Provider]) -> String {
    match service {
        "jellyfin" => ui.t(Text::WayJellyfin).into_owned(),
        "plex" => ui.t(Text::WayPlex).into_owned(),
        other => other
            .strip_prefix("provider:")
            .and_then(|id| id.parse::<i64>().ok())
            .and_then(|id| providers.iter().find(|provider| provider.id == id))
            .map_or_else(
                || ui.t(Text::WayRemovedService).to_string(),
                |provider| provider.label.clone(),
            ),
    }
}

/// What the account page shows under "Ways to sign in".
pub struct WaysView<'a> {
    pub ways: &'a Ways,
    pub providers: &'a [Provider],
    pub jellyfin: bool,
    pub plex: bool,
    pub problems: &'a [Problem],
}

pub(super) fn proof_field(
    ui: &Ui,
    ways: &Ways,
    problems: &[Problem],
    name: &'static str,
) -> Markup {
    proof_field_in_row(ui, ways, problems, name, 0)
}

/// [`proof_field`] for a form that each row of a list has. Row 0 keeps the
/// plain `id`, which the list of problems links to.
pub(super) fn proof_field_in_row(
    ui: &Ui,
    ways: &Ways,
    problems: &[Problem],
    name: &'static str,
    row: usize,
) -> Markup {
    let id = match row {
        0 => name.to_string(),
        row => format!("{name}-{row}"),
    };
    html! {
        @if ways.has_password {
            (text_field_as(ui, &TextField {
                name,
                label: Text::CurrentPasswordLabel,
                hint: None,
                value: "",
                problem: crate::web::pages::common::problem_for(problems, name),
                autocomplete: "current-password",
                input: InputKind::Password,
            }, None, &id))
        }
    }
}

/// The "Ways to sign in" section of the account page.
pub fn ways_section(ui: &Ui, view: &WaysView<'_>) -> Markup {
    let ways = view.ways;
    let problems = view.problems;
    let addable: Vec<&Provider> = view
        .providers
        .iter()
        .filter(|provider| !ways.has(&format!("provider:{}", provider.id)))
        .collect();
    html! {
        h2 #ways-heading { (ui.t(Text::WaysHeading)) }
        p { (ui.t(Text::WaysIntro)) }
        @if !ways.has_password {
            p { (ui.t(Text::WaysNoPasswordProof)) }
        }
        ul {
            @if ways.has_password {
                li { (ui.t(Text::WayBottleshipPassword)) }
            }
            @for (row, way) in ways.links.iter().enumerate() {
                li {
                    (way_name(ui, &way.service, view.providers))
                    @if ways.count() > 1 {
                        form.inline method="post" action=(ACCOUNT_WAYS_REMOVE) novalidate {
                            (hidden_field("service", &way.service))
                            (proof_field_in_row(ui, ways, problems, "remove_proof", row))
                            (secondary_button(ui, Text::RemoveButton, Some((Text::WayRemoveContext, &way_name(ui, &way.service, view.providers)))))
                        }
                    }
                }
            }
        }
        @if ways.count() <= 1 {
            p { (ui.t(Text::WayOnlyOne)) }
        }
        @if !ways.has_password {
            h3 { (ui.t(Text::WaySetPasswordHeading)) }
            form method="post" action=(ACCOUNT_WAYS_PASSWORD) novalidate {
                (text_field(ui, &TextField {
                    name: "first_password",
                    label: Text::NewPasswordLabel,
                    hint: None,
                    value: "",
                    problem: crate::web::pages::common::problem_for(problems, "first_password"),
                    autocomplete: "new-password",
                    input: InputKind::Password,
                }))
                (text_field(ui, &TextField {
                    name: "first_password_again",
                    label: Text::NewPasswordAgainLabel,
                    hint: None,
                    value: "",
                    problem: crate::web::pages::common::problem_for(problems, "first_password_again"),
                    autocomplete: "new-password",
                    input: InputKind::Password,
                }))
                (submit_button(ui, Text::WaySetPasswordButton))
            }
        }
        @for provider in &addable {
            h3 { (ui.t_with(Text::WayAddHeading, &provider.label)) }
            form method="post" action=(ACCOUNT_WAYS_PROVIDER) novalidate {
                (hidden_field("provider", &provider.id.to_string()))
                (proof_field(ui, ways, problems, "provider_proof"))
                button.button type="submit" {
                    (ui.t_with(Text::WayAddButton, &provider.label))
                }
            }
        }
        @if view.plex && !ways.has("plex") {
            h3 { (ui.t_with(Text::WayAddHeading, &ui.t(Text::WayPlex))) }
            form method="post" action=(ACCOUNT_WAYS_PLEX) novalidate {
                (proof_field(ui, ways, problems, "plex_proof"))
                (submit_button(ui, Text::WayAddPlexButton))
            }
        }
        @if view.jellyfin && !ways.has("jellyfin") {
            h3 { (ui.t_with(Text::WayAddHeading, &ui.t(Text::WayJellyfin))) }
            form method="post" action=(ACCOUNT_WAYS_JELLYFIN) novalidate {
                (proof_field(ui, ways, problems, "jellyfin_proof"))
                (text_field(ui, &TextField {
                    name: "jellyfin_username",
                    label: Text::JellyfinUsernameLabel,
                    hint: None,
                    value: "",
                    problem: crate::web::pages::common::problem_for(problems, "jellyfin_username"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (text_field(ui, &TextField {
                    name: "jellyfin_password",
                    label: Text::JellyfinPasswordLabel,
                    hint: None,
                    value: "",
                    problem: crate::web::pages::common::problem_for(problems, "jellyfin_password"),
                    autocomplete: "off",
                    input: InputKind::Password,
                }))
                (submit_button(ui, Text::WayAddJellyfinButton))
            }
        }
    }
}

/// Emails the account's confirmed address that a way in was added or
/// removed, if email is set up. Failing to send never undoes the change.
async fn tell_owner(context: &Context, who: crate::auth::AccountId, what: &str, added: bool) {
    let email = match context.state.auth.confirmed_email_of(who).await {
        Ok(Some(email)) => email,
        Ok(None) => return,
        Err(error) => {
            log_problem(&error);
            return;
        }
    };
    if !matches!(context.state.mail.is_set_up().await, Ok(true)) {
        return;
    }
    let ui = Ui::current();
    let (subject, body) = if added {
        (Text::WayAddedMailSubject, Text::WayAddedMailBody)
    } else {
        (Text::WayRemovedMailSubject, Text::WayRemovedMailBody)
    };
    let body = format!("{}\n\n{what}\n\n{}", ui.t(body), ui.t(Text::WayMailFooter));
    match crate::mail::Message::new(&email, &ui.t(subject), &body) {
        Ok(message) => {
            if let Err(error) = context.state.mail.send(message, now()).await {
                crate::mail::log_failure(&error);
            }
        }
        Err(_) => crate::mail::log_no_address(),
    }
}

/// Checks the proof typed (or the fresh sign-in). `Err` is the page to show.
/// `section` is the id of the account page section to land on when the
/// person has to sign in again.
pub(super) async fn proved(
    who: &UserSession,
    context: &Context,
    typed: &str,
    field: &'static str,
    section: &'static str,
) -> Result<(), Box<Response>> {
    let Some(token) = context.token.clone() else {
        return Err(Box::new(redirect(SIGN_IN)));
    };
    let proof = context
        .state
        .auth
        .prove_it_is_you(who, token.as_str(), typed, context.from, now())
        .await;
    let (status, text) = match proof {
        Err(error) => return Err(Box::new(server_error(error))),
        Ok(Proof::Proved) => return Ok(()),
        Ok(Proof::SignInAgain) => {
            // Back to the section the person was in, not always the top one.
            return Err(Box::new(redirect(&format!(
                "/account?notice=sign_in_again#{section}"
            ))));
        }
        Ok(Proof::WrongPassword) => (StatusCode::OK, Text::WrongPassword),
        Ok(Proof::TooManyTries { wait_seconds }) => {
            (StatusCode::TOO_MANY_REQUESTS, wait_text(wait_seconds))
        }
    };
    Err(Box::new(with_status(
        status,
        super::account::render(who, context, None, &[Problem { field, text }], "").await,
    )))
}

/// `POST /account/ways/provider`: add a sign-in service to the account.
pub async fn add_provider(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = provider_id(answer(&answers, "provider")) else {
        return redirect(ACCOUNT);
    };
    if let Err(response) = proved(
        &who,
        &context,
        answer(&answers, "provider_proof"),
        "provider_proof",
        "ways-heading",
    )
    .await
    {
        return *response;
    }
    let Some(back) = forward_url(&context, SIGN_IN_PROVIDER_BACK) else {
        return redirect(ACCOUNT);
    };
    match context
        .state
        .oidc
        .start(id, Some(who.account_id().get()), &back, now())
        .await
    {
        Ok(started) => go_to_service(&context, &started),
        Err(error) => {
            oidc::log_failure(&error);
            redirect("/account?notice=way_unreachable#ways-heading")
        }
    }
}

/// `POST /account/ways/jellyfin`: add Jellyfin, checked by Jellyfin.
pub async fn add_jellyfin(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Err(response) = proved(
        &who,
        &context,
        answer(&answers, "jellyfin_proof"),
        "jellyfin_proof",
        "ways-heading",
    )
    .await
    {
        return *response;
    }
    let outcome = context
        .state
        .auth
        .link_jellyfin(
            &who,
            &context.state.jellyfin,
            answer(&answers, "jellyfin_username"),
            answer(&answers, "jellyfin_password"),
            context.from,
            now(),
        )
        .await;
    let problem = match outcome {
        Err(error) => return server_error(error),
        Ok(JellyfinLink::Done(outcome)) => {
            if outcome == LinkOutcome::Linked {
                tell_owner(
                    &context,
                    who.account_id(),
                    &Ui::current().t(Text::WayJellyfin),
                    true,
                )
                .await;
            }
            return redirect(link_notice(outcome));
        }
        Ok(JellyfinLink::NotConnected) => return redirect(ACCOUNT),
        Ok(JellyfinLink::WrongPassword) => Text::JellyfinWrongPassword,
        Ok(JellyfinLink::TooManyTries { wait_seconds }) => wait_text(wait_seconds),
        Ok(JellyfinLink::Unreachable) => Text::JellyfinUnreachable,
    };
    super::account::render(
        &who,
        &context,
        None,
        &[Problem {
            field: "jellyfin_password",
            text: problem,
        }],
        "",
    )
    .await
}

/// `POST /account/ways/plex`: add Plex: approve on Plex's page.
pub async fn add_plex(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if !context.state.plex.is_connected().await {
        return redirect(ACCOUNT);
    }
    if let Err(response) = proved(
        &who,
        &context,
        answer(&answers, "plex_proof"),
        "plex_proof",
        "ways-heading",
    )
    .await
    {
        return *response;
    }
    match context
        .state
        .auth
        .count_plex_start(context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(_)) => return redirect("/account?notice=way_unreachable#ways-heading"),
        Ok(None) => {}
    }
    let started = match context
        .state
        .plex
        .start_pin(Purpose::Link, Some(who.account_id().get()), now())
        .await
    {
        Ok(started) => started,
        Err(error) => {
            plex::log_failure(&error);
            return redirect("/account?notice=way_unreachable#ways-heading");
        }
    };
    go_to_plex(&context, &started, ACCOUNT_WAYS_PLEX_BACK)
        .unwrap_or_else(|| redirect("/account?notice=way_unreachable#ways-heading"))
}

/// `GET /account/ways/plex/back`: Plex sent the browser back (or the
/// waiting page checked again).
pub async fn plex_back(who: UserSession, context: Context) -> Response {
    let scheme = context.scheme;
    let Some(browser) = context.plex_cookie.clone() else {
        return redirect("/account?notice=way_expired#ways-heading");
    };
    match context
        .state
        .auth
        .count_plex_checks(context.from, now(), 600)
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(_)) => return redirect("/account?notice=way_unreachable#ways-heading"),
        Ok(None) => {}
    }
    let outcome = context
        .state
        .auth
        .finish_plex_link(&who, &context.state.plex, &browser, context.from, now())
        .await;
    let response = match outcome {
        Err(error) => return server_error(error),
        Ok(PlexLink::Waiting { code }) => {
            return waiting_page(&context, &code, ACCOUNT_WAYS_PLEX_BACK, ACCOUNT).await;
        }
        Ok(PlexLink::NothingWaiting) => redirect("/account?notice=way_expired#ways-heading"),
        Ok(PlexLink::Unreachable) => redirect("/account?notice=way_unreachable#ways-heading"),
        Ok(PlexLink::Done(outcome)) => {
            if outcome == LinkOutcome::Linked {
                tell_owner(
                    &context,
                    who.account_id(),
                    &Ui::current().t(Text::WayPlex),
                    true,
                )
                .await;
            }
            redirect(link_notice(outcome))
        }
    };
    with_cookie(response, &clear_cookie(scheme))
}

/// `POST /account/ways/remove`: remove a way in, never the last.
pub async fn remove(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Err(response) = proved(
        &who,
        &context,
        answer(&answers, "remove_proof"),
        "remove_proof",
        "ways-heading",
    )
    .await
    {
        return *response;
    }
    let service = answer(&answers, "service").to_string();
    let providers = context.state.oidc.providers().await.unwrap_or_default();
    let name = way_name(&Ui::current(), &service, &providers);
    match context
        .state
        .auth
        .remove_way_in(&who, &service, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(UnlinkOutcome::Removed) => {
            tell_owner(&context, who.account_id(), &name, false).await;
            redirect("/account?notice=way_removed#ways-heading")
        }
        Ok(UnlinkOutcome::LastWay) => redirect("/account?notice=way_last#ways-heading"),
        Ok(UnlinkOutcome::NotFound) => redirect(ACCOUNT),
    }
}

/// `POST /account/ways/password`: a first Bottleship password for an account
/// made from another service.
pub async fn set_password(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let new = answer(&answers, "first_password");
    if new != answer(&answers, "first_password_again") {
        let problems = [Problem {
            field: "first_password_again",
            text: Text::PasswordsDiffer,
        }];
        return super::account::render(&who, &context, None, &problems, "").await;
    }
    let Some(token) = context.token.clone() else {
        return redirect(SIGN_IN);
    };
    let outcome = context
        .state
        .auth
        .set_first_password(&who, token.as_str(), new, context.from, now())
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(FirstPassword::Set) => {
            tell_owner(
                &context,
                who.account_id(),
                &Ui::current().t(Text::WayBottleshipPassword),
                true,
            )
            .await;
            redirect("/account?notice=password_set#ways-heading")
        }
        Ok(FirstPassword::HasOne) => redirect(ACCOUNT),
        Ok(FirstPassword::SignInAgain) => redirect("/account?notice=sign_in_again#ways-heading"),
        Ok(FirstPassword::Refused(refused)) => {
            let problems = [Problem {
                field: "first_password",
                text: password_problem(refused),
            }];
            super::account::render(&who, &context, None, &problems, "").await
        }
    }
}
