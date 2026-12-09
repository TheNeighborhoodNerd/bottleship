//! Sign-in options (roadmap step 19, f56; 2026-11-20): other sign-in
//! services that speak OpenID Connect (AuthPortal, Pocket ID, Authentik,
//! Google...), and the Jellyfin and Plex sections (see `admin_jellyfin` and
//! `admin_plex`, whose forms keep their own addresses).
//!
//! Any admin can see the page; every change needs an admin signed in with
//! two-factor, as for Jellyfin and Plex: whoever controls this controls who
//! can sign in. Client secrets are sealed on the server and never shown.

use crate::web::confirm::Confirmed;
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, Session, TwoStepAdminSession};
use crate::oidc::{self, AddRefused, NewProvider, Provider, parse_domains};
use crate::web::pages::common::{
    ADMIN_LOGINS, ADMIN_LOGINS_CHECK, ADMIN_LOGINS_REMOVE, ADMIN_LOGINS_RULES,
    SIGN_IN_PROVIDER_BACK, answer, is_owner, owner_only, redirect, server_error,
};
use crate::web::pages::plex_login::forward_url;
use crate::web::text::Text;
use crate::web::ui::{
    CheckboxField, InputKind, NoticeKind, Problem, TextField, Ui, checkbox_field, hidden_field,
    labelled_value, notice, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// `GET /admin/logins`.
pub async fn show(_who: crate::auth::AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::ProviderAddedNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::ProviderSavedNotice)),
        Some("removed") => Some((NoticeKind::Done, Text::ProviderRemovedNotice)),
        Some("checked") => Some((NoticeKind::Done, Text::ProviderCheckedNotice)),
        Some("check_failed") => Some((NoticeKind::Important, Text::ProviderCheckFailedNotice)),
        Some("owner_only") => Some((NoticeKind::Important, Text::OwnerOnlyNotice)),
        _ => None,
    };
    let word = context.query.get("notice").unwrap_or("");
    let parts = Parts {
        message,
        jellyfin: super::admin_jellyfin::Shown {
            message: super::admin_jellyfin::message(word),
            ..Default::default()
        },
        plex: super::admin_plex::Shown {
            message: super::admin_plex::message(word),
            ..Default::default()
        },
        ..Default::default()
    };
    render_page(&context, parts).await
}

/// What each part of the page shows after a form.
#[derive(Default)]
pub(crate) struct Parts<'a> {
    pub message: Option<(NoticeKind, Text)>,
    pub problems: &'a [Problem],
    pub detail: Option<String>,
    pub jellyfin: super::admin_jellyfin::Shown<'a>,
    pub plex: super::admin_plex::Shown<'a>,
    /// A service's rules as typed and refused: its fold opens with them.
    pub rules: Option<RulesTyped>,
}

/// One service's rules form as it was sent.
pub(crate) struct RulesTyped {
    provider: i64,
    label: String,
    new_people: bool,
    domains: String,
}

async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    detail: Option<String>,
) -> Response {
    render_page(
        context,
        Parts {
            message,
            problems,
            detail,
            ..Default::default()
        },
    )
    .await
}

/// The whole Sign-in options page.
/// The page again after a service's rules were refused: that service's
/// form open, with what was typed and the problems.
async fn render_rules(context: &Context, problems: &[Problem], typed: RulesTyped) -> Response {
    render_page(
        context,
        Parts {
            problems,
            rules: Some(typed),
            ..Default::default()
        },
    )
    .await
}

pub(crate) async fn render_page(context: &Context, parts: Parts<'_>) -> Response {
    let Parts {
        message,
        problems,
        detail,
        jellyfin,
        plex,
        rules,
    } = parts;
    let all_problems: Vec<Problem> = problems.iter().chain(jellyfin.problems).cloned().collect();
    // Who may sign in, and the Admin's Plex and Jellyfin accounts, are the
    // Admin's (#210). A Co-Admin's visit never asks plex.tv with the
    // Admin's token.
    let owner = match &context.session {
        Some(session) => is_owner(context, session.account_id()).await,
        None => false,
    };
    let ui = Ui::current();
    let (jellyfin, plex) = if owner {
        let jellyfin = match super::admin_jellyfin::section(context, jellyfin).await {
            Ok(section) => section,
            Err(error) => return server_error(error),
        };
        let plex = match super::admin_plex::section(context, plex).await {
            Ok(section) => section,
            Err(error) => return server_error(error),
        };
        (jellyfin, plex)
    } else {
        (
            crate::web::ui::section(&ui, "jellyfin", Text::JellyfinTitle, None, html! {}),
            crate::web::ui::section(&ui, "plex", Text::PlexTitle, None, html! {}),
        )
    };
    let providers = match context.state.oidc.providers().await {
        Ok(list) => list,
        Err(error) => {
            oidc::log_failure(&error);
            return server_error(crate::auth::AuthError::Interrupted);
        }
    };
    let two_step = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    let can_change = two_step && owner;
    let back = forward_url(context, SIGN_IN_PROVIDER_BACK).unwrap_or_default();
    let main = html! {
        (problem_list(&ui, &all_problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::ProvidersTitle), crate::web::ui::PageHead::lead(ui.t(Text::SignInOptionsIntro)).more(ui.t(Text::SignInOptionsIntroMore))))
        nav aria-label=(ui.t(Text::SignInOptionsSectionsLabel)) {
            ul {
                li { a href="#services" { (ui.t(Text::OtherServicesHeading)) } }
                li { a href="#jellyfin" { (ui.t(Text::JellyfinTitle)) } }
                li { a href="#plex" { (ui.t(Text::PlexTitle)) } }
            }
        }
        @if !two_step {
            (crate::web::ui::two_factor_gate(&ui, Text::LoginsNeedTwoStep))
        } @else if !owner {
            p.hint { (ui.t(Text::OwnerOnlyHint)) }
        }
        (crate::web::ui::gated(&ui, can_change, html! {
        (crate::web::ui::section(&ui, "services", Text::OtherServicesHeading, None, html! {
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if let Some(detail) = &detail {
            (crate::web::ui::server_answer(&ui, detail))
        }
        p { (ui.t(Text::ProvidersIntro)) }
        h3 { (ui.t(Text::ProvidersBackHeading)) }
        p { (ui.t(Text::ProvidersBackIntro)) }
        p { code { (back) } }
        @for provider in &providers {
            (provider_section(&ui, provider, rules.as_ref().filter(|typed| typed.provider == provider.id).map(|typed| (typed, problems))))
        }
        // Folded until wanted; open to show its problems (design critique
        // 2026-11-28).
        (crate::web::ui::add_form(&ui, Text::ProvidersAddHeading, !problems.is_empty() && rules.is_none(), html! {
        form method="post" action=(ADMIN_LOGINS) novalidate {
            (text_field(&ui, &TextField {
                name: "issuer",
                label: Text::ProviderIssuerLabel,
                hint: Some(Text::ProviderIssuerHint),
                value: "",
                problem: crate::web::pages::common::problem_for(problems, "issuer"),
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (text_field(&ui, &TextField {
                name: "client_id",
                label: Text::ProviderClientIdLabel,
                hint: None,
                value: "",
                problem: crate::web::pages::common::problem_for(problems, "client_id"),
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (text_field(&ui, &TextField {
                name: "secret",
                label: Text::ProviderSecretLabel,
                hint: Some(Text::ProviderSecretHint),
                value: "",
                problem: crate::web::pages::common::problem_for(problems, "secret"),
                autocomplete: "off",
                input: InputKind::Password,
            }))
            (rule_fields(&ui, if rules.is_some() { &[] } else { problems }, "", false, ""))
            (submit_button(&ui, Text::ProviderAddButton))
        }
        }))
        }))
        (jellyfin)
        (plex)
        }))
    };
    page(&ui, Text::ProvidersTitle, !all_problems.is_empty(), main)
}

fn rule_fields(
    ui: &Ui,
    problems: &[Problem],
    label: &str,
    new_people: bool,
    domains: &str,
) -> Markup {
    html! {
        (text_field(ui, &TextField {
            name: "label",
            label: Text::ProviderLabelLabel,
            hint: Some(Text::ProviderLabelHint),
            value: label,
            problem: crate::web::pages::common::problem_for(problems, "label"),
            autocomplete: "off",
            input: InputKind::Text,
        }))
        (checkbox_field(ui, &CheckboxField {
            name: "new_people",
            label: Text::ProviderNewPeopleLabel,
            hint: None,
            checked: new_people,
        }))
        (text_field(ui, &TextField {
            name: "email_domains",
            label: Text::ProviderDomainsLabel,
            hint: Some(Text::ProviderDomainsHint),
            value: domains,
            problem: crate::web::pages::common::problem_for(problems, "email_domains"),
            autocomplete: "off",
            input: InputKind::Username,
        }))
    }
}

fn provider_section(
    ui: &Ui,
    provider: &Provider,
    refused: Option<(&RulesTyped, &[Problem])>,
) -> Markup {
    let id = provider.id.to_string();
    html! {
        h3 { (provider.label) }
        (labelled_value(ui, Text::ProviderIssuerLabel, &provider.issuer))
        (labelled_value(ui, Text::ProviderClientIdLabel, &provider.client_id))
        @if let Some(problem) = &provider.last_problem {
            (notice(ui, NoticeKind::Important, Text::ProviderCheckFailedNotice))
            p { code { (problem) } }
        }
        // Who may use it, with Change (design critique 2026-11-28).
        (crate::web::ui::change_fold(ui, html! {
            (ui.t(if provider.new_people { Text::ProviderNowNewPeople } else { Text::ProviderNowExistingOnly }))
            @if !provider.email_domains.is_empty() {
                br;
                (ui.t_with(Text::ProviderNowDomains, &provider.email_domains.join(",")))
            }
        }, refused.is_some(), html! {
        form method="post" action=(ADMIN_LOGINS_RULES) novalidate {
            (hidden_field("provider", &id))
            @match refused {
                Some((typed, problems)) => (rule_fields(ui, problems, &typed.label, typed.new_people, &typed.domains)),
                None => (rule_fields(ui, &[], &provider.label, provider.new_people, &provider.email_domains.join(","))),
            }
            (submit_button(ui, Text::ProviderSaveButton))
        }
        }))
        form method="post" action=(ADMIN_LOGINS_CHECK) {
            (hidden_field("provider", &id))
            (secondary_button(ui, Text::ProviderCheckButton, Some((Text::ProviderButtonContext, &provider.label))))
        }
        p { (ui.t(Text::ProviderRemoveIntro)) }
        form method="post" action=(ADMIN_LOGINS_REMOVE) {
            (hidden_field("provider", &id))
            (secondary_button(ui, Text::ProviderRemoveButton, Some((Text::ProviderButtonContext, &provider.label))))
        }
    }
}

fn provider_id(text: &str) -> Option<i64> {
    text.parse().ok().filter(|id| *id > 0)
}

async fn log(context: &Context, who: &TwoStepAdminSession, event: Event, name: &str) {
    if let Err(error) = context
        .state
        .auth
        .log_admin_change(
            &who.as_admin(),
            event,
            Some(name.to_string()),
            context.from,
            now(),
        )
        .await
    {
        crate::mail::log_not_logged(&error);
    }
}

/// `POST /admin/logins`: add a sign-in service.
pub async fn add(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let Posted { context, answers } = posted;
    let problem = |field: &'static str, text: Text| [Problem { field, text }];
    let Some(domains) = parse_domains(answer(&answers, "email_domains")) else {
        return render(
            &context,
            None,
            &problem("email_domains", Text::ProviderDomainsBad),
            None,
        )
        .await;
    };
    let label = answer(&answers, "label").to_string();
    let new = NewProvider {
        issuer: answer(&answers, "issuer").to_string(),
        client_id: answer(&answers, "client_id").to_string(),
        secret: answer(&answers, "secret").to_string(),
        label: label.clone(),
        new_people: answer(&answers, "new_people") == "1",
        email_domains: domains,
    };
    match context.state.oidc.add(new, now()).await {
        Ok(_) => {
            log(&context, &who, Event::ProviderAdded, &label).await;
            redirect("/admin/logins?notice=added")
        }
        Err(AddRefused::MissingField) => {
            render(
                &context,
                None,
                &problem("issuer", Text::ProviderMissingField),
                None,
            )
            .await
        }
        Err(AddRefused::LabelTooLong) => {
            render(
                &context,
                None,
                &problem("label", Text::ProviderLabelBad),
                None,
            )
            .await
        }
        Err(AddRefused::AlreadyAdded) => {
            render(
                &context,
                None,
                &problem("issuer", Text::ProviderAlreadyAdded),
                None,
            )
            .await
        }
        Err(AddRefused::BadDomains) => {
            render(
                &context,
                None,
                &problem("email_domains", Text::ProviderDomainsBad),
                None,
            )
            .await
        }
        Err(AddRefused::Unusable(error)) => {
            oidc::log_failure(&error);
            render(
                &context,
                None,
                &problem("issuer", Text::ProviderUnusable),
                Some(error.to_string()),
            )
            .await
        }
    }
}

/// `POST /admin/logins/rules`: change a service's button and who may come
/// in.
pub async fn save_rules(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let Posted { context, answers } = posted;
    let Some(id) = provider_id(answer(&answers, "provider")) else {
        return redirect(ADMIN_LOGINS);
    };
    let typed = RulesTyped {
        provider: id,
        label: answer(&answers, "label").to_string(),
        new_people: answer(&answers, "new_people") == "1",
        domains: answer(&answers, "email_domains").to_string(),
    };
    let Some(domains) = parse_domains(answer(&answers, "email_domains")) else {
        let problems = [Problem {
            field: "email_domains",
            text: Text::ProviderDomainsBad,
        }];
        return render_rules(&context, &problems, typed).await;
    };
    let label = answer(&answers, "label");
    match context
        .state
        .oidc
        .save_rules(id, label, answer(&answers, "new_people") == "1", &domains)
        .await
    {
        Ok(true) => {
            log(&context, &who, Event::ProviderAdded, label).await;
            redirect("/admin/logins?notice=saved")
        }
        Ok(false) => {
            let problems = [Problem {
                field: "label",
                text: Text::ProviderLabelBad,
            }];
            render_rules(&context, &problems, typed).await
        }
        Err(error) => {
            oidc::log_failure(&error);
            server_error(crate::auth::AuthError::Interrupted)
        }
    }
}

/// `POST /admin/logins/check`.
pub async fn check(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let Posted { context, answers } = posted;
    let Some(id) = provider_id(answer(&answers, "provider")) else {
        return redirect(ADMIN_LOGINS);
    };
    match context.state.oidc.check(id).await {
        Ok(()) => redirect("/admin/logins?notice=checked"),
        Err(_) => redirect("/admin/logins?notice=check_failed"),
    }
}

/// `POST /admin/logins/remove`: removes the service and everyone's link to
/// it.
pub async fn remove(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let Posted { context, answers } = posted;
    let Some(id) = provider_id(answer(&answers, "provider")) else {
        return redirect(ADMIN_LOGINS);
    };
    let label = match context.state.oidc.provider(id).await {
        Ok(Some(provider)) => provider.label,
        Ok(None) => return redirect(ADMIN_LOGINS),
        Err(error) => {
            oidc::log_failure(&error);
            return server_error(crate::auth::AuthError::Interrupted);
        }
    };
    match context.state.oidc.remove(id).await {
        Ok(()) => {
            log(&context, &who, Event::ProviderRemoved, &label).await;
            redirect("/admin/logins?notice=removed")
        }
        Err(error) => {
            oidc::log_failure(&error);
            server_error(crate::auth::AuthError::Interrupted)
        }
    }
}
