//! The Connect to Caddy page (roadmap step 11).
//!
//! Four numbered steps, each saying whether it is done: add one line to the
//! Caddyfile, choose the domain, send Bottleship's file to Caddy, go online. Below
//! them, the apps already in the Caddyfile, listed and left alone.
//!
//! Any admin may read the page. Only an admin who signed in with two-factor
//! may change anything on it (the forms take a `TwoStepAdminSession`), since
//! every action here is part of putting Bottleship on the internet.

use crate::web::confirm::{Confirmed, HighRisk};
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Exposure, Session};
use crate::caddy::{AdminError, DomainRefused, ExtraRefused, SendOutcome};
use crate::caddy::{Distrust, HomeTrust, OutsideVerdict, SeenVisit};
use crate::sites::AddressRefused;
use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_CADDY, ADMIN_CADDY_ACCESS_LOG, ADMIN_CADDY_ADMIN_HOME_ONLY, ADMIN_CADDY_DOMAIN,
    ADMIN_CADDY_DOMAIN_TAKE_OVER, ADMIN_CADDY_FORGET_CHECK, ADMIN_CADDY_NEW_KEY,
    ADMIN_CADDY_OFFLINE, ADMIN_CADDY_ONLINE, ADMIN_CADDY_OTHER_PROXIES, ADMIN_CADDY_OUTSIDE_CHECK,
    ADMIN_CADDY_OWN_EXTRA, ADMIN_CADDY_PIHOLE, ADMIN_CADDY_PIHOLE_REMOVE, ADMIN_CADDY_PIHOLE_SEND,
    ADMIN_CADDY_SAFETY_HEADERS, ADMIN_CADDY_SEND, ADMIN_CADDY_STRICT_LIMITS, ADMIN_CADDY_TUNNEL,
    ADMIN_CADDY_WRITE_ONLY, ADMIN_TRAEFIK_STOP, answer, is_owner, owner_only, redirect,
    server_error, tell_admin_after,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, danger_button, hidden_field, notice, page,
    problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// A message at the top of the page after an action, with Caddy's own
/// words when it said no.
struct Message {
    kind: NoticeKind,
    text: Text,
    detail: Option<String>,
}

/// `GET /admin/caddy`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    // Caddy picked while Traefik is in use: that one is stopped first.
    if context.query.get("proxy") == Some("caddy") {
        match context.state.traefik.is_on().await {
            Err(error) => return server_error(error),
            Ok(true) => return redirect(ADMIN_TRAEFIK_STOP),
            Ok(false) => {}
        }
    }
    let message = match context.query.get("notice") {
        Some("domain_saved") => Some(Text::CaddyDomainSaved),
        Some("sent") => Some(Text::CaddySent),
        Some("written") => Some(Text::CaddyWrittenRestart),
        Some("already_online") => Some(Text::CaddyAlreadyOnline),
        Some("admin_home_only") => Some(Text::CaddyAdminHomeOnlySaved),
        Some("strict_limits") => Some(Text::CaddyStrictLimitsSaved),
        Some("found") => Some(Text::CaddyFoundSaved),
        Some("check_forgotten") => Some(Text::HomeTrustForgotten),
        Some("new_key_sent") => Some(Text::CaddyNewKeySent),
        Some("new_key_written") => Some(Text::CaddyNewKeyWritten),
        Some("new_key_traefik") => Some(Text::TraefikNewKeySent),
        Some("pihole_saved") => Some(Text::PiholeSaved),
        Some("pihole_removed") => Some(Text::PiholeRemoved),
        Some("access_log") => Some(Text::CaddyAccessLogSaved),
        Some("safety_headers") => Some(Text::CaddySafetyHeadersSaved),
        Some("own_extra") => Some(Text::CaddyOwnExtraSaved),
        Some("tunnel") => Some(Text::CaddyTunnelSaved),
        Some("tunnel_off") => Some(Text::CaddyTunnelOffSaved),
        _ => None,
    }
    .map(|text| Message {
        kind: NoticeKind::Done,
        text,
        detail: None,
    })
    .or_else(|| {
        let text = match context.query.get("notice") {
            Some("domain_saved_home") => Text::CaddyDomainSavedHome,
            Some("check_outside_first") => Text::CaddyAdminHomeOnlyNeedsCheck,
            Some("owner_only") => Text::OwnerOnlyNotice,
            Some("tunnel_not_home") => Text::CaddyTunnelNotHome,
            Some("tunnel_not_address") => Text::CaddyTunnelNotAnAddress,
            Some("tunnel_shared") => Text::CaddyTunnelSharedRefused,
            _ => return None,
        };
        Some(Message {
            kind: NoticeKind::Important,
            text,
            detail: None,
        })
    });
    render(&context, message, &[], None).await
}

/// `GET /admin/caddy/other-proxies`: what the page is, and a button to show
/// the settings. They hold Bottleship's proxy key, so they are shown only to
/// the Admin, after "Confirm it's you", on a POST that isn't kept (#209).
pub async fn other_proxies(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let ui = Ui::current();
    let owner = is_owner(&context, who.account_id()).await;
    let main = html! {
        p { a href=(ADMIN_CADDY) { (ui.t(Text::CaddyTitle)) } }
        h1 { (ui.t(Text::OtherProxiesHeading)) }
        (notice(&ui, NoticeKind::Important, Text::OtherProxiesUnsupported))
        @if owner {
            form method="post" action=(ADMIN_CADDY_OTHER_PROXIES) {
                (secondary_button(&ui, Text::OtherProxiesShowButton, None))
            }
        } @else {
            p.hint { (ui.t(Text::OwnerOnlyHint)) }
        }
    };
    page(&ui, Text::OtherProxiesHeading, false, main)
}

/// `POST /admin/caddy/other-proxies` (confirm it's you): the settings to
/// copy for nginx and Traefik, with the key. The Admin's only.
pub async fn show_other_proxies(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    let context = posted.context;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let ui = Ui::current();
    let texts = match context.state.caddy.other_proxy_settings(&who).await {
        Err(error) => return server_error(error),
        Ok(texts) => texts,
    };
    let main = html! {
        p { a href=(ADMIN_CADDY) { (ui.t(Text::CaddyTitle)) } }
        h1 { (ui.t(Text::OtherProxiesHeading)) }
        (notice(&ui, NoticeKind::Important, Text::OtherProxiesUnsupported))
        @if let Some((nginx, traefik)) = &texts {
            (notice(&ui, NoticeKind::Important, Text::OtherProxiesKeyWarning))
            (crate::web::ui::section(&ui, "nginx", Text::OtherProxiesNginx, Some(html! { (ui.t(Text::OtherProxiesNginxNote)) }), html! {
                pre.config-text tabindex="0" { code { (nginx) } }
            }))
            // Beside Bottleship's own file they would clash with it.
            @if !ui.traefik {
            (crate::web::ui::section(&ui, "traefik", Text::OtherProxiesTraefik, None, html! {
                p { (crate::traefik::words::OWN_FILE) (crate::traefik::words::SPACE) a href=(crate::web::pages::common::TRAEFIK_SIDE) { (crate::traefik::words::OWN_FILE_LINK) } }
                (notice(&ui, NoticeKind::Important, Text::OtherProxiesTraefikCookie))
                pre.config-text tabindex="0" { code { (traefik) } }
            }))
            }
        } @else {
            p { (ui.t(Text::OtherProxiesChooseDomainFirst)) }
        }
    };
    let mut response = page(&ui, Text::OtherProxiesHeading, false, main);
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

/// `POST /admin/caddy/domain`.
pub async fn save_domain(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let typed = answer(&answers, "domain").to_string();
    // Back to the side of the page it was typed on.
    let back = |notice: &str| {
        let side = context.query.get("proxy").filter(|side| *side == "traefik");
        let side = side.map_or(String::new(), |side| ["&proxy=", side].concat());
        redirect(&["/admin/caddy?notice=", notice, &side].concat())
    };
    let saved = context
        .state
        .caddy
        .set_domain(&who, &typed, context.from, now())
        .await;
    match saved {
        Err(error) => server_error(error),
        Ok(Ok(domain)) if crate::net::is_local_name(&domain, &[]) => back("domain_saved_home"),
        Ok(Ok(_)) => back("domain_saved"),
        Ok(Err(refused)) => {
            // An app entry at this address is the only thing in the way: ask
            // before removing it.
            if refused == DomainRefused::WebsiteHasIt
                && let Some((address, entry)) = app_entry_for(&context, &typed).await
            {
                let shut = super::admin_apps::shut_at_once(&context, entry.id).await;
                return take_over_page(&typed, &address, &entry, shut);
            }
            refusal_page(&context, &refused, &typed).await
        }
    }
}

/// The Proxy page with the reason a domain was refused, under its box.
async fn refusal_page(context: &Context, refused: &DomainRefused, typed: &str) -> Response {
    let text = match refused {
        DomainRefused::HomeName => Text::CaddyDomainHomeName,
        DomainRefused::WebsiteHasIt => Text::CaddyDomainWebsiteHasIt,
        DomainRefused::WhileOnline => Text::CaddyDomainWhileOnline,
        DomainRefused::NotAName(AddressRefused::Empty) => Text::CaddyDomainMissing,
        DomainRefused::NotAName(AddressRefused::NeedsDot) => Text::CaddyDomainNeedsDot,
        DomainRefused::NotAName(AddressRefused::OnlyNumbers) => Text::CaddyDomainNumbers,
        DomainRefused::NotAName(_) => Text::CaddyDomainBadCharacters,
    };
    let problems = [Problem {
        field: "domain",
        text,
    }];
    render(context, None, &problems, Some(typed)).await
}

/// The app entry (Settings → Pages → Subdomains) at the typed address, with
/// the address tidied, if there is one.
async fn app_entry_for(
    context: &Context,
    typed: &str,
) -> Option<(String, crate::hub_site::AppEntry)> {
    let address = crate::caddy::check_domain(typed).ok()?;
    let entry = context
        .state
        .hub_sites()
        .app_entry_at(&address)
        .await
        .ok()
        .flatten()?;
    Some((address, entry))
}

/// The question before an app entry is removed for the domain: what goes, what
/// stays, and a button that asks for the password again.
fn take_over_page(
    typed: &str,
    address: &str,
    entry: &crate::hub_site::AppEntry,
    shut: bool,
) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t_with(Text::SiteTakeOverHeading, address)) }
        p { (ui.t_with(Text::DomainTakeOverBody, &entry.name)) }
        @if entry.restricted {
            p { (ui.t(Text::DomainTakeOverRestricted)) }
        }
        p { (ui.t(if shut { Text::DomainTakeOverNextProtected } else { Text::DomainTakeOverNext })) }
        form method="post" action=(ADMIN_CADDY_DOMAIN_TAKE_OVER) novalidate {
            (hidden_field("domain", typed))
            (hidden_field("entry", &entry.id.to_string()))
            (danger_button(&ui, Text::DomainTakeOverButton))
        }
        p { a href=(ADMIN_CADDY) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::OtherProxiesHeading, false, main)
}

/// `POST /admin/caddy/domain/take-over`: the Admin agreed to remove the app
/// entry at this address, so the domain can be Bottleship's.
pub async fn take_over_domain(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    // Like the domain itself: the Admin's alone (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let typed = answer(&answers, "domain").to_string();
    match context
        .state
        .caddy
        .set_domain_taking_over(
            &who,
            &typed,
            answer(&answers, "entry").parse().unwrap_or(0),
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(domain)) if crate::net::is_local_name(&domain, &[]) => {
            redirect("/admin/caddy?notice=domain_saved_home")
        }
        Ok(Ok(_)) => redirect("/admin/caddy?notice=domain_saved"),
        // Something else is in the way, or it can't change now: the usual refusal.
        Ok(Err(refused)) => refusal_page(&context, &refused, &typed).await,
    }
}

/// `POST /admin/caddy/admin-home-only`.
pub async fn save_admin_home_only(
    who: crate::auth::TwoStepAdminSession,
    posted: Posted,
) -> Response {
    // Switching it on makes things safer (#636).
    let safe = answer(&posted.answers, "admin_home_only") == "1";
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let on = answer(&answers, "admin_home_only") == "1";
    match context
        .state
        .caddy
        .set_admin_home_only(&who, on, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect("/admin/caddy?notice=admin_home_only"),
        Ok(false) => redirect("/admin/caddy?notice=check_outside_first"),
    }
}

/// `POST /admin/caddy/strict-limits` (#498, 2026-12-09): count
/// sign-ins from home like any others. The Admin's, like the rest of the
/// front door.
pub async fn save_strict_limits(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    // Switching it on makes things safer (#636).
    let safe = answer(&posted.answers, "strict_account_limits") == "1";
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let on = answer(&answers, "strict_account_limits") == "1";
    match context
        .state
        .caddy
        .set_strict_account_limits(&who, on, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect("/admin/caddy?notice=strict_limits"),
    }
}

/// `POST /admin/caddy/access-log`: Caddy's access log for GeoMetrikks, on
/// or off, sent to Caddy at once (`how=write`: written for a restart). It
/// stays as asked only if Caddy took it. The Admin's alone: it changes what
/// is kept about visitors (GeoMetrikks part 2).
pub async fn save_access_log(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let on = answer(&answers, "access_log") == "1";
    let reload = answer(&answers, "how") != "write";
    match context
        .state
        .caddy
        .set_access_log(&who, on, context.from, now(), reload)
        .await
    {
        Err(error) => server_error(error),
        Ok(SendOutcome::Sent) => redirect("/admin/caddy?notice=access_log&tab=more"),
        Ok(SendOutcome::WrittenRestartNeeded) => redirect("/admin/caddy?notice=written"),
        Ok(outcome) => answer_send(&context, outcome).await,
    }
}

/// `POST /admin/caddy/safety-headers`: the safety rules Caddy sends with
/// Bottleship's own pages (#417), on or off, sent to Caddy at once
/// (`how=write`: written for a restart). The Admin's alone, like the rest of
/// the proxy (#209).
pub async fn save_safety_headers(
    who: crate::auth::TwoStepAdminSession,
    posted: Posted,
) -> Response {
    // Switching it on makes things safer (#636).
    let safe = answer(&posted.answers, "safety_headers") == "1";
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let on = answer(&answers, "safety_headers") == "1";
    let reload = answer(&answers, "how") != "write";
    match context
        .state
        .caddy
        .set_security_headers(&who, on, context.from, now(), reload)
        .await
    {
        Err(error) => server_error(error),
        Ok(SendOutcome::Sent) => redirect("/admin/caddy?notice=safety_headers&tab=more"),
        Ok(SendOutcome::WrittenRestartNeeded) => redirect("/admin/caddy?notice=written"),
        Ok(outcome) => answer_send(&context, outcome).await,
    }
}

/// `POST /admin/caddy/tunnel` (#421): take visitors' addresses from a
/// Cloudflare tunnel at the address typed (`how=reload`, or `write` for a
/// restart), or stop (`how=off`). Only an address on the home network can
/// be trusted. The Admin's alone, like the rest of the proxy (#209).
pub async fn save_tunnel(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    // Trusting nobody is safer (#636).
    let safe = answer(&posted.answers, "how") == "off";
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let how = answer(&answers, "how");
    let peer = if how == "off" {
        None
    } else {
        let Ok(peer) = answer(&answers, "tunnel_peer")
            .trim()
            .parse::<std::net::IpAddr>()
        else {
            return redirect("/admin/caddy?notice=tunnel_not_address&tab=more");
        };
        let peer = peer.to_canonical();
        if peer.is_unspecified()
            || peer.is_multicast()
            || !crate::net::is_home_address(peer, &context.state.home_networks)
        {
            return redirect("/admin/caddy?notice=tunnel_not_home&tab=more");
        }
        // As step 5 of "Go online with Cloudflare" does.
        if context.state.caddy.tunnel_address_shared(peer) {
            return redirect("/admin/caddy?notice=tunnel_shared&tab=more");
        }
        Some(peer)
    };
    let reload = how != "write";
    match context
        .state
        .caddy
        .set_tunnel_peer(&who, peer, context.from, now(), reload)
        .await
    {
        Err(error) => server_error(error),
        Ok(SendOutcome::Sent) if peer.is_none() => {
            redirect("/admin/caddy?notice=tunnel_off&tab=more")
        }
        Ok(SendOutcome::Sent) => redirect("/admin/caddy?notice=tunnel&tab=more"),
        Ok(SendOutcome::WrittenRestartNeeded) => redirect("/admin/caddy?notice=written"),
        Ok(outcome) => answer_send(&context, outcome).await,
    }
}

/// The Cloudflare tunnel (#421): what it fixes, the address seen, the switch.
fn tunnel_section(
    ui: &Ui,
    on: Option<std::net::IpAddr>,
    on_shared: bool,
    seen: &[(std::net::IpAddr, i64)],
    // Of those seen, one that can be trusted.
    own: Option<std::net::IpAddr>,
) -> Markup {
    let offered = on
        .or(own)
        .map(|address| address.to_string())
        .unwrap_or_default();
    html! {
        h2 #tunnel-heading { (ui.t(Text::CaddyTunnelHeading)) }
        p { (ui.t(Text::CaddyTunnelIntro)) }
        p { (ui.t(Text::CaddyTunnelSafe)) }
        @if let Some(peer) = on {
            p { (ui.t(Text::CaddyTunnelOnNow)) }
            p { code { (peer) } }
            // Saved before it was refused: it goes on working.
            @if on_shared {
                (notice(ui, NoticeKind::Important, Text::CaddyTunnelSharedOn))
            }
            @if !seen.is_empty() {
                (notice(ui, NoticeKind::Important, Text::CaddyTunnelStillShared))
            }
        }
        @if !seen.is_empty() {
            p { (ui.t(Text::CaddyTunnelSeen)) }
            ul.plain-list {
                @for (address, _) in seen {
                    li { code { (address) } }
                }
            }
        }
        form method="post" action=(ADMIN_CADDY_TUNNEL) novalidate {
            (text_field(ui, &TextField {
                name: "tunnel_peer",
                label: Text::CaddyTunnelAddressLabel,
                hint: Some(Text::CaddyTunnelAddressHint),
                value: &offered,
                problem: None,
                autocomplete: "off",
                input: InputKind::Text,
            }))
            div.row-tools {
                button.button type="submit" name="how" value="reload" { (ui.t(Text::CaddyAccessLogSave)) }
                button.button.button-secondary type="submit" name="how" value="write" { (ui.t(Text::CaddyAccessLogWrite)) }
            }
        }
        @if on.is_some() {
            form method="post" action=(ADMIN_CADDY_TUNNEL) {
                input type="hidden" name="how" value="off";
                (secondary_button(ui, Text::CaddyTunnelOff, None))
            }
        }
    }
}

/// The safety rules Caddy sends (#417): what they are, the switch.
fn safety_headers_section(ui: &Ui, on: bool) -> Markup {
    html! {
        (crate::web::ui::h2_explained(ui, "safety-headers-heading", &ui.t(Text::CaddySafetyHeadersHeading), html! { (ui.t(Text::CaddySafetyHeadersIntro)) }))
        p { (ui.t(Text::CaddySafetyHeadersLead)) }
        p { (ui.t(Text::CaddySafetyHeadersOffWhen)) }
        form method="post" action=(ADMIN_CADDY_SAFETY_HEADERS) {
            div.choice {
                input type="checkbox" id="safety_headers" name="safety_headers" value="1" checked[on];
                label for="safety_headers" { (ui.t(Text::CaddySafetyHeadersLabel)) }
            }
            div.row-tools {
                button.button type="submit" name="how" value="reload" { (ui.t(Text::CaddyAccessLogSave)) }
                button.button.button-secondary type="submit" name="how" value="write" { (ui.t(Text::CaddyAccessLogWrite)) }
            }
        }
    }
}

/// `POST /admin/caddy/own-extra`: Caddy lines inside Bottleship's own
/// address block, sent to Caddy at once (`how=write`: written for a
/// restart). Refused before Caddy is asked if they could leave the block;
/// kept only if Caddy took them, and what was typed stays in the box when
/// not. The Admin's alone, like the rest of the proxy (#209).
pub async fn save_own_extra(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let typed = answer(&answers, "own_extra").to_string();
    let reload = answer(&answers, "how") != "write";
    let refused = |text: Text, detail: Option<String>| Message {
        kind: NoticeKind::Important,
        text,
        detail,
    };
    match context
        .state
        .caddy
        .set_own_extra(&who, &typed, context.from, now(), reload)
        .await
    {
        Err(error) => server_error(error),
        Ok(Err(why)) => {
            let ui = Ui::current();
            let message = match why {
                ExtraRefused::TooLong => refused(Text::CaddyOwnExtraTooLong, None),
                ExtraRefused::Control => refused(Text::CaddyOwnExtraControl, None),
                ExtraRefused::BottleshipHeader => refused(Text::CaddyOwnExtraHeader, None),
                ExtraRefused::Shape(line) => refused(
                    Text::CaddyOwnExtraShape,
                    line.map(|line| format!("{}{}{line}", ui.t(Text::CaddyOwnExtraShapeAt), ' ')),
                ),
            };
            render_with(
                &context,
                Some(message),
                &[],
                None,
                None,
                Some(TAB_MORE),
                Some(typed.as_str()),
            )
            .await
        }
        Ok(Ok(SendOutcome::Sent)) => redirect("/admin/caddy?notice=own_extra&tab=more"),
        Ok(Ok(SendOutcome::WrittenRestartNeeded)) => redirect("/admin/caddy?notice=written"),
        Ok(Ok(outcome)) => answer_send_with(&context, outcome, Some(typed.as_str())).await,
    }
}

fn own_extra_section(ui: &Ui, text: &str) -> Markup {
    html! {
        (crate::web::ui::h2_explained(ui, "own-extra-heading", &ui.t(Text::CaddyOwnExtraHeading), html! { (ui.t(Text::CaddyOwnExtraIntro)) }))
        p { (ui.t(Text::CaddyOwnExtraLead)) }
        form method="post" action=(ADMIN_CADDY_OWN_EXTRA) novalidate {
            div.field {
                label.label for="own_extra" { (ui.t(Text::CaddyOwnExtraLabel)) }
                p.hint #own-extra-hint { (ui.t(Text::CaddyOwnExtraHint)) }
                // The first line break after the tag is not part of the text.
                textarea.text-input.config-edit #own_extra name="own_extra" rows="8" wrap="off"
                    maxlength=(crate::caddy::OWN_EXTRA_MAX)
                    autocapitalize="off" autocomplete="off" spellcheck="false"
                    aria-describedby="own-extra-hint" { "\n" (text) }
            }
            div.row-tools {
                button.button type="submit" name="how" value="reload" { (ui.t(Text::CaddyAccessLogSave)) }
                button.button.button-secondary type="submit" name="how" value="write" { (ui.t(Text::CaddyAccessLogWrite)) }
            }
        }
    }
}

/// The access log for GeoMetrikks: what it is, what it keeps, the switch.
fn access_log_section(ui: &Ui, on: bool, path: &str) -> Markup {
    html! {
        (crate::web::ui::h2_explained(ui, "access-log-heading", &ui.t(Text::CaddyAccessLogHeading), html! { (ui.t(Text::CaddyAccessLogIntro)) }))
        p { (ui.t(Text::CaddyAccessLogLead)) }
        p { (ui.t(Text::CaddyAccessLogKeeps)) }
        p { (ui.t(Text::CaddyAccessLogWhere)) (' ') code { (path) } }
        form method="post" action=(ADMIN_CADDY_ACCESS_LOG) {
            div.choice {
                input type="checkbox" id="access_log" name="access_log" value="1" checked[on];
                label for="access_log" { (ui.t(Text::CaddyAccessLogLabel)) }
            }
            div.row-tools {
                button.button type="submit" name="how" value="reload" { (ui.t(Text::CaddyAccessLogSave)) }
                button.button.button-secondary type="submit" name="how" value="write" { (ui.t(Text::CaddyAccessLogWrite)) }
            }
        }
    }
}

/// `POST /admin/caddy/outside-check`: a one-time link (and its QR code) for
/// the check from outside, opened on a phone using mobile data (see
/// [`crate::caddy::home_trust`]).
pub async fn start_outside_check(
    who: crate::auth::TwoStepAdminSession,
    posted: Posted,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    let ui = Ui::current();
    let domain = match context.state.caddy.settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings.domain,
    };
    let Some(domain) = domain else {
        let main = html! {
            h1 { (ui.t(Text::OutsideCheckTitle)) }
            p { (ui.t(Text::OutsideCheckNoDomain)) }
            p { a href=(TAB_HOME) { (ui.t(Text::OutsideCheckBack)) } }
        };
        return page(&ui, Text::OutsideCheckTitle, false, main);
    };
    let code = match context.state.caddy.start_outside_check(&who, now()).await {
        Err(error) => return server_error(error),
        Ok(None) => return server_error(crate::auth::AuthError::Random),
        Ok(Some(code)) => code,
    };
    let link = format!(
        "https://{domain}{}?code={code}",
        crate::caddy::home_trust::OUTSIDE_CHECK_PATH
    );
    let main = html! {
        h1 { (ui.t(Text::OutsideCheckTitle)) }
        ol {
            li { (ui.t(Text::OutsideCheckStepWifi)) }
            li { (ui.t(Text::OutsideCheckStepScan)) }
            li { (ui.t(Text::OutsideCheckStepBack)) }
        }
        @if let Some(qr) = crate::web::ui::qr_code(&ui, &link, Text::OutsideCheckQrLabel) {
            (qr)
        }
        p { a href=(link) { (link) } }
        p { a href=(TAB_HOME) { (ui.t(Text::OutsideCheckBack)) } }
    };
    let mut response = page(&ui, Text::OutsideCheckTitle, false, main);
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

/// `POST /admin/caddy/forget-check`.
pub async fn forget_outside_check(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    match context
        .state
        .caddy
        .forget_home_trust(&who, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect("/admin/caddy?notice=check_forgotten"),
    }
}

/// `GET /outside-check?code=`: the phone, away from home, opening the link.
/// Says what Bottleship saw. Needs no sign-in: the one-time code is the proof.
pub async fn outside_check(
    context: Context,
    axum::Extension(arrived): axum::Extension<crate::net::Arrival>,
) -> Response {
    let ui = Ui::current();
    let code = context.query.get("code").unwrap_or("").to_string();
    let verdict = match context
        .state
        .caddy
        .finish_outside_check(code, arrived, context.state.home_networks.to_vec(), now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(verdict) => verdict,
    };
    let main = html! {
        h1 { (ui.t(Text::OutsideCheckTitle)) }
        @match verdict {
            None => p { (crate::web::ui::linked(&ui, Text::OutsideResultInvalid, TAB_HOME)) },
            Some(OutsideVerdict::Outside(seen)) => {
                p { (ui.t(Text::OutsideResultOutside)) }
                dl { dt { (ui.t(Text::HomeTrustSeenLabel)) } dd { code { (seen) } } }
            },
            Some(OutsideVerdict::LooksHome(seen)) => {
                p { (ui.t(Text::OutsideResultHome)) }
                dl { dt { (ui.t(Text::HomeTrustSeenLabel)) } dd { code { (seen) } } }
            },
        }
    };
    // The code is in the address: never passed on.
    crate::web::pages::email_links::private(page(&ui, Text::OutsideCheckTitle, false, main))
}

/// The "Telling home from outside" section of the Caddy page.
fn home_trust_section(
    ui: &Ui,
    trust: &HomeTrust,
    recent: &[SeenVisit],
    can_change: bool,
) -> Markup {
    let when = |at: i64| Moment::in_zone(at, &ui.time_zone);
    crate::web::ui::section_explained(
        ui,
        "home-trust",
        &ui.t(Text::HomeTrustHeading),
        html! { (ui.t(Text::HomeTrustIntro)) },
        Some(html! { (ui.t(Text::HomeTrustLead)) }),
        html! {
            @match trust {
                HomeTrust::NotChecked => p { strong { (ui.t(Text::HomeTrustNotChecked)) } },
                HomeTrust::Trusted { proxy, at } => {
                    @let moment = when(*at);
                    p { (ui.t(Text::HomeTrustTrusted)) }
                    dl {
                        dt { (ui.t(Text::HomeTrustColumnProxy)) } dd { (proxy.key()) }
                        dt { (ui.t(Text::HomeTrustCheckedLabel)) }
                        dd { time datetime=(moment.machine) { (moment.shown) } }
                    }
                },
                HomeTrust::Distrusted { why, seen, .. } => {
                    (notice(ui, NoticeKind::Important, match why {
                        Distrust::OutsideLookedHome => Text::HomeTrustDistrustedOutside,
                        Distrust::ProxyReportedItself => Text::HomeTrustDistrustedItself,
                    }))
                    dl { dt { (ui.t(Text::HomeTrustSeenLabel)) } dd { code { (seen) } } }
                },
            }
            @if can_change {
                form method="post" action=(ADMIN_CADDY_OUTSIDE_CHECK) {
                    (submit_button(ui, Text::HomeTrustCheckButton))
                }
                @if !matches!(trust, HomeTrust::NotChecked) {
                    p.hint { (ui.t(Text::HomeTrustForgetHint)) }
                    form method="post" action=(ADMIN_CADDY_FORGET_CHECK) {
                        (secondary_button(ui, Text::HomeTrustForgetButton, None))
                    }
                }
            }
            h3 id="recent-visits-heading" { (ui.t(Text::HomeTrustRecentHeading)) }
            @if recent.is_empty() {
                p { (ui.t(Text::HomeTrustRecentNone)) }
            } @else {
                p { (ui.t(Text::HomeTrustRecentIntro)) }
                @if recent.iter().any(|visit| visit.looks_like_gateway) {
                    (notice(ui, NoticeKind::Important, Text::HomeTrustGatewayWarning))
                }
                (table_box("recent-visits-heading", html! {
                    table {
                        thead { tr {
                            th scope="col" { (ui.t(Text::HomeTrustColumnAddress)) }
                            th scope="col" { (ui.t(Text::HomeTrustColumnProxy)) }
                            th scope="col" { (ui.t(Text::HomeTrustColumnWhen)) }
                            th scope="col" { (ui.t(Text::HomeTrustColumnLooks)) }
                        } }
                        tbody {
                            @for visit in recent {
                                @let moment = when(visit.at);
                                tr {
                                    td { code { (visit.visitor) } }
                                    td { (visit.proxy.key()) }
                                    td { time datetime=(moment.machine) { (moment.shown) } }
                                    td {
                                        @if visit.looks_like_gateway {
                                            (ui.t(Text::HomeTrustGatewayMark))
                                        } @else if visit.home_address {
                                            (ui.t(Text::HomeTrustLooksHome))
                                        } @else {
                                            (ui.t(Text::HomeTrustLooksOutside))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }))
            }
        },
    )
}

/// `POST /admin/caddy/send`.
pub async fn send(who: crate::auth::TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    // A Co-Admin runs sites, so it may bring Caddy up to date; the Admin is
    // told (#209).
    let context = posted.context;
    let outcome = match context.state.caddy.send(&who, context.from, now()).await {
        Err(error) => return server_error(error),
        Ok(outcome) => outcome,
    };
    // Told in its own step after the change: Caddy's send keeps its own
    // transaction (decided by dev-box, 2026-11-24, review of #225; a lost
    // alert is logged).
    let said = match &outcome {
        SendOutcome::Sent => Some(crate::auth::co_admin::said::CaddyUpdate::Sent),
        // Written, but Caddy still runs the old settings until a restart.
        SendOutcome::WrittenRestartNeeded => {
            Some(crate::auth::co_admin::said::CaddyUpdate::WriteOnly)
        }
        // The new file is still on disk (the old one couldn't be put back).
        SendOutcome::CaddyAndPutBack(..) => {
            Some(crate::auth::co_admin::said::CaddyUpdate::LeftWritten)
        }
        _ => None,
    };
    if let Some(said) = said {
        tell_admin_after(&context, who.account_id(), move |co_admin| {
            crate::auth::co_admin::said::caddy_update(co_admin, said)
        })
        .await;
    }
    answer_send(&context, outcome).await
}

/// `POST /admin/caddy/write-only`: write Bottleship's file and have Caddy check
/// it, for the owner to restart Caddy.
pub async fn write_only(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    // A Co-Admin runs sites, so it may write the file; the Admin is told
    // (#209).
    let context = posted.context;
    let outcome = match context
        .state
        .caddy
        .write_only(&who, context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(outcome) => outcome,
    };
    let said = match &outcome {
        SendOutcome::Sent | SendOutcome::WrittenRestartNeeded => {
            Some(crate::auth::co_admin::said::CaddyUpdate::WriteOnly)
        }
        // The new file is still on disk (the old one couldn't be put back).
        SendOutcome::CaddyAndPutBack(..) => {
            Some(crate::auth::co_admin::said::CaddyUpdate::LeftWritten)
        }
        _ => None,
    };
    if let Some(said) = said {
        tell_admin_after(&context, who.account_id(), move |co_admin| {
            crate::auth::co_admin::said::caddy_update(co_admin, said)
        })
        .await;
    }
    answer_send(&context, outcome).await
}

/// `POST /admin/caddy/new-key` (step 28): a new key for Caddy, sent at once
/// (`how=reload`) or written for the owner to restart Caddy (`how=write`).
pub async fn new_key(
    who: crate::auth::TwoStepAdminSession,
    HighRisk(posted): HighRisk,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    // One of the two, never both: there is one key.
    if let Some(done) = super::admin_traefik::new_key(&who, &context).await {
        return done;
    }
    let reload = answer(&answers, "how") != "write";
    match context
        .state
        .caddy
        .make_new_key(&who, context.from, now(), reload)
        .await
    {
        Err(error) => server_error(error),
        Ok(SendOutcome::Sent) => redirect("/admin/caddy?notice=new_key_sent"),
        Ok(SendOutcome::WrittenRestartNeeded) => redirect("/admin/caddy?notice=new_key_written"),
        Ok(other) => answer_send(&context, other).await,
    }
}

fn pihole_section(
    ui: &Ui,
    pihole: &crate::caddy::pihole::PiholeSettings,
    suggested: Option<std::net::IpAddr>,
    problem: Option<(&str, Text)>,
) -> Markup {
    let problem_for = |field: &str| {
        problem
            .filter(|(name, _)| *name == field)
            .map(|(_, text)| text)
    };
    let caddy_value = pihole
        .caddy_address
        .or(suggested)
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    html! {
        h2 #pihole-heading { (ui.t(Text::PiholeHeading)) }
        p { (ui.t(Text::PiholeIntro)) }
        form method="post" action=(ADMIN_CADDY_PIHOLE) novalidate {
            (text_field(ui, &TextField {
                name: "pihole_address",
                label: Text::PiholeAddressLabel,
                hint: Some(Text::PiholeAddressHint),
                value: pihole.address.as_deref().unwrap_or(""),
                problem: problem_for("pihole_address"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(ui, &TextField {
                name: "pihole_password",
                label: Text::PiholePasswordLabel,
                hint: Some(Text::PiholePasswordHint),
                value: "",
                problem: problem_for("pihole_password"),
                autocomplete: "off",
                input: InputKind::secret(pihole.has_password),
            }))
            (text_field(ui, &TextField {
                name: "pihole_caddy_address",
                label: Text::PiholeCaddyAddressLabel,
                hint: Some(Text::PiholeCaddyAddressHint),
                value: &caddy_value,
                problem: problem_for("pihole_caddy_address"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (submit_button(ui, Text::PiholeSaveButton))
        }
        @if pihole.address.is_some() {
            @if pihole.wanted.is_empty() {
                p { (ui.t(Text::PiholeNoNames)) }
            } @else {
                p { (ui.t(Text::PiholeWillAdd)) }
                ul {
                    @for name in &pihole.wanted {
                        li { code { (name) } }
                    }
                }
                form method="post" action=(ADMIN_CADDY_PIHOLE_SEND) {
                    (submit_button(ui, Text::PiholeSendButton))
                }
            }
        }
        @if pihole.out_of_date {
            (notice(ui, NoticeKind::Important, Text::PiholeOutOfDate))
        }
        @if !pihole.records.is_empty() {
            p { (ui.t(Text::PiholeKept)) }
            ul {
                @for (ip, name) in &pihole.records {
                    li { code { (name) } (' ') (ip) }
                }
            }
            form method="post" action=(ADMIN_CADDY_PIHOLE_REMOVE) {
                (secondary_button(ui, Text::PiholeRemoveButton, None))
            }
        }
    }
}

/// `POST /admin/caddy/pihole`: Pi-hole's address, app password and Caddy's
/// home address.
pub async fn save_pihole(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let saved = context
        .state
        .caddy
        .save_pihole(
            &who,
            answer(&answers, "pihole_address"),
            answer(&answers, "pihole_password"),
            answer(&answers, "pihole_caddy_address"),
            &context.state.auth.pihole_sealer(),
            &context.state.home_networks,
            context.from,
            now(),
        )
        .await;
    use crate::caddy::pihole::PiholeRefused;
    let (field, text) = match saved {
        Err(error) => return server_error(error),
        Ok(Ok(())) => return redirect("/admin/caddy?notice=pihole_saved#pihole-heading"),
        Ok(Err(PiholeRefused::Address)) => ("pihole_address", Text::PiholeAddressRefused),
        Ok(Err(PiholeRefused::CaddyAddress)) => {
            ("pihole_caddy_address", Text::PiholeCaddyAddressRefused)
        }
        Ok(Err(PiholeRefused::Password)) => ("pihole_password", Text::PiholePasswordRefused),
        Ok(Err(PiholeRefused::PasswordAgain)) => ("pihole_password", Text::PiholePasswordAgain),
        Ok(Err(PiholeRefused::CaddyNotThere)) => {
            ("pihole_caddy_address", Text::PiholeCaddyNotThere)
        }
    };
    render_with(
        &context,
        None,
        &[Problem { field, text }],
        None,
        Some((field, text)),
        Some(TAB_MORE),
        None,
    )
    .await
}

/// `POST /admin/caddy/pihole/send` and `.../remove`.
pub async fn send_pihole(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    let caddy = &context.state.caddy;
    let sealer = context.state.auth.pihole_sealer();
    match caddy
        .send_to_pihole(&who, &sealer, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(outcome) => answer_pihole(&context, outcome).await,
    }
}

pub async fn remove_pihole(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    let caddy = &context.state.caddy;
    let sealer = context.state.auth.pihole_sealer();
    match caddy
        .remove_from_pihole(&who, &sealer, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(outcome) => answer_pihole(&context, outcome).await,
    }
}

async fn answer_pihole(
    context: &Context,
    outcome: crate::caddy::pihole::PiholeOutcome,
) -> Response {
    use crate::caddy::pihole::PiholeOutcome;
    let message = |kind, text, detail| Message { kind, text, detail };
    let message = match outcome {
        PiholeOutcome::Removed(_) => {
            return redirect("/admin/caddy?notice=pihole_removed#pihole-heading");
        }
        PiholeOutcome::Sent { elsewhere, .. } if elsewhere.is_empty() => {
            message(NoticeKind::Done, Text::PiholeSent, None)
        }
        PiholeOutcome::Sent { elsewhere, .. } => message(
            NoticeKind::Important,
            Text::PiholeElsewhere,
            Some(
                elsewhere
                    .iter()
                    .map(|(name, ip)| [name.as_str(), ip.as_str()].join("\u{20}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        ),
        PiholeOutcome::NotSetUp => message(NoticeKind::Important, Text::PiholeNotSetUp, None),
        PiholeOutcome::Unreachable(detail) => {
            message(NoticeKind::Important, Text::PiholeUnreachable, Some(detail))
        }
        PiholeOutcome::WrongPassword => {
            message(NoticeKind::Important, Text::PiholeWrongPassword, None)
        }
        PiholeOutcome::NotAllowed => message(NoticeKind::Important, Text::PiholeNotAllowed, None),
        PiholeOutcome::CaddyNotThere => {
            message(NoticeKind::Important, Text::PiholeCaddyNotThere, None)
        }
        PiholeOutcome::Odd(status) => message(
            NoticeKind::Important,
            Text::PiholeOdd,
            Some(status.to_string()),
        ),
    };
    // Pi-hole's answer is shown with its form, on Other apps and proxies.
    render_with(
        context,
        Some(message),
        &[],
        None,
        None,
        Some(TAB_MORE),
        None,
    )
    .await
}

fn key_section(ui: &Ui) -> Markup {
    html! {
        h2 #key-heading { (ui.t(Text::CaddyKeyHeading)) }
        p { (ui.t(Text::CaddyKeyIntro)) }
        @if !ui.traefik { p { (ui.t(Text::CaddyKeyOtherProxies)) } }
        div.row-tools {
            (crate::web::pages::common::button_with_value(ui, ADMIN_CADDY_NEW_KEY, "how", "reload", Text::CaddyNewKeyButton, None))
            @if !ui.traefik { (crate::web::pages::common::button_with_value(ui, ADMIN_CADDY_NEW_KEY, "how", "write", Text::CaddyNewKeyWriteButton, None)) }
        }
    }
}

async fn answer_send(context: &Context, outcome: SendOutcome) -> Response {
    answer_send_with(context, outcome, None).await
}

/// [`answer_send`], keeping what was typed in the extra-lines box.
async fn answer_send_with(
    context: &Context,
    outcome: SendOutcome,
    typed_extra: Option<&str>,
) -> Response {
    let message = match outcome {
        SendOutcome::Sent => {
            // Step 28: check the new settings, without making the admin wait.
            let caddy = context.state.caddy.clone();
            tokio::spawn(async move {
                // Caddy has just reloaded; give it a moment.
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                if let Err(error) = caddy.run_self_tests(now()).await {
                    crate::web::log_problem(&error);
                }
            });
            return redirect("/admin/caddy?notice=sent");
        }
        SendOutcome::WrittenRestartNeeded => return redirect("/admin/caddy?notice=written"),
        outcome => match refused_by_caddy(outcome) {
            Some((text, detail)) => Message {
                kind: NoticeKind::Important,
                text,
                detail,
            },
            None => return redirect("/admin/caddy?notice=sent"),
        },
    };
    match typed_extra {
        Some(typed) => {
            render_with(
                context,
                Some(message),
                &[],
                None,
                None,
                Some(TAB_MORE),
                Some(typed),
            )
            .await
        }
        None => render(context, Some(message), &[], None).await,
    }
}

/// Why Caddy didn't take its settings, and its own words for it. Nothing when
/// it did.
pub(super) fn refused_by_caddy(outcome: SendOutcome) -> Option<(Text, Option<String>)> {
    let important = |text: Text, detail: Option<String>| Some((text, detail));
    match outcome {
        SendOutcome::Sent | SendOutcome::WrittenRestartNeeded => None,
        SendOutcome::NoDomain => important(Text::CaddyNeedsDomainFirst, None),
        SendOutcome::NoImportLine => important(Text::CaddyNoImportLine, None),
        SendOutcome::CaddyfileUnreadable(detail) => {
            important(Text::CaddyCaddyfileUnreadable, Some(detail))
        }
        SendOutcome::CouldNotWrite(detail) => important(Text::CaddyCouldNotWrite, Some(detail)),
        SendOutcome::AddressTaken(site) => important(Text::CaddyAddressTaken, Some(site)),
        SendOutcome::Caddy(AdminError::Unreachable { why, detail }) => {
            important(unreachable_words(why), Some(detail))
        }
        SendOutcome::Caddy(AdminError::Refused(detail)) => {
            important(Text::CaddyRefused, Some(detail))
        }
        SendOutcome::CaddyAndPutBack(refused, problem) => important(
            Text::CaddyRefusedAndPutBackFailed,
            Some(format!("{refused}\n{problem}")),
        ),
        SendOutcome::UpstreamProtected(app) => important(Text::CaddyUpstreamProtected, Some(app)),
    }
}

/// `POST /admin/caddy/online`.
pub async fn go_online(
    who: crate::auth::TwoStepAdminSession,
    HighRisk(posted): HighRisk,
) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    let state = &context.state;
    let traefik = match state.traefik.is_on().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    // Traefik has to take Bottleship's file now, for the address as it is now:
    // what it took once may be for another, and Traefik may be stopped.
    let mut at = None;
    if traefik {
        match state.auth.exposure().await {
            Err(error) => return server_error(error),
            Ok(Exposure::Online) => return redirect("/admin/caddy?notice=already_online"),
            Ok(Exposure::HomeNetworkOnly) => {}
        }
        at = match state.traefik.answers_at(now()).await {
            Err(error) => return server_error(error),
            Ok(at) => at,
        };
    }
    // After that, which takes a while: the address may have changed.
    let settings = match state.caddy.settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings,
    };
    // Ready: Caddy accepted Bottleship's file for this domain, or (for nginx,
    // which Bottleship doesn't drive) a proxy has already passed a visitor to
    // Bottleship with the key since Bottleship started.
    let ready = if traefik {
        at.is_some() && at == settings.domain
    } else {
        settings.sent || state.caddy.last_seen().is_some()
    };
    let (Some(domain), true) = (settings.domain.clone(), ready) else {
        let message = Message {
            kind: NoticeKind::Important,
            text: if traefik {
                Text::TraefikBeforeOnline
            } else {
                Text::CaddySendBeforeOnline
            },
            detail: None,
        };
        return render(&context, Some(message), &[], None).await;
    };
    match state.auth.exposure().await {
        Err(error) => return server_error(error),
        Ok(Exposure::Online) => {
            return redirect("/admin/caddy?notice=already_online");
        }
        Ok(Exposure::HomeNetworkOnly) => {}
    }
    // Caddy makes its own certificates, for the tunnel: before that is
    // connected no browser would let anyone in, the owner neither. The steps
    // check it (#632).
    match state.db.read(crate::caddy::own_certificate).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(true) if !traefik => {
            return redirect(
                &[super::common::ADMIN_CLOUDFLARE_ONLINE, "?notice=use_steps"].concat(),
            );
        }
        Ok(_) => {}
    }
    match state
        .auth
        .go_online(&who, &domain, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Err(_missing)) => {
            let message = Message {
                kind: NoticeKind::Important,
                text: Text::CaddyEveryAdminNeedsTwoFactor,
                detail: None,
            };
            render(&context, Some(message), &[], None).await
        }
        // This browser reached Bottleship directly, which Bottleship no longer answers.
        // Say where it is now, rather than sending it to a page that would
        // refuse it.
        Ok(Ok(())) => {
            let ui = Ui::current();
            let address = format!("https://{domain}/admin");
            let main = html! {
                h1 { (ui.t(Text::CaddyNowOnlineTitle)) }
                (notice(&ui, NoticeKind::Done, Text::CaddyNowOnline))
                p { a href=(address) { (address) } }
                p { (ui.t(Text::CaddyWayBackCommand)) }
                pre.config-text tabindex="0" { code { (crate::caddy::OFFLINE_COMMAND) } }
            };
            page(&ui, Text::CaddyNowOnlineTitle, false, main)
        }
    }
}

/// `POST /admin/caddy/offline`.
pub async fn go_offline(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    if let Err(error) = context
        .state
        .auth
        .go_home_network_only(&who, context.from, now())
        .await
    {
        return server_error(error);
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::CaddyNowHomeTitle)) }
        (notice(&ui, NoticeKind::Done, Text::CaddyNowHome))
    };
    page(&ui, Text::CaddyNowHomeTitle, false, main)
}

/// The Proxy page's tabs (design critique 2026-11-28: eleven sections on
/// one page). Each is an address, so they need no script.
const TAB_SETUP: &str = "/admin/caddy";
const TAB_HOME: &str = "/admin/caddy?tab=home";
const TAB_CHECKS: &str = "/admin/caddy?tab=checks";
const TAB_MORE: &str = "/admin/caddy?tab=more";
const PROXY_TABS: [(&str, Text); 4] = [
    (TAB_SETUP, Text::CaddyTabSetup),
    (TAB_HOME, Text::CaddyTabHome),
    (TAB_CHECKS, Text::CaddyTabChecks),
    (TAB_MORE, Text::CaddyTabMore),
];

/// The tab to show: the one asked for, else the one the form just used
/// (its notice says which), else Set up.
fn proxy_tab(context: &Context, pihole_problem: bool) -> &'static str {
    if pihole_problem {
        return TAB_MORE;
    }
    match context.query.get("tab") {
        Some("home") => return TAB_HOME,
        Some("checks") => return TAB_CHECKS,
        Some("more") => return TAB_MORE,
        _ => {}
    }
    match context.query.get("notice") {
        Some("admin_home_only" | "strict_limits" | "check_outside_first" | "check_forgotten") => {
            TAB_HOME
        }
        Some(
            "pihole_saved" | "pihole_removed" | "new_key_sent" | "new_key_written"
            | "new_key_traefik" | "access_log",
        ) => TAB_MORE,
        _ => TAB_SETUP,
    }
}

async fn render(
    context: &Context,
    message: Option<Message>,
    problems: &[Problem],
    typed_domain: Option<&str>,
) -> Response {
    render_with(context, message, problems, typed_domain, None, None, None).await
}

/// The page with Traefik picked and this as its card, after a form there.
pub(super) async fn with_traefik(context: &Context, card: Markup) -> Response {
    render_answer(
        context,
        Answer {
            traefik: Some(card),
            tab: Some(TAB_SETUP),
            ..Answer::default()
        },
    )
    .await
}

async fn render_with(
    context: &Context,
    message: Option<Message>,
    problems: &[Problem],
    typed_domain: Option<&str>,
    pihole_problem: Option<(&str, Text)>,
    tab: Option<&'static str>,
    typed_extra: Option<&str>,
) -> Response {
    render_answer(
        context,
        Answer {
            message,
            problems,
            typed_domain,
            pihole_problem,
            tab,
            typed_extra,
            traefik: None,
        },
    )
    .await
}

/// What a form has to say on the page that answers it.
#[derive(Default)]
struct Answer<'a> {
    message: Option<Message>,
    problems: &'a [Problem],
    typed_domain: Option<&'a str>,
    pihole_problem: Option<(&'a str, Text)>,
    /// The tab to show when the answer belongs to one (a form that answers
    /// with a page, not a redirect); `None`: from the address.
    tab: Option<&'static str>,
    /// What was typed in the extra-lines box, kept when the answer is a
    /// refusal; `None`: the saved lines.
    typed_extra: Option<&'a str>,
    /// Traefik's card, in place of what the page would say itself.
    traefik: Option<Markup>,
}

async fn render_answer(context: &Context, answer: Answer<'_>) -> Response {
    let Answer {
        message,
        problems,
        typed_domain,
        pihole_problem,
        tab,
        typed_extra,
        traefik: traefik_card,
    } = answer;
    let mut ui = Ui::current();
    // Traefik picked: the words are about Traefik before it is in use, too.
    let traefik_on = ui.traefik;
    if traefik_on && let Err(error) = context.state.traefik.catch_up_first(now()).await {
        return server_error(error);
    }
    let traefik_has_all = traefik_on
        && match context.state.traefik.has_all().await {
            Err(error) => return server_error(error),
            Ok(all) => all,
        };
    ui.traefik = match super::admin_traefik::picked(context).await {
        Err(error) => return server_error(error),
        Ok(picked) => picked || traefik_card.is_some(),
    };
    let ui = ui;
    let names = match super::admin_caddyfile::Names::read(context, &ui).await {
        Err(error) => return server_error(error),
        Ok(names) => names,
    };
    let state = &context.state;
    let two_step = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    let owner = match &context.session {
        Some(session) => is_owner(context, session.account_id()).await,
        None => false,
    };
    // Co-Admins see the proxy but don't change it (#209).
    let can_change = two_step && owner;
    let (exposure, settings) = match (state.auth.exposure().await, state.caddy.settings().await) {
        (Ok(exposure), Ok(settings)) => (exposure, settings),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let look = state.caddy.look().await;
    let adds_found = match state.caddy.adds_found().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    let strict_limits = match state.caddy.strict_account_limits().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    let (admin_home_only, home_trust, front_proxy_expected) =
        match state.caddy.gate_settings().await {
            Err(error) => return server_error(error),
            Ok(gate) => (
                gate.admin_home_only,
                gate.home_trust,
                gate.front_proxy_expected,
            ),
        };
    let edge_events = match state.caddy.edge_events().await {
        Err(error) => return server_error(error),
        Ok(events) => events,
    };
    let self_test = match state.caddy.self_test_report().await {
        Err(error) => return server_error(error),
        Ok(report) => report,
    };
    let pihole = match state.caddy.pihole_settings().await {
        Err(error) => return server_error(error),
        Ok(pihole) => pihole,
    };
    let access_log_on = match state.caddy.access_log_on().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    let safety_headers_on = match state.caddy.security_headers_on().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    let own_extra_saved = match state.caddy.own_extra().await {
        Err(error) => return server_error(error),
        Ok(text) => text,
    };
    let tunnel_on = match state.caddy.tunnel_peer().await {
        Err(error) => return server_error(error),
        Ok(peer) => peer,
    };
    let tunnel_seen = state.caddy.tunnel_tally(now());
    let tunnel_own = tunnel_seen
        .iter()
        .map(|(address, _)| *address)
        .find(|address| !state.caddy.tunnel_address_shared(*address));
    let tunnel_shared = tunnel_on.is_some_and(|peer| state.caddy.tunnel_address_shared(peer));
    let recent = state.caddy.recent_visits();
    let paths = state.caddy.paths();
    let import_line = paths.import_line();
    let domain_value = typed_domain
        .map(str::to_string)
        .or_else(|| settings.domain.clone())
        .unwrap_or_default();
    let domain_problem = problems
        .iter()
        .find(|problem| problem.field == "domain")
        .map(|problem| problem.text);
    let has_line = look
        .caddyfile
        .as_ref()
        .is_ok_and(|reading| reading.imports_exactly(&paths.import_pattern()));
    let relative = look
        .caddyfile
        .as_ref()
        .map(|reading| reading.relative_file_imports().join("\n"))
        .unwrap_or_default();
    let online = exposure == Exposure::Online;
    let tab = tab.unwrap_or_else(|| proxy_tab(context, pihole_problem.is_some()));

    let domain_form = [
        ADMIN_CADDY_DOMAIN,
        if ui.traefik { "?proxy=traefik" } else { "" },
    ]
    .concat();
    let domain_part = html! {
        @if can_change {
            form method="post" action=(domain_form) novalidate {
                (text_field(&ui, &TextField {
                    name: "domain",
                    label: Text::CaddyDomainLabel,
                    hint: Some(Text::CaddyDomainHint),
                    value: &domain_value,
                    problem: domain_problem,
                    autocomplete: "off",
                    input: InputKind::Code,
                }))
                (submit_button(&ui, Text::CaddyDomainButton))
            }
        } @else {
            (fact(&ui, Text::CaddyDomainLabel, settings.domain.as_deref().unwrap_or(&ui.t(Text::NotSetYet))))
            @if !two_step {
                (crate::web::ui::locked_tag(&ui))
            } @else {
                p.hint { (ui.t(Text::OwnerOnlyHint)) }
            }
        }
    };
    let seen_part = html! {
        @if !online {
            @match state.caddy.last_seen() {
                Some(at) => {
                    @let when = crate::web::clock::Moment::in_zone(at, &ui.time_zone);
                    dl {
                        dt { (ui.t(Text::CaddySeenVisitor)) }
                        dd { time datetime=(when.machine) { (when.shown) } }
                    }
                }
                None => p { (ui.t(Text::CaddyNotSeenVisitor)) },
            }
        }
    };
    let online_part = html! {
        @if online {
            p { (ui.t(Text::CaddyGoingBackIntro)) }
            @if can_change {
                form method="post" action=(ADMIN_CADDY_OFFLINE) {
                    (secondary_button(&ui, Text::CaddyOfflineButton, None))
                }
            }
        } @else {
            p { (ui.t(Text::CaddyOnlineIntro)) }
            @if !ui.traefik { p { a href=(crate::web::pages::common::ADMIN_CLOUDFLARE_ONLINE) { (crate::cloudflare::words::PROXY_LINK) } } }
            @if traefik_on && !traefik_has_all {
                // Not twice, when that was just the answer.
                @if !matches!(&message, Some(said) if matches!(said.text, Text::TraefikBeforeOnline)) {
                    p { (ui.t(Text::TraefikBeforeOnline)) }
                }
            } @else if !traefik_on && (ui.traefik || (!settings.sent && state.caddy.last_seen().is_none())) {
                p { (ui.t(Text::CaddySendBeforeOnline)) }
            } @else if can_change {
                form method="post" action=(ADMIN_CADDY_ONLINE) {
                    (submit_button(&ui, Text::CaddyOnlineButton))
                }
            }
        }
        details {
            summary { (ui.t(Text::CaddyWayBackSummary)) }
            p { (ui.t(Text::CaddyWayBackCommand)) }
            pre.config-text tabindex="0" { code { (crate::caddy::OFFLINE_COMMAND) } }
            p { (ui.t(Text::CaddyWayBackContainer)) }
            pre.config-text tabindex="0" { code { (crate::caddy::OFFLINE_COMMAND_CONTAINER) } }
        }
    };

    // Someone in the middle of the steps keeps seeing them.
    let by_hand_open = message.is_some() || !problems.is_empty() || settings.domain.is_some();
    let steps = html! {
        // The four steps as cards that say whether each is done (#201).
        ol.steps {
        li.card.step {
        (step_head(&ui, Text::CaddyStepLineHeading, has_line))
        p { (ui.t(Text::CaddyStepLineIntro)) }
        pre.config-text tabindex="0" { code { (import_line) } }
        (fact(&ui, Text::CaddyCaddyfileAt, &paths.caddyfile.display().to_string()))
        @match &look.caddyfile {
            Err(detail) => {
                (notice(&ui, NoticeKind::Important, Text::CaddyCaddyfileUnreadable))
                pre.config-text tabindex="0" { code { (detail) } }
            }
            Ok(_) if has_line => (notice(&ui, NoticeKind::Done, Text::CaddyHasImportLine)),
            Ok(_) => (notice(&ui, NoticeKind::Important, Text::CaddyNoImportLine)),
        }
        @if !relative.is_empty() {
            (notice(&ui, NoticeKind::Important, Text::CaddyRelativeImports))
            pre.config-text tabindex="0" { code { (relative) } }
        }
        // A hint, not a second instruction after "Done" (#234).
        p.hint { (ui.t(Text::CaddyReloadOnce)) }
        }

        li.card.step {
        (step_head(&ui, Text::CaddyStepDomainHeading, settings.domain.is_some()))
        (domain_part)
        }

        li.card.step {
        (step_head(&ui, Text::CaddyStepSendHeading, settings.sent))
        p { (ui.t(Text::CaddyStepSendIntro)) }
        dl {
            dt { (ui.t(Text::CaddyFolderLabel)) }
            dd { code { (paths.folder.display().to_string()) } }
            dt { (ui.t(Text::CaddyAdminAt)) }
            dd { code { (paths.admin.to_string()) } }
        }
        @match &look.reachable {
            // A fact, not a green "Done" inside a step still "To do" (#234).
            Ok(()) => p { (ui.t(Text::CaddyReachable)) },
            Err(error) => {
                @let words = match error {
                    AdminError::Unreachable { why, .. } => unreachable_words(*why),
                    AdminError::Refused(_) => Text::CaddyUnreachable,
                };
                (notice(&ui, NoticeKind::Important, words))
                (crate::web::ui::server_answer(&ui, &error.to_string()))
            }
        }
        @if look.out_of_date {
            (notice(&ui, NoticeKind::Important, Text::CaddyOutOfDate))
        }
        @if settings.sent {
            (notice(&ui, NoticeKind::Done, Text::CaddySentForThisDomain))
        } @else if settings.domain.is_some() {
            (notice(&ui, NoticeKind::Important, Text::CaddyNotSentForThisDomain))
        }
        @if two_step {
            form method="post" action=(ADMIN_CADDY_SEND) {
                (submit_button(&ui, Text::CaddySendButton))
            }
            details {
                summary { (ui.t(Text::CaddyWriteOnlySummary)) }
                p { (ui.t(Text::CaddyWriteOnlyIntro)) }
                form method="post" action=(ADMIN_CADDY_WRITE_ONLY) {
                    (secondary_button(&ui, Text::CaddyWriteOnlyButton, None))
                }
            }
        }
        @if let Some(snippet) = &look.snippet {
            details {
                summary { (ui.t(Text::CaddySnippetSummary)) }
                pre.config-text tabindex="0" { code { (crate::caddy::hide_key(snippet)) } }
            }
        }
        (seen_part)
        }

        li.card.step {
        (step_head(&ui, Text::CaddyStepOnlineHeading, online))
        (online_part)
        }
        }
    };
    let caddy_hosts = super::admin_import_host::caddy_rows(context).await;
    let traefik_side = match traefik_card {
        Some(card) => card,
        None if ui.traefik && tab == TAB_SETUP => {
            let side = super::admin_traefik::side(context, self_test.as_ref(), online, can_change);
            match side.await {
                Err(error) => return server_error(error),
                Ok(side) => side,
            }
        }
        None => html! {},
    };
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::CaddyTitle), crate::web::ui::PageHead::lead(crate::traefik::words::LEAD).more(ui.t(Text::CaddyNeverNeedsBottleship))))
        @if let Some(message) = &message {
            (notice(&ui, message.kind, message.text))
            @if let Some(detail) = &message.detail {
                p { (ui.t(Text::CaddyDetailLabel)) }
                pre.config-text tabindex="0" { code { (detail) } }
                @if crate::caddy::cannot_reload_at_all(detail) {
                    p { (ui.t(Text::CaddyCantReloadAtAll)) }
                }
            }
        }
        (notice(&ui, NoticeKind::Important, Text::CaddyLoginGateFailsClosed))
        @if online && !admin_home_only {
            p.hint #admin-home-only-suggestion {
                (ui.t(Text::AdminHomeOnlySuggestion)) (' ')
                a href="/admin/caddy?tab=home#admin-home-only-heading" { (ui.t(Text::AdminHomeOnlySuggestionLink)) }
            }
        }
        @if !two_step {
            (crate::web::ui::two_factor_gate(&ui, Text::CaddyNeedsTwoStep))
        } @else if !owner {
            p.hint { (ui.t(Text::OwnerOnlyHint)) }
        }

        @if !ui.traefik { (super::admin_import_caddy::on_proxy(&ui, caddy_hosts)) }

        (crate::web::ui::tabs(&ui, Text::CaddyTabsLabel, &PROXY_TABS, tab))
        @if tab == TAB_SETUP {
        (super::admin_traefik::which(ui.traefik))
        (traefik_side)
        @if ui.traefik {
            (crate::web::ui::section_titled("traefik-domain", crate::traefik::words::DOMAIN, None, domain_part.clone()))
            (crate::web::ui::section_titled("traefik-online", crate::traefik::words::ONLINE, None, html! { (seen_part) (online_part) }))
        }
        (crate::web::ui::section(&ui, "where-now", Text::CaddyWhereNowHeading, None, html! {
        @match (&settings.domain, online) {
            (Some(domain), true) => {
                @let address = format!("https://{domain}/");
                dl {
                    dt { (ui.t(Text::CaddyStateOnline)) }
                    dd { a href=(address) { (address) } }
                }
            }
            _ => p { (ui.t(Text::CaddyStateHome)) }
        }
        }))

        @if !ui.traefik { (set_up_by_hand(&ui, has_line && look.reachable.is_ok(), by_hand_open, &steps)) }
        }

        @if tab == TAB_HOME {
        (home_trust_section(&ui, &home_trust, &recent, can_change))

        (crate::web::ui::section(&ui, "admin-home-only-heading", Text::CaddyAdminHomeOnlyHeading, Some(html! { (ui.t(Text::CaddyAdminHomeOnlyIntro)) }), html! {
        @if !matches!(home_trust, HomeTrust::Trusted { .. }) {
            (notice(&ui, NoticeKind::Important, Text::CaddyAdminHomeOnlyNeedsCheck))
        }
        @if can_change {
            form method="post" action=(ADMIN_CADDY_ADMIN_HOME_ONLY) {
                div.choice {
                    input type="checkbox" id="admin_home_only" name="admin_home_only" value="1" checked[admin_home_only];
                    label for="admin_home_only" { (ui.t(Text::CaddyAdminHomeOnlyLabel)) }
                }
                (submit_button(&ui, Text::CaddyAdminHomeOnlySave))
            }
        }
        }))

        (crate::web::ui::section(&ui, "strict-limits-heading", Text::CaddyStrictLimitsHeading, Some(html! { (ui.t(Text::CaddyStrictLimitsIntro)) }), html! {
        @if can_change {
            form method="post" action=(ADMIN_CADDY_STRICT_LIMITS) {
                div.choice {
                    input type="checkbox" id="strict_account_limits" name="strict_account_limits" value="1" checked[strict_limits];
                    label for="strict_account_limits" { (ui.t(Text::CaddyStrictLimitsLabel)) }
                }
                (submit_button(&ui, Text::CaddyStrictLimitsSave))
            }
        }
        }))

        }

        @if tab == TAB_CHECKS {
        (crate::web::pages::admin_edge::caddy_section(&ui, &edge_events, front_proxy_expected, can_change))
        (crate::web::pages::admin_edge::self_test_section(&ui, self_test.as_ref(), online, can_change))
        }

        // Less often needed: its own tab (design critique 2026-11-28; it
        // was a fold at the bottom, #201).
        @if tab == TAB_MORE {
        section.card.advanced {
            @if !ui.traefik {
            h2 id="existing-heading" { (ui.t(Text::CaddyExistingHeading)) }
            p { (ui.t(Text::CaddyExistingIntro)) }
            (existing_apps(&ui, &look, &names))
            (super::admin_caddyfile::found_section(&ui, adds_found, can_change && owner))
            }
            @if can_change && (settings.sent || traefik_on) {
                (key_section(&ui))
            }
            @if !ui.traefik && can_change && settings.domain.is_some() {
                (access_log_section(&ui, access_log_on, &paths.access_log))
            }
            @if !ui.traefik && can_change && settings.domain.is_some() {
                (safety_headers_section(&ui, safety_headers_on))
            }
            @if !ui.traefik && can_change && settings.domain.is_some() {
                (own_extra_section(&ui, typed_extra.unwrap_or(&own_extra_saved)))
            }
            @if !ui.traefik && can_change && settings.domain.is_some() {
                (tunnel_section(&ui, tunnel_on, tunnel_shared, &tunnel_seen, tunnel_own))
            }
            @if !ui.traefik && can_change && settings.domain.is_some() {
                (pihole_section(&ui, &pihole, state.caddy.suggested_caddy_address(), pihole_problem))
            }
            h2 { (ui.t(Text::OtherProxiesHeading)) }
            p { (ui.t(Text::OtherProxiesIntro)) }
            @if can_change {
                p { a href=(ADMIN_CADDY_OTHER_PROXIES) { (ui.t(Text::OtherProxiesLink)) } }
            } @else {
                p { (ui.t(Text::OtherProxiesNeedsTwoFactor)) }
            }
        }
        }
    };
    page(&ui, Text::CaddyTitle, !problems.is_empty(), main)
}

/// A label and a value to copy or check, such as a file's path.
/// A step's heading and whether it is done, in words and not only colour.
/// What to do about not reaching Caddy.
fn unreachable_words(why: crate::caddy::admin::Why) -> Text {
    use crate::caddy::admin::Why;
    match why {
        Why::NoSocket => Text::CaddyUnreachableNoSocket,
        Why::NotAllowed => Text::CaddyUnreachableNotAllowed,
        Why::NothingThere => Text::CaddyUnreachableNothingThere,
        Why::Slow => Text::CaddyUnreachableSlow,
        Why::Other => Text::CaddyUnreachable,
    }
}

/// The setup script, for either proxy.
pub(super) fn one_command(ui: &Ui, intro: &str, beside_others: bool) -> Markup {
    html! {
        section.card.part[beside_others] {
            h2 { (ui.t(Text::CaddySetupHeading)) }
            p { (intro) }
            pre.config-text tabindex="0" { code { (crate::caddy::SETUP_COMMAND) } }
            p.hint { (ui.t(Text::CaddySetupDocker)) }
        }
    }
}

/// The steps, folded under the setup command until Caddy is connected.
fn set_up_by_hand(ui: &Ui, connected: bool, open: bool, steps: &Markup) -> Markup {
    if connected {
        return steps.clone();
    }
    html! {
        (one_command(ui, &ui.t(Text::CaddySetupIntro), false))
        details.add-form open[open] {
            summary { (ui.t(Text::CaddySetupByHand)) }
            (steps)
        }
    }
}

fn step_head(ui: &Ui, heading: Text, done: bool) -> Markup {
    html! {
        div.step-head {
            h2 { (ui.t(heading)) }
            @if done {
                span.status-light.status-up { (ui.t(Text::StepDone)) }
            } @else {
                span.status-light { (ui.t(Text::StepToDo)) }
            }
        }
    }
}

fn fact(ui: &Ui, label: Text, value: &str) -> Markup {
    html! {
        dl {
            dt { (ui.t(label)) }
            dd { code { (value) } }
        }
    }
}

fn existing_apps(
    ui: &Ui,
    look: &crate::caddy::Look,
    names: &super::admin_caddyfile::Names,
) -> Markup {
    let sites = look
        .caddyfile
        .as_ref()
        .map(|reading| reading.sites.as_slice())
        .unwrap_or_default();
    html! {
        @if sites.is_empty() {
            p { (ui.t(Text::CaddyNoExistingApps)) }
        } @else {
            (table_box("existing-heading", html! {
                table.stack {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::CaddyExistingApp)) }
                            th scope="col" { (ui.t(Text::CaddyExistingAddress)) }
                            th scope="col" { (ui.t(Text::CaddyExistingSendsTo)) }
                            th scope="col" { (ui.t(Text::AppCaddyColumn)) }
                        }
                    }
                    tbody {
                        @for site in sites {
                            tr {
                                th scope="row" { (names.cell(&site.addresses)) }
                                td data-label=(ui.t(Text::CaddyExistingAddress)) { @for address in &site.addresses { (address) br; } }
                                td data-label=(ui.t(Text::CaddyExistingSendsTo)) {
                                    @if site.sends_to.is_empty() {
                                        (ui.t(Text::CaddyExistingNotAnApp))
                                    } @else {
                                        @for upstream in &site.sends_to { (upstream) br; }
                                    }
                                }
                                td.cell-words data-label=(ui.t(Text::AppCaddyColumn)) {
                                    @if site.gated {
                                        (ui.t(Text::CaddyExistingGated))
                                    } @else if let Some(address) = site.addresses.first().filter(|_| !site.sends_to.is_empty()) {
                                        span.status-light.status-down { (ui.t(Text::OpenAppMarker)) }
                                        br;
                                        // Only the address: the app's block stays in the
                                        // owner's Caddyfile, which Bottleship never changes.
                                        @let address = address.trim_start_matches("https://");
                                        a href=(format!("{}?kind=app&address={}", crate::web::pages::common::ADMIN_SUBDOMAIN_NEW, crate::web::form::percent_encode(address))) {
                                            (ui.t(Text::CaddyGateExisting))
                                            (crate::web::ui::screen_reader_context(ui, Text::CaddyExistingAddress, address))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }))
        }
    }
}
