//! Signing in on another site's domain (step 48d).
//!
//! People sign in only on the main domain. Another site's domain never sees
//! the main login cookie, so, as for private websites (see
//! [`crate::sites::visitors`]):
//!
//! 1. "Sign in" on the other domain gives the browser a random value (see
//!    [`crate::web::bind`]) and sends it to the main domain with the value's
//!    fingerprint.
//! 2. The main domain, where the person is signed in (or signs in first),
//!    hands back a one-time ticket: one minute, this site, this browser.
//! 3. The other domain swaps the ticket at `/.bottleship/pass` for a pass
//!    cookie of its own, tied to the main login. Signing out there, or the
//!    login running out, ends it.
//!
//! The pass only ever tells the other domain *who* is visiting, for the
//! pages a site shows to signed-in people. Settings, accounts and signing
//! out stay on the main domain.

use axum::http::header::{CACHE_CONTROL, LOCATION, REFERRER_POLICY, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::html;

use crate::auth::{AuthError, Exposure, SESSION_MAX_SECONDS, Session, session_fingerprint};
use crate::hub_site::HubSiteId;
use crate::web::hosted::{PASS_PATH, cookie_value};
use crate::web::pages::common::{HUB_SITE_ENTER, server_error, sign_in_then, with_status};
use crate::web::text::Text;
use crate::web::ui::{Ui, page};
use crate::web::{AppState, Context, log_problem, now};

/// The pass cookie on another site's domain. Other domains are only ever
/// served online, over https, so it always has the `__Host-` prefix: only
/// this exact domain, only over https, for the whole site.
pub const PASS_COOKIE: &str = "__Host-bottleship_hub_pass";

/// What a browser that blocks the cookie is told.
const COOKIE_BLOCKED: &str = "Your browser blocked this site's sign-in cookie, so you can't be signed in here. Allow cookies for this site's address, then try again.";

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "This site can't answer right now. Try again in a moment.",
    )
        .into_response()
}

fn no_store(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response
}

/// The main domain's login behind this browser's pass on `site`, if the
/// pass is good and the login is still live.
pub async fn session_on_site(
    state: &AppState,
    site: HubSiteId,
    headers: &HeaderMap,
) -> Result<Option<Session>, AuthError> {
    let Some(pass) = cookie_value(headers, PASS_COOKIE) else {
        return Ok(None);
    };
    let at = now();
    let Some(login) = state.hub_sites().pass_login(site, &pass, at).await? else {
        return Ok(None);
    };
    state.auth.session_for_fingerprint(login, at).await
}

/// "Sign in" on another site's domain: to the main domain, carrying where
/// to come back to and the mark of this browser's value.
pub fn to_main(site: HubSiteId, main_domain: &str, back_to: &str, headers: &HeaderMap) -> Response {
    let (value, new_cookie) = match crate::web::bind::value_for(headers, Exposure::Online) {
        Ok(found) => found,
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
    };
    let to = format!(
        "https://{main_domain}{HUB_SITE_ENTER}?site={}&path={}&{}={}",
        site.get(),
        crate::web::form::percent_encode(&crate::sites::visitors::safe_return_path(back_to)),
        crate::web::bind::MARK,
        crate::web::bind::mark_of(&value),
    );
    let Ok(to) = HeaderValue::from_str(&to) else {
        return unavailable();
    };
    let mut response = (StatusCode::SEE_OTHER, [(LOCATION, to)]).into_response();
    if let Some(cookie) = new_cookie.and_then(|cookie| HeaderValue::from_str(&cookie).ok()) {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    no_store(response)
}

/// `/.bottleship/pass?ticket=...` on another site's domain: swaps the main
/// domain's ticket for this domain's pass cookie, then on to where the
/// visitor was going.
pub async fn take_ticket(
    state: &AppState,
    site: HubSiteId,
    main_domain: &str,
    query: Option<&str>,
    headers: &HeaderMap,
) -> Response {
    let answers = crate::web::form::FormAnswers::parse(query.unwrap_or(""));
    let ticket = answers.get("ticket").unwrap_or_default().to_string();
    let browser = crate::web::bind::from_cookies(headers, Exposure::Online);
    if browser.is_none() {
        // The value given before the hop didn't come back: this browser
        // blocks cookies here. Going round again would never end.
        return no_store((StatusCode::FORBIDDEN, COOKIE_BLOCKED).into_response());
    }
    let pass = match state
        .hub_sites()
        .redeem_pass_ticket(site, &ticket, browser, now())
        .await
    {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        // Run out, used, or made for another browser: through the main
        // domain again for a ticket of this visitor's own.
        Ok(None) => return to_main(site, main_domain, "/", headers),
        Ok(Some(pass)) => pass,
    };
    let cookie = format!(
        "{PASS_COOKIE}={}; Path=/; Max-Age={SESSION_MAX_SECONDS}; HttpOnly; SameSite=Lax; Secure",
        pass.token
    );
    let (Ok(cookie), Ok(to)) = (
        HeaderValue::from_str(&cookie),
        HeaderValue::from_str(&pass.return_path),
    ) else {
        return unavailable();
    };
    no_store(
        (
            StatusCode::SEE_OTHER,
            [(SET_COOKIE, cookie), (LOCATION, to)],
        )
            .into_response(),
    )
}

/// `GET /sites/hub-enter` on the main domain: gives a signed-in person a
/// one-time ticket into another site of this Bottleship (signing in first
/// if need be), and sends them there.
pub async fn enter(context: Context, headers: HeaderMap) -> Response {
    // Only a real visit (a link followed), never a script on another site
    // asking quietly in the background.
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
        .map(HubSiteId)
        .filter(|site| *site != HubSiteId::MAIN)
    else {
        return not_found();
    };
    let Some(mark) = context
        .query
        .get(crate::web::bind::MARK)
        .and_then(crate::web::bind::read_mark)
    else {
        // A ticket without the browser's mark would work in any browser it
        // was sent to.
        return not_found();
    };
    let (Some(_session), Some(token)) = (context.session.as_ref(), context.token.as_ref()) else {
        // Sign in, then come straight back here, which carries on.
        return crate::web::pages::common::redirect(&sign_in_then(&Ui::current().here));
    };
    let domain = match context.state.hub_sites().get(site).await {
        Err(error) => return server_error(error),
        Ok(Some(found)) if !found.domain.is_empty() => found.domain,
        Ok(_) => return not_found(),
    };
    let path = context.query.get("path").unwrap_or("/").to_string();
    let ticket = match context
        .state
        .hub_sites()
        .issue_pass_ticket(
            site,
            session_fingerprint(token.as_str()),
            &path,
            mark,
            now(),
        )
        .await
    {
        Err(error) => return server_error(error),
        Ok(ticket) => ticket,
    };
    // The address is built from the stored domain, never the request.
    let to = format!("https://{domain}{PASS_PATH}?ticket={ticket}");
    // Not a redirect: after the sign-in form, browsers apply Bottleship's
    // `form-action 'self'` rule to the redirects that follow, so one to
    // another domain would be blocked (see `site_menu::enter`). A page that
    // moves on by itself is a new navigation; the link is there if not.
    let Ok(refresh) = HeaderValue::from_str(&format!("0;url={to}")) else {
        return not_found();
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::SiteContinueTitle)) }
        p { a href=(to) { (ui.t(Text::SiteContinueLink)) } }
    };
    let mut response = page(&ui, Text::SiteContinueTitle, false, main);
    response
        .headers_mut()
        .insert(axum::http::HeaderName::from_static("refresh"), refresh);
    no_store(response)
}

fn not_found() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::SiteNotFoundTitle)) }
        p { (ui.t(Text::SiteNotFoundBody)) }
    };
    with_status(
        StatusCode::NOT_FOUND,
        page(&ui, Text::SiteNotFoundTitle, false, main),
    )
}
