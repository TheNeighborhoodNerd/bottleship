//! The Apps page (roadmap step 12): apps behind Bottleship's sign-in.
//!
//! Admins add an app by its address and say who may open it, the same way
//! as websites. Bottleship either writes the app's whole Caddy block (when the
//! admin says where the app runs), or, for an app already in the owner's
//! Caddyfile, asks for one line inside that block: `import bottleship_gate`
//! (apps already in the Caddyfile change only when the admin asks).
//!
//! Also `/gate/continue`, where a visitor lands after signing in on the way
//! back to their app.

use std::time::Duration;

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::apps::{App, AppForm, AppId, AppRefused, Apps, MAX_NAME_CHARS, check};
use crate::auth::{AdminSession, AuthError, Session, TwoStepAdminSession};
use crate::sites::AddressRefused;
use crate::web::AppState;
use crate::web::form::{FormAnswers, percent_encode};
use crate::web::pages::admin_dashboards::{
    access_from, access_select, access_word, group_boxes, groups_of,
};
use crate::web::pages::admin_subdomains::{
    Kind, address_hint, cloudflare_box, cloudflare_on, full_address, new_heading, publish_if_asked,
    steps_left,
};
use crate::web::pages::common::{
    ADMIN_APP, ADMIN_APP_ADD, ADMIN_APP_DELETE, ADMIN_APP_ICON, ADMIN_SUBDOMAINS, SIGN_IN, answer,
    button_with_value, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, hidden_field, notice, page, problem_list,
    screen_reader_context, submit_button, text_field, text_field_hinted,
};
use crate::web::{Context, Posted, now};

/// Who may open an app, narrowest first. Where a new app starts: admins.
const APP_ACCESS: [(&str, Text); 6] = [
    ("admins", Text::AccessAdminsChoice),
    ("super_users", Text::AccessSuperUsersChoice),
    ("power_users", Text::AccessPowerUsersChoice),
    ("signed_in", Text::AccessSignedInChoice),
    ("groups", Text::AccessGroupsChoice),
    ("everyone", Text::AccessEveryoneChoice),
];

/// `GET /admin/pages/subdomains/new?kind=app`: the form to add an app
/// running on the server. It can be filled in from the Proxy page's list
/// (`&name=&address=&upstream=`).
pub async fn new_form(who: AdminSession, context: Context) -> Response {
    let start = AppForm {
        name: context.query.get("name").unwrap_or("").to_string(),
        address: context.query.get("address").unwrap_or("").to_string(),
        upstream: context.query.get("upstream").unwrap_or("").to_string(),
        access: Access::Admins,
        home_only: false,
        api_key: crate::apps::ApiKeyChange::Keep,
        key_in_address: false,
        home_screen_icons: true,
    };
    render_new(&who, &context, &start, &[]).await
}

/// `POST /admin/pages/subdomains/app/add`: adds an app.
pub async fn add(two_step: TwoStepAdminSession, posted: Posted) -> Response {
    let who = two_step.as_admin();
    let Posted { context, answers } = posted;
    let domain = match context.state.caddy.gate_settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings.domain,
    };
    let mut typed = form_from(&answers);
    typed.address = full_address(&typed.address, domain.as_deref());
    let checked = match check(&typed, domain.as_deref()) {
        Ok(checked) => checked,
        Err(refused) => {
            let problems = problems(&refused);
            return render_new(&who, &context, &typed, &problems).await;
        }
    };
    if crate::fetch::upstream_reaches_protected(&checked.upstream).await {
        let problems = problems(&[AppRefused::UpstreamProtected]);
        return render_new(&who, &context, &typed, &problems).await;
    }
    if needs_open_confirm(&checked, &answers) {
        let back = [crate::web::pages::common::ADMIN_SUBDOMAIN_NEW, "?kind=app"].concat();
        return confirm_open(&checked, &answers, ADMIN_APP_ADD, &back);
    }
    let address = checked.address.clone();
    match context
        .apps()
        .add(&two_step, checked, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Some(id)) => {
            let ticked = answer(&answers, "cloudflare") == "1";
            if let Err(error) = publish_if_asked(&context, &two_step, ticked, &address).await {
                return server_error(error);
            }
            // Its icon, so the menu doesn't show a letter (#673). Looked for
            // behind the page: saving never waits for it.
            give_icon_later(&who, &context, id);
            redirect(&format!("{}?id={}&notice=added", ADMIN_APP, id.get()))
        }
        Ok(None) => {
            let problems = problems(&[taken_or_main(&context, &address).await]);
            render_new(&who, &context, &typed, &problems).await
        }
    }
}

/// How long one search for an icon may take.
pub(super) const ICON_WAIT: Duration = Duration::from_secs(10);

/// Starts the search for a new app's icon and returns at once. A miss leaves
/// the letter, and "Get its icon" on the app's page says why.
fn give_icon_later(who: &AdminSession, context: &Context, id: AppId) {
    // The site being changed is known to this request only, so its apps are
    // taken before the task starts.
    let (who, state, apps) = (who.clone(), context.state.clone(), context.apps());
    tokio::spawn(async move {
        if let Err(error) = give_icon(&who, &state, &apps, id).await {
            crate::web::log_problem(&error);
        }
    });
}

/// Looks for an icon for an app of this name at these addresses. The error
/// says why there is none, as a page's `icon=` says it.
pub(super) async fn find_icon(
    who: &AdminSession,
    state: &AppState,
    name: &str,
    addresses: &[String],
) -> Result<Result<String, &'static str>, AuthError> {
    if !state.auth.icon_downloads_on().await? {
        return Ok(Err("off"));
    }
    let names = crate::icons::names_for("", name);
    let finding = state.icons.find(who, &names, addresses, true, now());
    Ok(match tokio::time::timeout(ICON_WAIT, finding).await {
        Ok(found) => found?.ok_or("none"),
        Err(_) => Err("none"),
    })
}

/// Gives an app with no icon one, if one can be had. Says how that went.
async fn give_icon(
    who: &AdminSession,
    state: &AppState,
    apps: &Apps,
    id: AppId,
) -> Result<&'static str, AuthError> {
    let Some(app) = apps.get(id).await? else {
        return Ok("gone");
    };
    if apps.has_icon(id).await? {
        return Ok("added");
    }
    // Where it runs first: its own address may ask visitors to sign in.
    let public = ["https://", app.address.as_str()].concat();
    let addresses = [app.upstream.clone(), public];
    Ok(match find_icon(who, state, &app.name, &addresses).await? {
        Ok(word) => {
            apps.give_icon(who, id, word).await?;
            "added"
        }
        Err(why) => why,
    })
}

/// `POST /admin/pages/subdomains/app/icon`: tries again to get an app's icon.
pub async fn get_icon(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = id_from(answer(&answers, "id")) else {
        return gone();
    };
    match give_icon(&who, &context.state, &context.apps(), id).await {
        Err(error) => server_error(error),
        Ok(outcome) => redirect(&format!("{}?id={}&icon={outcome}", ADMIN_APP, id.get())),
    }
}

/// `GET /admin/pages/subdomains/app?id=`: one app's settings.
pub async fn edit(who: AdminSession, context: Context) -> Response {
    let Some(id) = id_from(context.query.get("id").unwrap_or("")) else {
        return gone();
    };
    let app = match context.apps().get(id).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(app)) => app,
    };
    let form = AppForm {
        name: app.name.clone(),
        address: app.address.clone(),
        upstream: app.upstream.clone(),
        access: app.access.clone(),
        home_only: app.home_only,
        api_key: crate::apps::ApiKeyChange::Keep,
        key_in_address: app.key_in_address,
        home_screen_icons: app.home_screen_icons,
    };
    let added = context.query.get("notice") == Some("added");
    render_edit(&who, &context, id, &form, &[], added).await
}

/// `POST /admin/pages/subdomains/app`: saves one app.
pub async fn save(two_step: TwoStepAdminSession, posted: Posted) -> Response {
    let who = two_step.as_admin();
    let Posted { context, answers } = posted;
    let Some(id) = id_from(answer(&answers, "id")) else {
        return gone();
    };
    let domain = match context.state.caddy.gate_settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings.domain,
    };
    let mut typed = form_from(&answers);
    typed.address = full_address(&typed.address, domain.as_deref());
    let checked = match check(&typed, domain.as_deref()) {
        Ok(checked) => checked,
        Err(refused) => {
            return render_edit(&who, &context, id, &typed, &problems(&refused), false).await;
        }
    };
    if crate::fetch::upstream_reaches_protected(&checked.upstream).await {
        let problems = problems(&[AppRefused::UpstreamProtected]);
        return render_edit(&who, &context, id, &typed, &problems, false).await;
    }
    // Ask only when the app is newly opened to everyone, not on every save
    // of an app that already is.
    let already_open = match context.apps().get(id).await {
        Err(error) => return server_error(error),
        Ok(app) => app.is_some_and(|app| app.access == Access::Everyone),
    };
    if !already_open && needs_open_confirm(&checked, &answers) {
        let back = format!("{}?id={}", ADMIN_APP, id.get());
        return confirm_open(&checked, &answers, ADMIN_APP, &back);
    }
    let address = checked.address.clone();
    match context
        .apps()
        .change(&two_step, id, checked, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect("/admin/pages/subdomains?notice=app_saved"),
        Ok(false) => {
            let why = taken_or_main(&context, &address).await;
            render_edit(&who, &context, id, &typed, &problems(&[why]), false).await
        }
    }
}

/// What deleting an entry does, in the order the owner meets it: the
/// address shuts, Caddy is told, the app keeps running, what hangs on the
/// entry goes, and it is logged. Used by the question for one entry and for
/// several.
pub fn what_happens(ui: &Ui) -> Markup {
    html! {
        section.notice.notice-important aria-labelledby="what-happens" {
            h2 #what-happens { (ui.t(Text::DeleteWhatHeading)) }
            ul {
                li { (ui.t(Text::DeleteWhatShut)) }
                li { (ui.t_with(Text::DeleteWhatSend, crate::caddy::GATE_IMPORT_LINE)) }
                li { (ui.t(Text::DeleteWhatRunning)) }
                li { (ui.t(Text::DeleteWhatPlaces)) }
                li { (ui.t(Text::DeleteWhatLog)) }
            }
        }
    }
}

/// `GET /admin/pages/subdomains/app/delete?id=`: asks first. An admin who
/// signed in without two-factor is told so here and gets no button, since
/// the answer to it needs two-factor (a button that cannot work only ended
/// in a bare refusal).
pub async fn confirm_delete(_who: AdminSession, context: Context) -> Response {
    let Some(id) = id_from(context.query.get("id").unwrap_or("")) else {
        return gone();
    };
    let app = match context.apps().get(id).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(app)) => app,
    };
    let ui = Ui::current();
    let can_change = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    let main = html! {
        h1 { (ui.t(Text::DeleteAppTitle)) }
        p { strong { (app.name) } }
        p { code { (app.address) } }
        (what_happens(&ui))
        @if can_change {
            (button_with_value(&ui, ADMIN_APP_DELETE, "id", &id.get().to_string(), Text::ConfirmDeleteAppButton, Some((Text::AppNamed, &app.name))))
        } @else {
            (crate::web::ui::two_factor_gate(&ui, Text::AppsNeedTwoStep))
        }
        p { a href=(format!("{}?id={}", ADMIN_APP, id.get())) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::DeleteAppTitle, false, main)
}

/// `POST /admin/pages/subdomains/app/delete`.
pub async fn delete(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = id_from(answer(&answers, "id")) else {
        return gone();
    };
    match context.apps().delete(&who, id, context.from, now()).await {
        Err(error) => server_error(error),
        Ok(true) => redirect("/admin/pages/subdomains?notice=app_deleted"),
        Ok(false) => gone(),
    }
}

/// `GET /gate/continue?to=`: where the gate sends a visitor with no pass
/// for an app, through Bottleship's sign-in if need be. If their Bottleship login may
/// open the app, they go back with a one-time ticket, which the app's
/// address swaps for the app's own pass (see [`crate::web::gate`]); if not,
/// they are told why here (sending them back would only bring them here
/// again).
pub async fn gate_continue(
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    context: Context,
    headers: axum::http::HeaderMap,
) -> Response {
    // nginx can't web-encode the way back, so its settings send it as
    // written (`?to=https://tv.example.com/a?b=1&c=2`): anything after
    // `to=` that starts with https:// is taken whole. Bottleship's own links
    // send it encoded.
    let raw = raw.unwrap_or_default();
    let to = match raw.strip_prefix("to=") {
        Some(whole) if whole.starts_with("https://") => whole,
        _ => context.query.get("to").unwrap_or(""),
    };
    // The mark of this browser's value, from the app's address (see
    // `crate::web::bind`); kept through signing in.
    let mark_text = context.query.get(crate::web::bind::MARK).unwrap_or("");
    let mark = crate::web::bind::read_mark(mark_text);
    let (Some(session), Some(token)) = (context.session.as_ref(), context.token.as_ref()) else {
        let mark_part = match mark {
            Some(_) => format!("{}={mark_text}&", crate::web::bind::MARK),
            None => String::new(),
        };
        let here = format!(
            "{}?{mark_part}to={}",
            crate::web::gate::GATE_CONTINUE_PATH,
            percent_encode(to)
        );
        return redirect(&format!("{}?next={}", SIGN_IN, percent_encode(&here)));
    };
    // Only a real visit (a link followed, a redirect), never a script on
    // another site asking quietly in the background for a ticket.
    if headers
        .get("sec-fetch-mode")
        .and_then(|mode| mode.to_str().ok())
        .is_some_and(|mode| mode != "navigate")
    {
        return redirect("/");
    }
    // The app on whichever site has its address, as the gate found it:
    // `/gate/continue` isn't one site's page (#181).
    let Some((host, _)) = crate::web::gate::continue_parts(to) else {
        return redirect("/");
    };
    let apps: Vec<_> = match context.state.apps().at_address(host).await {
        Err(error) => return server_error(error),
        Ok(app) => app.into_iter().collect(),
    };
    let Some((app, path)) = crate::web::gate::continue_target(to, &apps) else {
        return redirect("/");
    };
    let viewer = match context.sites().viewer_for(Some(session)).await {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let ui = Ui::current();
    match crate::web::gate::decide(app, &viewer, None, context.at_home, false) {
        crate::web::gate::Decision::LetIn(_) => {}
        crate::web::gate::Decision::Refuse(refusal) => {
            let main = html! {
                h1 { (ui.t(Text::GateRefusedTitle)) }
                p { (refusal.message()) }
                p { a href="/" { (ui.t(Text::GateRefusedBack)) } }
            };
            let mut response = page(&ui, Text::GateRefusedTitle, false, main);
            *response.status_mut() = axum::http::StatusCode::FORBIDDEN;
            return response;
        }
        // Signed in, so never asked to sign in; nothing to do but go home.
        crate::web::gate::Decision::SignIn => return redirect("/"),
    }
    let target = match mark {
        // No mark (the gate's own way here, or an old link): first to the
        // app's address, which gives this browser its value and comes back
        // with the mark. A ticket without one would work in any browser it
        // was sent to.
        None => format!(
            "https://{}{}?begin=1&to={}",
            app.address,
            crate::web::gate::PASS_PATH,
            percent_encode(&path)
        ),
        Some(mark) => {
            let ticket = match context
                .apps()
                .issue_ticket(
                    app.id,
                    crate::auth::session_fingerprint(token.as_str()),
                    path,
                    mark,
                    now(),
                )
                .await
            {
                Err(error) => return server_error(error),
                Ok(ticket) => ticket,
            };
            format!(
                "https://{}{}?ticket={ticket}",
                app.address,
                crate::web::gate::PASS_PATH
            )
        }
    };
    // Not a redirect: browsers apply Bottleship's `form-action 'self'` rule to
    // every redirect after the sign-in form, so a redirect to the app's
    // address would be silently blocked (found in Chromium and Firefox,
    // 2026-11-13). A page that moves on by itself is a new navigation,
    // which that rule doesn't cover; the link is there if it doesn't.
    let main = html! {
        h1 { (ui.t(Text::GateContinueTitle)) }
        p { a href=(target) { (ui.t(Text::GateContinueLink)) } }
    };
    let mut response = page(&ui, Text::GateContinueTitle, false, main);
    if let Ok(value) = axum::http::HeaderValue::from_str(&format!("0;url={target}")) {
        response
            .headers_mut()
            .insert(axum::http::HeaderName::from_static("refresh"), value);
    }
    // The ticket is in the page: never kept by the browser or passed on.
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response.headers_mut().insert(
        axum::http::header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    response
}

// ----- drawing ------------------------------------------------------------------

fn form_from(answers: &FormAnswers) -> AppForm {
    let word = answer(answers, "access");
    AppForm {
        name: answer(answers, "name").to_string(),
        address: answer(answers, "address").to_string(),
        upstream: answer(answers, "upstream").to_string(),
        access: access_from(word, answers),
        home_only: answer(answers, "home_only") == "1",
        api_key: if answer(answers, "forget_api_key") == "1" {
            crate::apps::ApiKeyChange::Forget
        } else {
            crate::apps::ApiKeyChange::Set(answer(answers, "api_key").to_string())
        },
        key_in_address: answer(answers, "key_in_address") == "1",
        home_screen_icons: answer(answers, "home_screen_icons") == "1",
    }
}

/// Why an address was refused: it is a site's main address (say so, with what to
/// do), or something else already has it.
async fn taken_or_main(context: &Context, address: &str) -> AppRefused {
    match context.apps().main_address_of(address).await {
        Ok(Some(_)) => AppRefused::AddressIsMain,
        _ => AppRefused::AddressTaken,
    }
}

fn problems(refused: &[AppRefused]) -> Vec<Problem> {
    refused
        .iter()
        .map(|refused| match refused {
            AppRefused::NameMissing => Problem {
                field: "name",
                text: Text::AppNameMissing,
            },
            AppRefused::NameTooLong => Problem {
                field: "name",
                text: Text::AppNameTooLong {
                    max: MAX_NAME_CHARS,
                },
            },
            AppRefused::Address(AddressRefused::Empty) => Problem {
                field: "address",
                text: Text::CaddyDomainMissing,
            },
            AppRefused::Address(AddressRefused::NeedsDot) => Problem {
                field: "address",
                text: Text::CaddyDomainNeedsDot,
            },
            AppRefused::Address(AddressRefused::OnlyNumbers) => Problem {
                field: "address",
                text: Text::CaddyDomainNumbers,
            },
            AppRefused::Address(_) => Problem {
                field: "address",
                text: Text::CaddyDomainBadCharacters,
            },
            AppRefused::AddressTaken => Problem {
                field: "address",
                text: Text::AppAddressTaken,
            },
            AppRefused::AddressIsMain => Problem {
                field: "address",
                text: Text::AppAddressIsMain,
            },
            AppRefused::UpstreamNotPlain => Problem {
                field: "upstream",
                text: Text::AppUpstreamNotPlain,
            },
            AppRefused::UpstreamProtected => Problem {
                field: "upstream",
                text: Text::AppUpstreamProtected,
            },
            AppRefused::ApiKeyOdd => Problem {
                field: "api_key",
                text: Text::AppApiKeyOdd,
            },
        })
        .collect()
}

fn id_from(text: &str) -> Option<AppId> {
    text.parse::<i64>().ok().map(AppId::new)
}

/// The rule (2026-11-13): pages may be public, apps should be behind the
/// gate. An app open to everyone is allowed, after a warning (like a public
/// dashboard): only the app's own login protects it then.
fn needs_open_confirm(form: &AppForm, answers: &FormAnswers) -> bool {
    form.access == Access::Everyone && answer(answers, "open_ok") != "1"
}

/// The warning before an app is opened to everyone. Sends the same form
/// again, with `open_ok`, if the admin goes ahead.
fn confirm_open(form: &AppForm, answers: &FormAnswers, action: &str, cancel: &str) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::OpenAppTitle)) }
        p { strong { (form.name) } }
        p { code { (form.address) } }
        (notice(&ui, NoticeKind::Important, Text::OpenAppBody))
        form method="post" action=(action) {
            @for (name, value) in answers.pairs().filter(|(name, _)| *name != "open_ok") {
                input type="hidden" name=(name) value=(value);
            }
            (hidden_field("open_ok", "1"))
            (submit_button(&ui, Text::ConfirmOpenAppButton))
        }
        p { a href=(cancel) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::OpenAppTitle, false, main)
}

fn gone() -> Response {
    redirect(&[ADMIN_SUBDOMAINS, "?notice=app_gone"].concat())
}

/// The fields shared by adding and editing. `domain` is Bottleship's own,
/// for the address hint.
fn fields(
    ui: &Ui,
    form: &AppForm,
    problems: &[Problem],
    groups: &[crate::auth::GroupInfo],
    saved_key: bool,
    domain: Option<&str>,
) -> Markup {
    let hint = address_hint(ui, domain);
    html! {
        (text_field(ui, &TextField {
            name: "name",
            label: Text::AppNameLabel,
            hint: Some(Text::AppNameHint),
            value: &form.name,
            problem: problem_for(problems, "name"),
            autocomplete: "off",
            input: InputKind::Text,
        }))
        (text_field_hinted(ui, &TextField {
            name: "address",
            label: Text::AppAddressLabel,
            hint: None,
            value: &form.address,
            problem: problem_for(problems, "address"),
            autocomplete: "off",
            input: InputKind::Code,
        }, Some(hint)))
        (text_field(ui, &TextField {
            name: "upstream",
            label: Text::AppUpstreamLabel,
            hint: Some(Text::AppUpstreamHint),
            value: &form.upstream,
            problem: problem_for(problems, "upstream"),
            autocomplete: "off",
            input: InputKind::Code,
        }))
        div.field {
            (access_select(ui, "access", None, html! { (ui.t(Text::AppAccessLabel)) }, &APP_ACCESS, access_word(&form.access)))
        }
        (group_boxes("app", None, html! { (ui.t(Text::AppGroupsLegend)) }, groups, &groups_of(&form.access)))
        div.choice {
            input type="checkbox" id="home_only" name="home_only" value="1" checked[form.home_only];
            label for="home_only" { (ui.t(Text::AppHomeOnlyLabel)) }
        }
        div.choice {
            input type="checkbox" id="home_screen_icons" name="home_screen_icons" value="1" aria-describedby="home_screen_icons-hint" checked[form.home_screen_icons];
            label for="home_screen_icons" { (ui.t(Text::AppHomeScreenIconsLabel)) }
        }
        p.hint id="home_screen_icons-hint" { (ui.t(Text::AppHomeScreenIconsHint)) }
        // Never shown back: a key typed here is kept only as a fingerprint.
        (text_field(ui, &TextField {
            name: "api_key",
            label: Text::AppApiKeyLabel,
            hint: Some(if saved_key { Text::AppApiKeySavedHint } else { Text::AppApiKeyHint }),
            value: "",
            problem: problem_for(problems, "api_key"),
            autocomplete: "off",
            input: InputKind::secret(saved_key),
        }))
        div.choice {
            input type="checkbox" id="key_in_address" name="key_in_address" value="1" aria-describedby="key_in_address-hint" checked[form.key_in_address];
            label for="key_in_address" { (ui.t(Text::AppKeyInAddressLabel)) }
        }
        p.hint id="key_in_address-hint" { (ui.t(Text::AppKeyInAddressHint)) }
        @if saved_key {
            div.choice {
                input type="checkbox" id="forget_api_key" name="forget_api_key" value="1";
                label for="forget_api_key" { (ui.t(Text::AppApiKeyForget)) }
            }
        }
    }
}

/// What Caddy needs for this app, in words, from the owner's Caddyfile.
pub(crate) fn caddy_status(ui: &Ui, app: &App, reading: Option<&crate::caddy::Reading>) -> Markup {
    html! {
        @match caddy_problem(app, reading) {
            Some((_, full)) => strong { (ui.t(full)) },
            None if app.caddy_block_by_bottleship() => (ui.t(Text::AppCaddyByBottleship)),
            None => (ui.t(Text::AppCaddyOwnerGated)),
        }
    }
}

/// What is wrong with the app's block in Caddy, if anything: in a word or
/// two for a table row, and in full.
pub(crate) fn caddy_problem(
    app: &App,
    reading: Option<&crate::caddy::Reading>,
) -> Option<(Text, Text)> {
    // Traefik gets every app from Bottleship; the Caddyfile isn't in use.
    if Ui::current().traefik {
        return (!app.caddy_block_by_bottleship())
            .then_some((Text::AppCaddyNowhereShort, Text::AppCaddyNowhere));
    }
    let owners = reading.and_then(|reading| reading.site_at(&app.address));
    match (app.caddy_block_by_bottleship(), owners) {
        (true, None) => None,
        (true, Some(_)) => Some((Text::AppCaddyClashShort, Text::AppCaddyClash)),
        (false, Some(site)) if site.gated => None,
        (false, Some(_)) => Some((Text::AppNotProtectedShort, Text::AppCaddyOwnerNeedsLine)),
        (false, None) => Some((Text::AppCaddyNowhereShort, Text::AppCaddyNowhere)),
    }
}

/// Whether the gate shuts this entry's address the moment the entry goes:
/// its block in Caddy has the gate line (Bottleship wrote it, or the owner's
/// own block has the line). An entry with no block in Caddy, or none with the
/// line, changes nothing for visitors when it goes. When Caddy can't be read
/// the answer is yes, the safer thing to tell the owner.
pub(crate) async fn shut_at_once(context: &Context, entry_id: i64) -> bool {
    let Ok(all) = context.apps().every_site().await else {
        return true;
    };
    let Some(app) = all.iter().find(|app| app.id.get() == entry_id) else {
        return true;
    };
    let reading = context.state.caddy.look().await.caddyfile.ok();
    caddy_problem(app, reading.as_ref()).is_none()
}

/// Says so when this admin signed in without two-factor: adding, changing
/// and deleting apps needs it, like the Caddy page.
fn needs_two_step(ui: &Ui, context: &Context) -> Markup {
    let can_change = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    html! {
        @if !can_change {
            (crate::web::ui::two_factor_gate(ui, Text::AppsNeedTwoStep))
        }
    }
}

async fn render_new(
    who: &AdminSession,
    context: &Context,
    form: &AppForm,
    problems: &[Problem],
) -> Response {
    let ui = Ui::current();
    let state = &context.state;
    let groups = match state.auth.groups(who).await {
        Ok(groups) => groups,
        Err(error) => return server_error(error),
    };
    let (domain, cloudflare) = match (
        super::admin_subdomains::domain(context).await,
        cloudflare_on(context).await,
    ) {
        (Ok(domain), Ok(on)) => (domain, on),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let owner = match &context.session {
        Some(session) => super::common::is_owner(context, session.account_id()).await,
        None => false,
    };
    let main = html! {
        (problem_list(&ui, problems))
        (new_heading(&ui, Kind::App))
        p { (ui.t(Text::AppsIntro)) }
        (notice(&ui, NoticeKind::Important, Text::CaddyLoginGateFailsClosed))
        (needs_two_step(&ui, context))
        form method="post" action=(ADMIN_APP_ADD) novalidate {
            (fields(&ui, form, problems, &groups, false, domain.as_deref()))
            (cloudflare_box(&ui, context, cloudflare, owner))
            (submit_button(&ui, Text::AddAppButton))
        }
    };
    page(&ui, Text::AddSiteHeading, !problems.is_empty(), main)
}

async fn render_edit(
    who: &AdminSession,
    context: &Context,
    id: AppId,
    form: &AppForm,
    problems: &[Problem],
    added: bool,
) -> Response {
    let ui = Ui::current();
    let groups = match context.state.auth.groups(who).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let saved_key = match context.apps().get(id).await {
        Err(error) => return server_error(error),
        Ok(app) => app.is_some_and(|app| app.api_key_hash.is_some()),
    };
    let domain = match super::admin_subdomains::domain(context).await {
        Err(error) => return server_error(error),
        Ok(domain) => domain,
    };
    let has_icon = match context.apps().has_icon(id).await {
        Err(error) => return server_error(error),
        Ok(has) => has,
    };
    // Just added and still without one, with downloads on: it is being looked for.
    let looking = added
        && !has_icon
        && match context.state.auth.icon_downloads_on().await {
            Err(error) => return server_error(error),
            Ok(on) => on,
        };
    let tried = match context.query.get("icon") {
        Some("added") => Some((NoticeKind::Done, Text::AppIconAddedNotice)),
        Some("off") => Some((NoticeKind::Important, Text::AppIconDownloadsOff)),
        Some("none") => Some((NoticeKind::Important, Text::AppIconNotFound)),
        _ => None,
    };
    let steps = if added {
        match steps_left(context, &form.address, Kind::App).await {
            Err(error) => return server_error(error),
            Ok(steps) => Some(steps),
        }
    } else {
        None
    };
    let main = html! {
        (problem_list(&ui, problems))
        p { a href=(ADMIN_SUBDOMAINS) { (ui.t(Text::BackToSubdomains)) } }
        h1 { (ui.t(Text::EditAppTitle)) }
        (super::admin_subdomains::pages_tabs(&ui, ""))
        @if added {
            (notice(&ui, NoticeKind::Done, Text::AppAddedNotice))
        }
        @if let Some((kind, text)) = tried {
            (notice(&ui, kind, text))
        }
        @if let Some(steps) = steps {
            (steps)
        }
        @if !has_icon {
            p { (ui.t(if looking { Text::AppIconLooking } else { Text::AppNoIcon })) }
            (button_with_value(&ui, ADMIN_APP_ICON, "id", &id.get().to_string(), Text::AppGetIconButton, Some((Text::ForName, &form.name))))
        }
        (needs_two_step(&ui, context))
        form method="post" action=(ADMIN_APP) novalidate {
            input type="hidden" name="id" value=(id.get());
            (fields(&ui, form, problems, &groups, saved_key, domain.as_deref()))
            (submit_button(&ui, Text::SaveAppButton))
        }
        p {
            a.button.button-secondary href=(format!("{}?id={}", ADMIN_APP_DELETE, id.get())) {
                (ui.t(Text::DeleteAppLink))
                (screen_reader_context(&ui, Text::ForName, &form.name))
            }
        }
    };
    page(&ui, Text::EditAppTitle, !problems.is_empty(), main)
}
