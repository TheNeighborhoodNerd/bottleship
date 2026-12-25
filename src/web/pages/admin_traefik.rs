//! Traefik on the Proxy page (0.0.6): which proxy it is, connecting Traefik,
//! what Bottleship found there, how it runs, and stopping.
//!
//! Only the Admin changes the proxy (#209). A connection is kept when it is
//! looked through, sealed, so the password never travels back to the browser.

use std::collections::BTreeSet;

use axum::response::Response;
use maud::{Markup, html};

use super::admin_caddy::one_command;
use super::common::{
    ADMIN_CADDY, ADMIN_TRAEFIK_AGAIN, ADMIN_TRAEFIK_LOOK, ADMIN_TRAEFIK_STOP, ADMIN_TRAEFIK_USE,
    answer, is_owner, owner_only, redirect, server_error,
};
use crate::auth::{AuthError, Exposure, TwoStepAdminSession};
use crate::caddy::self_test::{Check, Report};
use crate::traefik::api::{Believes, Rival, Whose};
use crate::traefik::watch::State;
use crate::traefik::{Look, Outcome, Reach, Removal, Without, words};
use crate::web::confirm::{Confirmed, FIELD, password_now};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, notice_and, page, section_titled};
use crate::web::{AppState, Context, Posted, now};

/// The Proxy page with Traefik picked, before it is in use.
const PICKED: &str = "/admin/caddy?proxy=traefik";

/// Which side of the Proxy page to show: the one picked, else the one in use.
pub(super) async fn picked(context: &Context) -> Result<bool, AuthError> {
    Ok(context.state.traefik.is_on().await? || context.query.get("proxy") == Some("traefik"))
}

/// The choice between the two. Picking one only shows its side.
pub(super) fn which(traefik: bool) -> Markup {
    let one = |value: &str, on: bool, name: &str, hint: &str| {
        let id = ["proxy-", value].concat();
        let hint_id = [&id, "-hint"].concat();
        html! {
            div.choice {
                input type="radio" id=(id) name="proxy" value=(value) aria-describedby=(hint_id) autocomplete="off" checked[on];
                label for=(id) { (name) }
                p.mode-what id=(hint_id) { (hint) }
            }
        }
    };
    section_titled(
        "which-proxy",
        words::WHICH,
        None,
        html! {
            form.goes-on-pick method="get" action=(ADMIN_CADDY) {
                fieldset.field.mode-segments aria-labelledby="which-proxy" {
                    div.choices {
                    (one("caddy", !traefik, words::CADDY, words::CADDY_HINT))
                    (one("traefik", traefik, words::TRAEFIK, words::TRAEFIK_HINT))
                    }
                }
                button.button.button-secondary type="submit" { (words::PICK) }
            }
        },
    )
}

fn card(title: &str, pill: Option<(&str, &str)>, body: Markup) -> Markup {
    html! {
        section.card.part.host-steps.proxy-traefik aria-labelledby="traefik-heading" {
            h2 #traefik-heading {
                (title)
                @if let Some((said, state)) = pill { (words::SPACE) span.state-pill.{ "state-" (state) } { (said) } }
            }
            (body)
        }
    }
}

fn post(action: &str, button: &str, inside: Markup) -> Markup {
    html! {
        form method="post" action=(action) {
            (inside)
            div.host-steps-buttons { button.button type="submit" { (button) } }
        }
    }
}

fn how_to(open: bool) -> Markup {
    let lines = |text: &str| html! { pre.config-text tabindex="0" { code { (text) } } };
    html! {
        details open[open] {
            summary { (words::HOW) }
            p { (words::HOW_FOLDER) }
            (lines(words::HOW_FOLDER_TEXT))
            p { (words::HOW_API) }
            (lines(words::HOW_API_TEXT))
            p { (words::HOW_LOGIN) }
            (lines(words::HOW_LOGIN_TEXT))
            p.hint { (words::HOW_RESTART) }
        }
    }
}

/// The form with the address and the password.
fn connection_form(reach: &Reach, login: bool, problem: Option<&str>) -> Markup {
    let kept = !reach.password.is_empty();
    let said = problem.map(|_| "traefik-problem");
    html! {
        @if let Some(problem) = problem {
            p.notice.notice-important #traefik-problem role="alert" { (problem) }
        }
        (post(ADMIN_TRAEFIK_LOOK, words::LOOK, html! {
            div.field {
                label.label for="traefik-api" { (words::ADDRESS) }
                p.hint #traefik-api-hint { (words::ADDRESS_HINT) }
                input.text-input #traefik-api type="url" name="api" value=(reach.api) maxlength="300"
                    autocomplete="off" spellcheck="false" aria-describedby=(said.unwrap_or("traefik-api-hint"));
            }
            details open[login || !reach.name.is_empty()] {
                summary { (words::LOGIN) }
                div.field {
                    label.label for="traefik-name" { (words::NAME) }
                    input.text-input #traefik-name type="text" name="name" value=(reach.name) maxlength="200"
                        autocomplete="off" autocapitalize="off" spellcheck="false";
                }
                div.field {
                    label.label for="traefik-password" { (words::PASSWORD) }
                    p.hint #traefik-password-hint { (if kept { words::PASSWORD_KEPT } else { words::PASSWORD_HINT }) }
                    input.text-input #traefik-password type="password" name="password" maxlength="500"
                        placeholder=[kept.then_some(crate::web::ui::SAVED_SECRET_SHOWN)]
                        autocomplete="off" aria-describedby="traefik-password-hint";
                }
            }
        }))
    }
}

fn connect(reach: &Reach, has_folder: bool, login: bool, problem: Option<&str>) -> Markup {
    let by_hand = card(
        words::CONNECT,
        None,
        html! {
            p { (words::CONNECT_LEAD) }
            // Not twice, when that is also what went wrong.
            @if !has_folder && problem != Some(words::NO_FOLDER) { p.notice.notice-important { (words::NO_FOLDER) } }
            (how_to(false))
            (connection_form(reach, login, problem))
        },
    );
    html! {
        // It gives Bottleship the folder. With that, the form is quicker.
        @if !has_folder { (one_command(&Ui::current(), words::ONE_COMMAND, true)) }
        (by_hand)
    }
}

fn believes_line(believes: &Believes) -> Markup {
    let (what, then) = words::believes(believes);
    html! {
        li { strong { (what) } (words::SPACE) (then) br; code { (believes.setting) } }
    }
}

/// Those that answer for Bottleship's addresses, the pasted ones together.
fn rival_lines<'a>(rivals: &'a [Rival], app: impl Fn(&'a Rival) -> Option<&'a str>) -> Markup {
    let pasted: BTreeSet<&str> = rivals
        .iter()
        .filter(|rival| rival.whose == Whose::Pasted)
        .map(|rival| rival.router.as_str())
        .collect();
    html! {
        @if !pasted.is_empty() {
            li {
                strong { (words::PASTED) } (words::SPACE) (words::PASTED_DO) (words::SPACE)
                @for (place, name) in pasted.iter().enumerate() { @if place > 0 { (words::COMMA) } code { (name) } }
            }
        }
        @for rival in rivals.iter().filter(|rival| rival.whose != Whose::Pasted) { (rival_line(rival, app(rival))) }
    }
}

fn rival_line(rival: &Rival, app: Option<&str>) -> Markup {
    let (what, then) = words::has_router(rival, app);
    html! {
        li {
            strong { (what) } (words::STOP_SPACE) (then) (words::SPACE)
            @if rival.name != "*" { (words::REMOVE_ROUTER) }
        }
    }
}

fn again(button: &str) -> Markup {
    post(ADMIN_TRAEFIK_AGAIN, button, html! {})
}

/// What a look before anything is changed found.
fn found(look: &Look, reach: &Reach) -> Markup {
    let title = words::title(&look.version);
    if let Some(refused) = &look.refused {
        let app = |rival: &Rival| -> Option<&str> {
            let known = look.names.iter().find(|(name, _)| *name == rival.name);
            known.and_then(|(_, app)| app.as_deref())
        };
        return card(
            &title,
            Some((words::NOT_SAFE, "down")),
            html! {
                p { (words::NOTHING_CHANGED) }
                ul {
                    (rival_lines(&look.rivals, app))
                    @for believes in &look.believes { (believes_line(believes)) }
                    @if let Some(why) = words::why(refused) { li { (why) } }
                }
                (again(words::LOOK_AGAIN))
            },
        );
    }
    let resolver = reach.resolver.as_ref().or(look.usual_resolver.as_ref());
    let chosen = |name: &str| resolver.is_some_and(|one| one == name);
    card(
        &title,
        Some((words::READY, "up")),
        html! {
            p { (words::NOTHING_YET) (words::SPACE) strong { (crate::traefik::apply::FILE) } (words::COMMA) (words::FOR_THESE) }
            ul {
                @for (place, (name, app)) in look.names.iter().enumerate() {
                    li {
                        (name) (words::COLON)
                        @match app {
                            Some(app) => (words::app_behind(app)),
                            None => (if place == 0 { words::ITSELF } else { words::A_SITE }),
                        }
                    }
                }
            }
            @for first in &look.first { p.notice.notice-important { (words::runs_first(first)) } }
            (post(ADMIN_TRAEFIK_USE, words::USE, html! {
                @if !look.resolvers.is_empty() {
                    div.field {
                        label.label for="traefik-resolver" { (words::CERTIFICATES) }
                        p.hint #traefik-resolver-hint { (words::CERTIFICATES_HINT) }
                        select.text-input #traefik-resolver name="resolver" aria-describedby="traefik-resolver-hint" {
                            @for name in &look.resolvers { option value=(name) selected[chosen(name)] { (name) } }
                            option value="" selected[resolver.is_none()] { (words::CERTIFICATES_OWN) }
                        }
                    }
                }
                @if look.open {
                    p { strong { (words::NO_PASSWORD) } (words::SPACE) (words::no_password(&reach.api)) (words::SPACE) a href=([PICKED, "&password=1#traefik-heading"].concat()) { (words::ADD_PASSWORD) } }
                    p.hint { (words::GO_WITHOUT) }
                }
            }))
        },
    )
}

/// A try that led nowhere.
fn went_wrong(outcome: &Outcome, reach: &Reach, has_folder: bool) -> Markup {
    if let Outcome::PutBack { why, .. } = outcome {
        return card(
            words::TRAEFIK,
            Some((words::PUT_BACK, "down")),
            html! {
                p { (words::BACK_NONE) }
                (what_was_wrong(why))
                (again(words::LOOK_AGAIN))
            },
        );
    }
    let login = *outcome == Outcome::Api(crate::traefik::api::ApiError::Password);
    connect(reach, has_folder, login, words::why(outcome).as_deref())
}

fn what_was_wrong(why: &[String]) -> Markup {
    html! {
        @if !why.is_empty() {
            p { (words::WRONG) }
            ul { @for one in words::wrong(why) { li { (one) } } }
        }
    }
}

/// What the running Traefik does with Bottleship's settings.
struct Now<'a> {
    state: Option<&'a Result<State, crate::traefik::api::ApiError>>,
    behind: Option<Option<Outcome>>,
    report: Option<&'a Report>,
    online: bool,
    can_change: bool,
    /// "Test it now" was just pressed.
    looked: bool,
}

fn in_use(now: &Now<'_>, reach: &Reach) -> Markup {
    let title = match now.state {
        Some(Ok(state)) => words::title(&state.version),
        _ => words::TRAEFIK.to_string(),
    };
    let buttons = |look: &str| {
        html! {
            @if now.looked { p.hint role="status" { (words::TESTED) } }
            @if now.can_change {
                div.host-steps-buttons {
                    form method="post" action=(ADMIN_TRAEFIK_AGAIN) { button.button type="submit" { (look) } }
                    a.button.button-secondary href=(ADMIN_TRAEFIK_STOP) { (words::STOP) }
                }
            }
        }
    };
    let connection = html! {
        @if now.can_change {
            details {
                summary { (words::CONNECTION) }
                (connection_form(reach, false, None))
            }
        }
    };
    let state = match now.state {
        None => None,
        Some(Err(error)) => {
            return card(
                &title,
                Some((words::SILENT, "down")),
                html! {
                    p { (words::api(error)) }
                    p.hint { (words::OLD_KEPT) }
                    (buttons(words::LOOK_AGAIN))
                    (connection)
                },
            );
        }
        Some(Ok(state)) => Some(state),
    };
    // What lets people in comes before everything else.
    if let Some(state) =
        state.filter(|state| !state.rivals.is_empty() || !state.believes.is_empty())
    {
        let open = !state.rivals.is_empty();
        return card(
            &title,
            Some((
                if open {
                    words::OPEN
                } else {
                    words::NOT_SAFE_NOW
                },
                "down",
            )),
            html! {
                @for rival in &state.rivals {
                    @let (what, then) = words::is_open(rival);
                    p { strong { (what) } (words::SPACE) (then) }
                }
                @if !state.believes.is_empty() {
                    p { (words::FIX_THIS) }
                    ul { @for believes in &state.believes { (believes_line(believes)) } }
                }
                @if open { p.hint { (words::ALERTED) } }
                (buttons(words::TRY_AGAIN))
            },
        );
    }
    match &now.behind {
        Some(None) => {
            return card(
                &title,
                Some((words::BUSY, "quiet")),
                html! { p { (words::UNDER_WAY) } (buttons(words::LOOK_AGAIN)) },
            );
        }
        Some(Some(outcome)) => {
            let pill = match outcome {
                Outcome::PutBack { .. } | Outcome::StillThere(_) => words::PUT_BACK,
                Outcome::Rivals(_) | Outcome::Believes(_) | Outcome::KeyShown(_) => words::NOT_SAFE,
                _ => words::NOT_SENT,
            };
            return card(
                &title,
                Some((pill, "down")),
                html! {
                    @match outcome {
                        Outcome::PutBack { why, confirmed } => {
                            p { (if *confirmed { words::BACK } else { words::BACK_UNSURE }) }
                            (what_was_wrong(why))
                        }
                        Outcome::Rivals(rivals) => ul { (rival_lines(rivals, |_| None)) },
                        Outcome::Believes(all) => ul { @for one in all { (believes_line(one)) } },
                        other => @if let Some(why) = words::why(other) { p { (why) } },
                    }
                    p.hint { (if matches!(outcome, Outcome::Api(_)) { words::OLD_KEPT } else { words::OLD_RUNS }) }
                    (buttons(words::TRY_AGAIN))
                    (connection)
                },
            );
        }
        None => {}
    }
    if state.is_some_and(|state| !state.not_taken.is_empty()) {
        return card(
            &title,
            Some((words::CHANGED, "down")),
            html! { p { (words::NOT_RUNNING) } (buttons(words::TRY_AGAIN)) (connection) },
        );
    }
    // Only tests made with Traefik in front count.
    let tested = now.report.filter(|report| {
        report
            .lines
            .iter()
            .any(|line| line.check == Check::TraefikSetup)
    });
    let addresses: BTreeSet<&str> = tested
        .iter()
        .flat_map(|report| &report.lines)
        .map(|line| line.subject.as_str())
        .filter(|subject| !subject.is_empty())
        .collect();
    card(
        &title,
        Some((words::RUNNING, "up")),
        html! {
            @match tested {
                Some(report) if report.failed() && now.online => {
                    p { (words::NOW_USED) }
                    (super::admin_edge::self_test_notice(&Ui::current(), Some(report)))
                }
                Some(_) if now.online && !addresses.is_empty() => p { (words::answered(addresses.len())) },
                _ => p { (words::NOW_USED) },
            }
            @if !now.online { p { (words::HOME_ONLY) } }
            p.hint { (words::WATCHES) }
            (buttons(words::TEST))
            (connection)
        },
    )
}

/// The Traefik side of the Proxy page as it is now.
pub(super) async fn side(
    context: &Context,
    report: Option<&Report>,
    online: bool,
    can_change: bool,
) -> Result<Markup, AuthError> {
    let traefik = &context.state.traefik;
    let reach = traefik.draft().await?;
    if !traefik.is_on().await? {
        let login = context.query.get("password").is_some();
        return Ok(if can_change {
            connect(&reach, traefik.has_folder(), login, None)
        } else {
            card(words::CONNECT, None, html! { p { (words::CONNECT_LEAD) } })
        });
    }
    let watched = match traefik.watched() {
        Some(watched) => Some(watched),
        None => traefik.watch(now()).await?,
    };
    let now = Now {
        state: watched.as_ref().map(|watched| &watched.seen),
        behind: traefik.behind(),
        report,
        online,
        can_change,
        looked: context.query.get("notice") == Some("traefik_looked"),
    };
    Ok(in_use(&now, &reach))
}

/// What was typed; an empty password is the kept one, but only for the same
/// address and name: it is never sent anywhere else.
async fn typed(
    context: &Context,
    posted: &crate::web::form::FormAnswers,
) -> Result<Reach, AuthError> {
    let kept = context.state.traefik.draft().await?;
    let api = answer(posted, "api").trim().to_string();
    let name = answer(posted, "name").trim().to_string();
    let password = match answer(posted, "password") {
        "" if name.is_empty() => String::new(),
        "" if api == kept.api && name == kept.name => kept.password,
        typed => typed.to_string(),
    };
    Ok(Reach {
        api,
        name,
        password,
        resolver: kept.resolver,
    })
}

async fn show_look(context: &Context, reach: Reach) -> Response {
    let traefik = &context.state.traefik;
    let card = match traefik.try_out(&reach).await {
        Err(error) => return server_error(error),
        Ok(Ok(look)) => found(&look, &reach),
        Ok(Err(outcome)) => went_wrong(&outcome, &reach, traefik.has_folder()),
    };
    super::admin_caddy::with_traefik(context, card).await
}

/// `POST /admin/caddy/traefik/look`: what is there. Changes nothing.
pub async fn look(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    match typed(&context, &answers).await {
        Err(error) => server_error(error),
        Ok(reach) => show_look(&context, reach).await,
    }
}

/// `POST /admin/caddy/traefik/again`: the same look once more, or, with
/// Traefik in use, everything sent and tested again.
pub async fn again_now(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    let traefik = &context.state.traefik;
    match traefik.is_on().await {
        Err(error) => return server_error(error),
        Ok(false) => {
            return match traefik.draft().await {
                Err(error) => server_error(error),
                Ok(reach) => show_look(&context, reach).await,
            };
        }
        Ok(true) => {}
    }
    if let Err(error) = traefik.send_again(now()).await {
        return server_error(error);
    }
    if let Err(error) = traefik.watch(now()).await {
        return server_error(error);
    }
    if let Err(error) = test(&context.state).await {
        return server_error(error);
    }
    redirect("/admin/caddy?notice=traefik_looked")
}

/// The self-tests of the proxy in use.
pub(super) async fn test(state: &AppState) -> Result<(), AuthError> {
    if state.traefik.is_on().await? {
        state
            .caddy
            .run_self_tests_with(&state.traefik, now())
            .await?;
    } else {
        state.caddy.run_self_tests(now()).await?;
    }
    Ok(())
}

/// `POST /admin/caddy/traefik/use`: writes the file, and keeps it only when
/// Traefik runs it.
pub async fn use_it(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let traefik = &context.state.traefik;
    let mut reach = match traefik.draft().await {
        Err(error) => return server_error(error),
        Ok(reach) => reach,
    };
    reach.resolver = Some(answer(&answers, "resolver").to_string()).filter(|name| !name.is_empty());
    match traefik.put(&who, reach.clone(), context.from, now()).await {
        Err(error) => server_error(error),
        Ok(Outcome::Taken(_)) => {
            if let Err(error) = traefik.watch(now()).await {
                return server_error(error);
            }
            // Without making the admin wait, as after a send to Caddy.
            let state = context.state.clone();
            tokio::spawn(async move {
                if let Err(error) = test(&state).await {
                    crate::web::log_problem(&error);
                }
            });
            redirect("/admin/caddy?notice=traefik_used")
        }
        // The lists are the look's: it says all there is to put right.
        Ok(Outcome::Rivals(_) | Outcome::Believes(_)) => show_look(&context, reach).await,
        Ok(outcome) => {
            let card = went_wrong(&outcome, &reach, traefik.has_folder());
            super::admin_caddy::with_traefik(&context, card).await
        }
    }
}

/// `POST /admin/caddy/new-key` while Traefik is the proxy: only Traefik gets
/// the new key. `None`: Caddy is.
pub(super) async fn new_key(who: &TwoStepAdminSession, context: &Context) -> Option<Response> {
    let traefik = &context.state.traefik;
    Some(match traefik.make_new_key(who, context.from, now()).await {
        Err(error) => server_error(error),
        Ok(None) => return None,
        Ok(Some(Outcome::Taken(_))) => redirect("/admin/caddy?notice=new_key_traefik"),
        Ok(Some(outcome)) => {
            let card = in_use(
                &Now {
                    state: None,
                    behind: Some(Some(outcome)),
                    report: None,
                    online: true,
                    can_change: true,
                    looked: false,
                },
                &match traefik.draft().await {
                    Err(error) => return Some(server_error(error)),
                    Ok(reach) => reach,
                },
            );
            super::admin_caddy::with_traefik(context, card).await
        }
    })
}

fn stop_page(without: &Without, online: bool, problem: Option<&str>) -> Response {
    let ui = Ui::current();
    let open = without.open();
    let blind = without.rivals.is_none();
    let main = html! {
        h1 { (words::STOP_TITLE) }
        section.card.part.host-steps.proxy-traefik aria-label=(words::STOP_TITLE) {
            p { (words::STOP_LEAD) }
            @if online { p.notice.notice-important { (words::STOP_ONLINE) } }
            @if blind { p { strong { (words::STOP_BLIND) } } }
            @if !open.is_empty() && !blind {
                p { strong { (words::STOP_OPEN) } }
                ul {
                    @for (address, name) in &without.apps {
                        @for rival in without.opened_by(address) {
                            li {
                                strong { (address) } (words::SPACE)
                                @if rival.name == "*" { "(" (name) ")" (words::takes_all(&rival.router)) }
                                @else { (words::takes_over(name, &rival.router)) }
                            }
                        }
                    }
                }
            }
            p { (if open.is_empty() { words::STOP_SHUT_ALL } else { words::STOP_SHUT }) }
            ul {
                li { (without.domain) (words::COLON) (words::STOP_ITSELF) }
                @for site in &without.sites { li { (site) } }
                @for (address, name) in &without.apps {
                    @if blind || without.opened_by(address).is_empty() { li { (address) (words::COLON) (name) } }
                }
            }
            form method="post" action=(ADMIN_TRAEFIK_STOP) {
                @if !open.is_empty() {
                    div.choice {
                        input type="checkbox" #traefik-agree name="agree" value="1" autocomplete="off"
                            aria-invalid=[problem.map(|_| "true")] aria-describedby=[problem.map(|_| "traefik-agree-problem")];
                        label for="traefik-agree" { (if blind { words::STOP_AGREE_ALL.to_string() } else { words::agree(&open) }) }
                    }
                    @if let Some(problem) = problem { p.field-problem #traefik-agree-problem role="alert" { (problem) } }
                    // Agreed to these: others found by then are asked again.
                    @for name in &open { input type="hidden" name="open" value=(name); }
                }
                div.field {
                    label.label for="traefik-own-password" { (words::YOUR_PASSWORD) }
                    input.text-input #traefik-own-password type="password" name=(FIELD) maxlength="1000" autocomplete="current-password";
                }
                div.host-steps-buttons {
                    button.button.button-danger type="submit" { (words::STOP) }
                    a.button.button-secondary href=(ADMIN_CADDY) { (words::KEEP) }
                }
            }
        }
    };
    page(&ui, Text::CaddyTitle, problem.is_some(), main)
}

/// `GET /admin/caddy/traefik/stop`: what stopping does, before it is asked.
pub async fn stop(who: TwoStepAdminSession, context: Context) -> Response {
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    ask_to_stop(&context, None).await
}

async fn ask_to_stop(context: &Context, problem: Option<&str>) -> Response {
    let state = &context.state;
    let online = match (state.traefik.is_on().await, state.auth.exposure().await) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(false), _) => return redirect(ADMIN_CADDY),
        (Ok(true), Ok(exposure)) => exposure == Exposure::Online,
    };
    match context.state.traefik.without().await {
        Err(error) => server_error(error),
        Ok(None) => redirect(ADMIN_CADDY),
        Ok(Some(without)) => stop_page(&without, online, problem),
    }
}

/// `POST /admin/caddy/traefik/stop`, with the password every time: this can
/// open apps to anyone.
pub async fn stop_now(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    // Before the password: a tick that is missing is no reason to ask it.
    let open = match posted.context.state.traefik.without().await {
        Err(error) => return server_error(error),
        Ok(without) => without.map(|without| without.open()).unwrap_or_default(),
    };
    let agreed: Vec<&str> = posted.answers.all("open").collect();
    let all_agreed = answer(&posted.answers, "agree") == "1"
        && open.iter().all(|name| agreed.contains(&name.as_str()));
    if !open.is_empty() && !all_agreed {
        return ask_to_stop(&posted.context, Some(words::STOP_NEEDS_TICK)).await;
    }
    let context = match password_now(posted, ADMIN_TRAEFIK_STOP).await {
        Err(asked) => return asked,
        Ok(posted) => posted.context,
    };
    let state = &context.state;
    let online = match state.auth.exposure().await {
        Err(error) => return server_error(error),
        Ok(exposure) => exposure == Exposure::Online,
    };
    // First: online, Bottleship answers only through its proxy.
    if online
        && let Err(error) = state
            .auth
            .go_home_network_only(&who, context.from, now())
            .await
    {
        return server_error(error);
    }
    let (kind, text, done) = match state.traefik.take_away(&who, context.from, now()).await {
        Err(error) => return server_error(error),
        Ok(Removal::Removed { confirmed: true }) => {
            (NoticeKind::Done, words::STOPPED.to_string(), true)
        }
        Ok(Removal::Removed { confirmed: false }) => {
            (NoticeKind::Important, words::STOPPED_UNSURE.into(), true)
        }
        Ok(Removal::NoFolder) => (NoticeKind::Important, words::NO_FOLDER.into(), false),
        Ok(Removal::CouldNotRead(why) | Removal::CouldNotWrite(why)) => {
            (NoticeKind::Important, words::could_not_write(&why), false)
        }
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::CaddyTitle)) }
        @if kind == NoticeKind::Done { p.notice.notice-done role="status" { (text) } }
        @else { p.notice.notice-important role="status" { (text) } }
        @if online { (notice_and(&ui, NoticeKind::Important, Text::CaddyNowHome, html! {})) }
        @else if done { p { (words::STOPPED_HOME) } }
        p { a href=(ADMIN_CADDY) { (words::TO_PROXY) } }
    };
    page(&ui, Text::CaddyTitle, false, main)
}
