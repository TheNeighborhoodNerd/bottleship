//! Settings → Cloudflare (step 43): one token and one mode (off, tunnel or
//! direct). Bottleship keeps the records right in the background; this page
//! saves the setting, checks the token, shows the tunnel's `cloudflared`
//! settings (after confirming it's you) and lists the records it looks after.
//!
//! Every change here is the Admin's alone: the Cloudflare account and its
//! token are the Admin's own, and the tunnel carries every visitor
//! (2026-11-22, #177). A Co-Admin sees the page and the records.

use axum::response::Response;
use maud::html;

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::cloudflare::{self, Api, Mode, words};
use crate::web::clock::Moment;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_CLOUDFLARE, ADMIN_CLOUDFLARE_CHECK, ADMIN_CLOUDFLARE_MODE, ADMIN_CLOUDFLARE_ONLINE,
    ADMIN_CLOUDFLARE_PUBLISH, ADMIN_CLOUDFLARE_TOKEN, ADMIN_CLOUDFLARE_TUNNEL_REMOVE,
    ADMIN_CLOUDFLARE_TUNNEL_SHOW, answer, is_owner, owner_only, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Checkbox, Choice, InputKind, NoticeKind, Problem, TextField, Ui, checkboxes, danger_button,
    hidden_field, notice, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

const MODES: [Choice; 3] = [
    Choice {
        value: "off",
        label: Text::CloudflareModeOff,
    },
    Choice {
        value: "tunnel",
        label: Text::CloudflareModeTunnel,
    },
    Choice {
        value: "direct",
        label: Text::CloudflareModeDirect,
    },
];

/// `GET /admin/cloudflare`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::CloudflareSavedNotice)),
        Some("checked") => Some((NoticeKind::Done, Text::CloudflareCheckWorked)),
        Some("check_failed") => Some((NoticeKind::Important, Text::CloudflareCheckFailed)),
        Some("removed") => Some((NoticeKind::Done, Text::CloudflareTunnelRemoved)),
        Some("not_removed") => Some((NoticeKind::Important, Text::CloudflareTunnelNotRemoved)),
        Some("no_domain") => Some((NoticeKind::Important, Text::CloudflareNeedsDomain)),
        Some("published") => Some((NoticeKind::Done, Text::CloudflarePublishedNotice)),
        Some("certificate") => Some((NoticeKind::Important, Text::CloudflareCertificateNotBack)),
        Some("owner_only") => Some((NoticeKind::Important, Text::OwnerOnlyNotice)),
        _ => None,
    };
    render(&context, &[], message).await
}

async fn render(
    context: &Context,
    problems: &[Problem],
    message: Option<(NoticeKind, Text)>,
) -> Response {
    let found = context
        .state
        .db
        .read(|db| {
            Ok((
                cloudflare::load(db)?,
                cloudflare::ours(db)?,
                cloudflare::unapproved(db)?,
            ))
        })
        .await;
    let (stored, records, unapproved) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
    };
    let owner = match &context.session {
        Some(session) => is_owner(context, session.account_id()).await,
        None => false,
    };
    let mode_label = MODES
        .iter()
        .find(|choice| choice.value == stored.mode.key())
        .map_or(Text::CloudflareModeOff, |choice| choice.label);
    let ui = Ui::current();
    let can_change = crate::web::pages::common::two_step(context);
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::CloudflareTitle), crate::web::ui::PageHead::lead(ui.t(Text::CloudflareIntro)).more(ui.t(Text::CloudflareIntroMore))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        // All the steps in order, on one page (#632).
        p.online-way {
            a.button href=(ADMIN_CLOUDFLARE_ONLINE) { (words::OPEN) }
            (' ')
            span.hint { (words::OPEN_HINT) }
        }
        @if !owner {
            p.hint { (ui.t(Text::OwnerOnlyHint)) }
        } @else if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::CloudflareNeedsTwoStep))
        }
        @if let Some(problem) = &stored.problem {
            div.notice.notice-important role="status" {
                p { strong { (ui.t(Text::CloudflareProblemLabel)) } }
                p { (problem) }
            }
        }

        (crate::web::ui::gated(&ui, can_change || !owner, html! {
        (crate::web::ui::section(&ui, "cloudflare-token", Text::CloudflareTokenHeading, None, html! {
        p { (ui.t(if stored.token.is_some() { Text::CloudflareTokenSaved } else { Text::CloudflareTokenNone })) }
        @if let Some(zone) = &stored.zone_name {
            p { (ui.t(Text::CloudflareZoneLabel)) (' ') strong { (zone) } }
        }
        @if owner {
        form method="post" action=(ADMIN_CLOUDFLARE_TOKEN) novalidate {
            (text_field(&ui, &TextField {
                name: "token",
                label: Text::CloudflareTokenLabel,
                hint: Some(Text::CloudflareTokenHint),
                value: "",
                problem: crate::web::pages::common::problem_for(problems, "token"),
                autocomplete: "off",
                input: InputKind::secret(stored.token.is_some()),
            }))
            (submit_button(&ui, Text::CloudflareTokenSave))
        }
        // The token field's own hint stays with it for screen readers (and is hidden in the one-row
        // layout); the same words are folded under the row for everyone else.
        details.field-fold.fold-note {
            summary { span.fold-title { (ui.t(Text::CloudflareTokenFold)) } }
            p.hint { (ui.t(Text::CloudflareTokenHint)) }
        }
        // Removing is its own button, not "save it empty" (#234).
        @if stored.token.is_some() {
            form method="post" action=(ADMIN_CLOUDFLARE_TOKEN) {
                (hidden_field("remove", "1"))
                (danger_button(&ui, Text::CloudflareTokenRemove))
            }
        }
        @if stored.token.is_some() {
            form method="post" action=(ADMIN_CLOUDFLARE_CHECK) {
                (secondary_button(&ui, Text::CloudflareCheck, None))
            }
        }
        }
        }))

        (crate::web::ui::section(&ui, "cloudflare-mode", Text::CloudflareModeHeading, None, html! {
        @if !owner {
            p { (ui.t(mode_label)) }
        } @else {
        form method="post" action=(ADMIN_CLOUDFLARE_MODE) novalidate {
            // Three buttons side by side; the chosen mode's meaning shows under them, and for
            // Tunnel its warning with it (#201).
            fieldset.field.mode-segments {
                legend.label { (ui.t(Text::CloudflareModeLegend)) }
                div.choices {
                    @for (choice, short, what, warning) in [
                        (MODES[0], Text::CloudflareModeOffShort, Text::CloudflareModeOffWhat, None),
                        (MODES[1], Text::CloudflareModeTunnelShort, Text::CloudflareModeTunnelWhat, Some(Text::CloudflareTunnelWarning)),
                        (MODES[2], Text::CloudflareModeDirectShort, Text::CloudflareModeDirectWhat, Some(Text::CloudflareDirectWarning)),
                    ] {
                        @let id = format!("mode-{}", choice.value);
                        @let what_id = format!("{id}-what");
                        div.choice {
                            input type="radio" id=(id) name="mode" value=(choice.value)
                                aria-describedby=(what_id) checked[choice.value == stored.mode.key()];
                            label for=(id) { (ui.t(short)) }
                            p.mode-what id=(what_id) {
                                (ui.t(what))
                                @if let Some(warning) = warning { (' ') (ui.t(warning)) }
                            }
                        }
                    }
                }
            }
            div.field-row {
                (text_field(&ui, &TextField {
                    name: "caddy",
                    label: Text::CloudflareCaddyLabel,
                    hint: Some(Text::CloudflareCaddyHint),
                    value: &stored.caddy_address,
                    problem: crate::web::pages::common::problem_for(problems, "caddy"),
                    autocomplete: "off",
                    input: InputKind::Code,
                }))
                (checkboxes(&ui, "ipv6", Text::CloudflareIpv6Legend, &[Checkbox {
                    value: "1".to_string(),
                    label: ui.t(Text::CloudflareIpv6Label).into_owned(),
                    checked: stored.ipv6,
                }], Text::NoGroupsToChoose))
            }
            @if !unapproved.is_empty() {
                details.field-fold {
                    summary {
                        span.fold-title { (ui.t(Text::CloudflareNamesFold)) }
                        span.fold-sum { (ui.t(Text::CloudflareNamesCount { count: unapproved.len() })) }
                    }
                    p { (ui.t(Text::CloudflareModeApproves)) }
                    ul.names-list { @for name in &unapproved {
                        li { code { (name) } }
                    } }
                }
                @for name in &unapproved { (hidden_field("name", name)) }
            }
            (submit_button(&ui, Text::CloudflareModeSave))
        }
        }
        }))
        @if !stored.waiting.is_empty() {
            (crate::web::ui::section(&ui, "cloudflare-waiting", Text::CloudflareWaitingHeading, Some(html! { (ui.t(Text::CloudflareWaitingBody)) }), html! {
            ul { @for name in &stored.waiting { li { code { (name) } } } }
            @if owner {
                form method="post" action=(ADMIN_CLOUDFLARE_PUBLISH) {
                    @for name in &stored.waiting { (hidden_field("name", name)) }
                    (secondary_button(&ui, Text::CloudflarePublish, None))
                }
            }
            }))
        }

        @if owner && stored.tunnel_id.is_some() {
            (crate::web::ui::section(&ui, "cloudflare-tunnel", Text::CloudflareTunnelHeading, Some(html! { (ui.t(Text::CloudflareTunnelSteps)) }), html! {
            form method="post" action=(ADMIN_CLOUDFLARE_TUNNEL_SHOW) {
                (secondary_button(&ui, Text::CloudflareTunnelShow, None))
            }
            @if stored.mode != Mode::Tunnel {
                p { (ui.t(Text::CloudflareTunnelRemoveHint)) }
                form method="post" action=(ADMIN_CLOUDFLARE_TUNNEL_REMOVE) {
                    (secondary_button(&ui, Text::CloudflareTunnelRemove, None))
                }
            }
            }))
        }
        }))

        (crate::web::ui::section(&ui, "cloudflare-records", Text::CloudflareRecordsHeading, None, html! {
        @if let Some(at) = stored.synced_at {
            @let when = Moment::in_zone(at, &ui.time_zone);
            p { (ui.t(Text::CloudflareLastSync)) (' ') time datetime=(when.machine) { (when.shown) } }
        }
        @if records.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::CloudflareRecordsNone, Text::CloudflareRecordsNoneHow, Some(crate::web::pages::common::ADMIN_SUBDOMAINS)))
        } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::CloudflareRecordsHeading)) {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::CloudflareColName)) }
                        th scope="col" { (ui.t(Text::CloudflareColKind)) }
                        th scope="col" { (ui.t(Text::CloudflareColPoints)) }
                        th scope="col" { (ui.t(Text::CloudflareColChanged)) }
                    } }
                    tbody {
                        @for record in &records {
                            tr {
                                th scope="row" { (record.name) }
                                td { (record.kind) }
                                td { code { (record.content) } }
                                @let when = Moment::in_zone(record.changed_at, &ui.time_zone);
                                td { time datetime=(when.machine) { (when.shown) } }
                            }
                        }
                    }
                }
            }
        }
        @if !stored.failed.is_empty() {
            p { (ui.t(Text::CloudflareFailedLabel)) }
            ul { @for line in &stored.failed { li { (line) } } }
        }
        @if !stored.left_alone.is_empty() {
            p { (ui.t(Text::CloudflareLeftAlone)) }
            ul { @for name in &stored.left_alone { li { (name) } } }
        }
        }))
    };
    page(&ui, Text::CloudflareTitle, !problems.is_empty(), main)
}

/// Records a change in the activity log, and tells the Admin when a
/// Co-Admin made it.
pub(super) fn log(
    db: &rusqlite::Connection,
    admin: &AdminSession,
    at: i64,
    from: std::net::IpAddr,
    words: &str,
) -> rusqlite::Result<()> {
    record_admin_change(
        db,
        at,
        admin,
        Event::SettingChanged,
        cloudflare::LOG_SUBJECT,
        Some(("", words)),
        from,
    )?;
    crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
        cloudflare::co_admin_words(co_admin, words)
    })?;
    Ok(())
}

/// `POST /admin/cloudflare/token`: saves (or, empty, removes) the token. A
/// new token means the zone is found again.
pub async fn save_token(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE);
    }
    // Only the Remove button removes: an empty Save is a mistake (#234).
    let removing = answer(&answers, "remove") == "1";
    let token = if removing {
        String::new()
    } else {
        answer(&answers, "token").trim().to_string()
    };
    if token.is_empty() && !removing {
        let problem = Problem {
            field: "token",
            text: Text::CloudflareTokenEmpty,
        };
        return render(&context, &[problem], None).await;
    }
    if token.is_empty() {
        let busy = context
            .state
            .db
            .read(|db| {
                let stored = cloudflare::load(db)?;
                Ok(!cloudflare::ours(db)?.is_empty() || stored.tunnel_id.is_some())
            })
            .await;
        match busy {
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
            Ok(true) => {
                let problem = Problem {
                    field: "token",
                    text: Text::CloudflareTokenStillNeeded,
                };
                return render(&context, &[problem], None).await;
            }
            Ok(false) => {}
        }
    }
    if !token.is_empty() && Api::cloudflare(&token).is_none() {
        let problem = Problem {
            field: "token",
            text: Text::CloudflareTokenBad,
        };
        return render(&context, &[problem], None).await;
    }
    let sealed = if token.is_empty() {
        None
    } else {
        match context.state.auth.cloudflare_sealer().seal("token", &token) {
            Ok(sealed) => Some(sealed),
            Err(_) => return server_error(crate::auth::AuthError::Random),
        }
    };
    let (from, at) = (context.from, now());
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            cloudflare::set_token(&db, sealed.as_deref())?;
            let words = if sealed.is_some() {
                cloudflare::TOKEN_SAVED_LOG
            } else {
                cloudflare::TOKEN_REMOVED_LOG
            };
            log(&db, &admin, at, from, words)?;
            db.commit()
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => {
            cloudflare::sync_soon();
            redirect(&[ADMIN_CLOUDFLARE, "?notice=saved"].concat())
        }
    }
}

/// `POST /admin/cloudflare/check`: the token works and the zone is found.
pub async fn check(who: TwoStepAdminSession, posted: Posted) -> Response {
    let context = posted.context;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE);
    }
    let sealer = context.state.auth.cloudflare_sealer();
    let found = context
        .state
        .db
        .read(|db| Ok((cloudflare::load(db)?, crate::caddy::chosen_domain(db)?)))
        .await;
    let (stored, domain) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
    };
    let Some(domain) = domain else {
        return redirect(&[ADMIN_CLOUDFLARE, "?notice=no_domain"].concat());
    };
    let token = stored
        .token
        .as_deref()
        .and_then(|sealed| sealer.open("token", sealed));
    let outcome = match token.as_deref().and_then(Api::cloudflare) {
        None => Err(cloudflare::CfError::Token),
        Some(api) => match api.verify().await {
            Err(error) => Err(error),
            Ok(()) => api.find_zone(&domain).await,
        },
    };
    let saved = context
        .state
        .db
        .call(move |db| {
            match &outcome {
                Ok(zone) => cloudflare::set_zone(db, zone)?,
                Err(error) => cloudflare::set_problem(db, error)?,
            };
            Ok(outcome.is_ok())
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_CLOUDFLARE, "?notice=checked"].concat()),
        Ok(false) => redirect(&[ADMIN_CLOUDFLARE, "?notice=check_failed"].concat()),
    }
}

/// `POST /admin/cloudflare/mode`: off, tunnel or direct, and Caddy's
/// address for the tunnel. Confirmed: it changes the owner's DNS.
pub async fn save_mode(who: TwoStepAdminSession, posted: Posted) -> Response {
    // Switching it off publishes nothing (#636).
    let safe = Mode::parse(answer(&posted.answers, "mode")) == Some(Mode::Off);
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE);
    }
    let Some(mode) = Mode::parse(answer(&answers, "mode")) else {
        return redirect(ADMIN_CLOUDFLARE);
    };
    let caddy = answer(&answers, "caddy").trim().to_ascii_lowercase();
    if !cloudflare::caddy_address_ok(&caddy) {
        let problem = Problem {
            field: "caddy",
            text: Text::CloudflareCaddyBad,
        };
        return render(&context, &[problem], None).await;
    }
    let ipv6 = answers.all("ipv6").any(|value| value == "1");
    let shown: Vec<String> = answers.all("name").map(str::to_string).collect();
    let (from, at) = (context.from, now());
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            cloudflare::set_mode(&db, mode, &caddy, ipv6)?;
            // A two-step admin chose this: the names Caddy serves now may be
            // published; later ones wait to be agreed to.
            log(&db, &admin, at, from, cloudflare::mode_log(mode))?;
            if mode != Mode::Off {
                let approved = cloudflare::approve_names(&db, &shown, at)?;
                if !approved.is_empty() {
                    log(&db, &admin, at, from, &cloudflare::published_log(&approved))?;
                }
            }
            db.commit()
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => {
            // Without the tunnel, visitors meet Caddy's own certificate:
            // it gets public ones again (#632).
            let back = mode == Mode::Tunnel || public_certificates(&context, &who).await;
            cloudflare::sync_soon();
            let said = if back {
                "?notice=saved"
            } else {
                "?notice=certificate"
            };
            redirect(&[ADMIN_CLOUDFLARE, said].concat())
        }
    }
}

/// Has Caddy get public certificates again, if it was making its own. False
/// when Caddy couldn't be told: it stays as it was, and saving again retries.
async fn public_certificates(context: &Context, who: &TwoStepAdminSession) -> bool {
    match context.state.db.read(crate::caddy::own_certificate).await {
        Ok(false) => return true,
        Err(_) => return false,
        Ok(true) => {}
    }
    matches!(
        context
            .state
            .caddy
            .set_own_certificate(who, false, context.from, now())
            .await,
        Ok(crate::caddy::SendOutcome::Sent)
    )
}

/// `POST /admin/cloudflare/tunnel/show`: the `cloudflared` settings with the
/// tunnel's token. Confirmed: the token lets anyone serve the domain.
pub async fn show_tunnel(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let context = posted.context;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE);
    }
    let sealer = context.state.auth.cloudflare_sealer();
    let (from, at) = (context.from, now());
    let found = context
        .state
        .db
        .call(move |db| {
            log(db, &admin, at, from, cloudflare::TUNNEL_SHOWN_LOG)?;
            cloudflare::load(db)
        })
        .await;
    let stored = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(stored) => stored,
    };
    let Some(token) = stored
        .tunnel_token
        .as_deref()
        .and_then(|sealed| sealer.open("tunnel", sealed))
    else {
        return redirect(ADMIN_CLOUDFLARE);
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (words::RUN_TITLE) }
        p { (words::RUN_INTRO) }
        p { (words::RUN_SECRET) }
        h2 { (words::RUN_PODMAN) }
        p.hint { (words::RUN_PODMAN_HINT) }
        pre.config-text tabindex="0" { code { (words::podman_commands(&token, &stored.caddy_address)) } }
        h2 { (words::RUN_DOCKER) }
        pre.config-text tabindex="0" { code { (words::docker_commands(&token, &stored.caddy_address)) } }
        details.field-fold {
            summary { span.fold-title { (words::RUN_COMPOSE) } }
            pre.config-text tabindex="0" { code { (cloudflare::cloudflared_snippet(&token)) } }
        }
        p { a href=(ADMIN_CLOUDFLARE_ONLINE) { (words::RUN_BACK) } }
    };
    let mut response = page(&ui, Text::CloudflareSnippetTitle, false, main);
    // It holds the tunnel's token: no browser keeps it.
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

/// `POST /admin/cloudflare/tunnel/remove`: deletes the tunnel at Cloudflare
/// (only while the mode isn't Tunnel). Confirmed.
pub async fn remove_tunnel(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let context = posted.context;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE);
    }
    let sealer = context.state.auth.cloudflare_sealer();
    let stored = match context.state.db.read(cloudflare::load).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(stored) => stored,
    };
    let (Some(tunnel), Some(account), Some(token), false) = (
        stored.tunnel_id.clone(),
        stored.account_id.clone(),
        stored
            .token
            .as_deref()
            .and_then(|sealed| sealer.open("token", sealed)),
        stored.mode == Mode::Tunnel,
    ) else {
        return redirect(&[ADMIN_CLOUDFLARE, "?notice=not_removed"].concat());
    };
    let removed = match Api::cloudflare(&token) {
        None => Err(cloudflare::CfError::Token),
        Some(api) => api.delete_tunnel(&account, &tunnel).await,
    };
    let (from, at) = (context.from, now());
    let failed = removed.as_ref().err().cloned();
    let saved = context
        .state
        .db
        .call(move |db| {
            match &failed {
                None => {
                    cloudflare::forget_tunnel(db)?;
                    log(db, &admin, at, from, cloudflare::TUNNEL_REMOVED_LOG)?;
                }
                Some(error) => cloudflare::set_problem(db, error)?,
            }
            Ok(())
        })
        .await;
    match (saved, removed) {
        (Err(error), _) => server_error(crate::auth::AuthError::Db(error)),
        (Ok(()), Ok(())) => redirect(&[ADMIN_CLOUDFLARE, "?notice=removed"].concat()),
        (Ok(()), Err(_)) => redirect(&[ADMIN_CLOUDFLARE, "?notice=not_removed"].concat()),
    }
}

/// Approves one new subdomain's name for publishing, from the Add a
/// subdomain form (see `admin_subdomains::publish_if_asked`). Only a name
/// Caddy serves is approved, as on this page.
pub(crate) async fn publish_one(
    context: &Context,
    who: &TwoStepAdminSession,
    name: &str,
) -> Result<(), crate::auth::AuthError> {
    let admin = who.as_admin();
    let shown = vec![name.to_ascii_lowercase()];
    let (from, at) = (context.from, now());
    context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let approved = cloudflare::approve_names(&db, &shown, at)?;
            if !approved.is_empty() {
                log(&db, &admin, at, from, &cloudflare::published_log(&approved))?;
            }
            db.commit()
        })
        .await
        .map_err(crate::auth::AuthError::Db)?;
    cloudflare::sync_soon();
    Ok(())
}

/// `POST /admin/cloudflare/publish`: agrees to publish the names waiting
/// (sites and apps added since the mode was chosen). Confirmed.
pub async fn publish(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE);
    }
    let shown: Vec<String> = answers.all("name").map(str::to_string).collect();
    let (from, at) = (context.from, now());
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let approved = cloudflare::approve_names(&db, &shown, at)?;
            if !approved.is_empty() {
                log(&db, &admin, at, from, &cloudflare::published_log(&approved))?;
            }
            db.commit()
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => {
            cloudflare::sync_soon();
            redirect(&[ADMIN_CLOUDFLARE, "?notice=published"].concat())
        }
    }
}
