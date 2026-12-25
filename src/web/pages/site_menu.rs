//! The websites menu, as visitors see it (roadmap step 8, f25), and Bottleship's
//! side of letting a signed-in person into a private website.
//!
//! Anyone may open these addresses, so they are public routes; what each
//! visitor is shown comes from the one access check
//! ([`crate::access::may_see`]). A website someone may not open is answered
//! exactly as one that doesn't exist.

use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use maud::html;

use crate::auth::session_fingerprint;
use crate::sites::SiteId;
use crate::web::Context;
use crate::web::hosted::PASS_PATH;
use crate::web::now;
use crate::web::pages::common::{SITES_MENU, server_error, sign_in_then, site_url, with_status};
use crate::web::text::Text;
use crate::web::ui::{Ui, page};

/// `GET /sites`: the websites this visitor may open, in the admin's order.
pub async fn show(context: Context) -> Response {
    let sites = context.state.sites();
    let viewer = match sites.viewer_for(context.session.as_ref()).await {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let entries = match sites.menu(&viewer).await {
        Err(error) => return server_error(error),
        Ok(entries) => entries,
    };
    let mut links = Vec::with_capacity(entries.len());
    for entry in &entries {
        links.push((
            site_url(&context, &entry.address).await,
            entry.address.clone(),
        ));
    }

    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::MenuTitle)) }
        @if links.is_empty() {
            p { (ui.t(Text::MenuEmpty)) }
        } @else {
            p { (ui.t(Text::MenuIntro)) }
            ul {
                @for (link, address) in &links {
                    li { a href=(link) { (address) } }
                }
            }
        }
    };
    page(&ui, Text::MenuTitle, false, main)
}

/// `GET /sites/enter?site=3&path=/about/`: a private website sent the
/// visitor here. If their Bottleship login may open it, they go back with a
/// one-time ticket; otherwise they are told to sign in, or that there is no
/// such website for them.
pub async fn enter(context: Context, headers: axum::http::HeaderMap) -> Response {
    // Only a real visit (a link followed, an address typed), never a
    // script on another site asking quietly in the background.
    if headers
        .get("sec-fetch-mode")
        .and_then(|mode| mode.to_str().ok())
        .is_some_and(|mode| mode != "navigate")
    {
        return not_found();
    }
    let Some(site) = context
        .query
        .get("site")
        .and_then(|id| id.parse::<i64>().ok())
        .map(SiteId::new)
    else {
        return not_found();
    };
    let (Some(session), Some(token)) = (context.session.as_ref(), context.token.as_ref()) else {
        // Sign in, then come straight back here, which carries on to the
        // website.
        return crate::web::pages::common::redirect(&sign_in_then(&Ui::current().here));
    };

    let sites = context.state.sites();
    let viewer = match sites.viewer_for(Some(session)).await {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let address = match sites.may_open(site, &viewer).await {
        Err(error) => return server_error(error),
        Ok(None) => return not_found(),
        Ok(Some(address)) => address,
    };
    let path = context.query.get("path").unwrap_or("/").to_string();
    let base = site_url(&context, &address).await;
    let base = base.trim_end_matches('/');
    let to = match context
        .query
        .get(crate::web::bind::MARK)
        .and_then(crate::web::bind::read_mark)
    {
        // No mark from the website's address (an old or hand-made link):
        // go to the website, which gives this browser its value and comes
        // back here with the mark. A ticket without one would work in any
        // browser it was sent to.
        None => format!("{base}{}", crate::sites::visitors::safe_return_path(&path)),
        Some(mark) => {
            let ticket = match sites
                .issue_ticket(site, session_fingerprint(token.as_str()), path, mark, now())
                .await
            {
                Err(error) => return server_error(error),
                Ok(ticket) => ticket,
            };
            format!("{base}{}?ticket={ticket}", PASS_PATH)
        }
    };
    // Not a redirect: after the sign-in form, browsers apply Bottleship's
    // `form-action 'self'` rule to every redirect that follows, so a
    // redirect to the website's address would be silently blocked (found
    // for apps in Chromium and Firefox, 2026-11-13; see `gate_continue`). A
    // page that moves on by itself is a new navigation; the link is there
    // if it doesn't.
    let Ok(refresh) = HeaderValue::from_str(&format!("0;url={to}")) else {
        return not_found();
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::SiteContinueTitle)) }
        p { a href=(to) { (ui.t(Text::SiteContinueLink)) } }
    };
    let mut response = page(&ui, Text::SiteContinueTitle, false, main);
    let headers = response.headers_mut();
    headers.insert(axum::http::HeaderName::from_static("refresh"), refresh);
    // The ticket is in the page: never kept by the browser or passed on.
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    headers.insert(
        axum::http::header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

fn not_found() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::SiteNotFoundTitle)) }
        p { (ui.t(Text::SiteNotFoundBody)) }
        p { a href=(SITES_MENU) { (ui.t(Text::NavSubdomains)) } }
    };
    with_status(
        StatusCode::NOT_FOUND,
        page(&ui, Text::SiteNotFoundTitle, false, main),
    )
}
