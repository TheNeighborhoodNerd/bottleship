//! The login gate (roadmap step 12): the question Caddy asks before every
//! visit to a gated app, and the gate cookie.
//!
//! Caddy's `forward_auth` (written by Bottleship, see [`crate::caddy::snippet`])
//! sends a copy of each visit's headers to [`GATE_CHECK_PATH`], with the
//! app's address as the `Host`. Bottleship answers:
//!
//! - **200**: let them in. `X-Bottleship-User` names who is signed in (Caddy copies
//!   it to the app, replacing anything the visitor sent).
//! - **302** to Bottleship's sign-in, for a visitor who isn't signed in.
//! - **401 / 403**: not for them, with a short reason.
//!
//! Anything else (Bottleship stopped, broken, in home-network mode, a request that
//! didn't come through Caddy) is also "no": the gate fails closed.
//!
//! Cookies with different powers (plan corrections, 2026-11-05; per app
//! since the security review of 2026-11-13):
//!
//! - Bottleship's login cookie (`__Host-`), on Bottleship's own address only, opens
//!   Bottleship's pages.
//! - Each gated app's pass ([`APP_PASS_COOKIE`], also `__Host-`), on that
//!   app's address only. It can only answer the gate's question for that
//!   one app, and the proxy strips it before the visit reaches the app.
//!   Apps outside the gate (Jellyfin, Plex) never get it.
//!
//! **How a signed-in person gets into a gated app** (the way private
//! websites work, see [`crate::sites::visitors`]):
//!
//! 1. With no good pass, the gate sends the visitor to Bottleship's own address
//!    ([`GATE_CONTINUE_PATH`]), through Bottleship's sign-in if need be.
//! 2. Bottleship, which can see their login there, checks they may open the app
//!    and sends them back with a one-time ticket, good for one minute and
//!    this one app.
//! 3. At the app's address, the proxy sends [`PASS_PATH`] to Bottleship, which
//!    swaps the ticket for the app's pass cookie, tied to that Bottleship login.
//!    Signing out of Bottleship ends every pass it gave out.

use axum::extract::{Request, State};
use axum::http::header::{COOKIE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::access::may_see;
use crate::apps::App;
use crate::auth::{Exposure, SESSION_MAX_SECONDS, Session};
use crate::web::form::percent_encode;
use crate::web::{AppState, arrival_check, log_problem, now};

/// Where Caddy asks. Never a page of its own: only Caddy's `forward_auth`
/// sends requests here, for an app's address.
pub const GATE_CHECK_PATH: &str = "/.bottleship/gate";
/// Where a visitor goes after signing in, on the way back to their app.
pub const GATE_CONTINUE_PATH: &str = "/gate/continue";
/// Where, at a gated app's address, a ticket is swapped for the app's pass.
/// The proxy sends this one path to Bottleship instead of the app.
pub const PASS_PATH: &str = crate::web::hosted::PASS_PATH;
/// A gated app's pass cookie. `__Host-` makes browsers keep it to exactly
/// the address that set it, over https, so no other subdomain gets it.
pub const APP_PASS_COOKIE: &str = "__Host-bottleship_app_pass";
/// The header naming who is signed in, for the app.
pub const USER_HEADER: &str = "x-bottleship-user";

/// Why the gate said no, in words for the visitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateRefusal {
    UnknownApp,
    NotForYou,
    HomeNetworkOnly,
    SignInFirst,
    /// The browser won't keep Bottleship's cookie at the app's address.
    CookieBlocked,
}

impl GateRefusal {
    /// The words for the visitor, from [`Text`](crate::web::text::Text) (#467).
    pub fn message(self) -> std::borrow::Cow<'static, str> {
        use crate::web::text::Text;
        crate::web::ui::Ui::current().t(match self {
            Self::UnknownApp => Text::GateUnknownApp,
            Self::NotForYou => Text::GateNotForYou,
            Self::HomeNetworkOnly => Text::GateHomeNetworkOnly,
            Self::SignInFirst => Text::GateSignInFirst,
            Self::CookieBlocked => Text::GateCookieBlocked,
        })
    }

    fn status(self) -> StatusCode {
        match self {
            Self::SignInFirst => StatusCode::UNAUTHORIZED,
            _ => StatusCode::FORBIDDEN,
        }
    }
}

/// What the gate decides, before it becomes an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// In, as this person (`None`: an app open to everyone, nobody signed in).
    LetIn(Option<String>),
    /// To Bottleship's sign-in, then back to this address.
    SignIn,
    Refuse(GateRefusal),
}

/// The outermost check: answers Caddy's question at [`GATE_CHECK_PATH`],
/// and passes every other request on.
pub async fn gate_check_first(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if request.uri().path() == PASS_PATH {
        // Only owned pieces cross the waits below (a request's body can't
        // be shared between threads).
        let host = request
            .headers()
            .get(axum::http::header::HOST)
            .and_then(|host| host.to_str().ok())
            .and_then(crate::sites::host_name);
        let asked = PassAsked::from_query(request.uri().query().unwrap_or(""));
        let browser = crate::web::bind::from_cookies(request.headers(), Exposure::Online);
        let checking = arrival_check(&state, &request);
        return match app_pass(&state, host, asked, browser, checking).await {
            Some(response) => response,
            // Not an app's address: a private website's pass (hosted.rs).
            None => next.run(request).await,
        };
    }
    if request.uri().path() != GATE_CHECK_PATH {
        return next.run(request).await;
    }
    // The same rules as every request: online, through Caddy, over https.
    // In home-network mode this says no, so gated apps stay shut.
    let (exposure, arrived, settings) = match arrival_check(&state, &request).await {
        Ok(checked) => checked,
        Err(refused) => return *refused,
    };
    if exposure != Exposure::Online || !arrived.via_caddy {
        return refuse(GateRefusal::UnknownApp);
    }
    let Some(domain) = settings.domain else {
        return refuse(GateRefusal::UnknownApp);
    };
    let headers = request.headers().clone();
    // Only a request that says it reads (#141): Caddy, Traefik and the
    // nginx lines Bottleship writes all send this, once. A proxy that leaves
    // it out, or sends two, gets the "sign in first" page, never the
    // reading-only exceptions.
    let method_reads = crate::net::only_one(&headers, "x-forwarded-method")
        .is_some_and(|method| method == "GET" || method == "HEAD");
    drop(request);

    // Traefik asks with Bottleship's own address as the Host, and the app's in
    // X-Forwarded-Host (which it sets itself); Caddy and nginx keep the
    // app's address as the Host.
    let host_header = match arrived.proxy {
        crate::net::Proxy::Traefik => "x-forwarded-host",
        _ => "host",
    };
    // Exactly one: with two, one may be the visitor's own, and picking
    // either would judge the visit by an app the visitor named.
    let Some(host) = crate::net::only_one(&headers, host_header).and_then(crate::sites::host_name)
    else {
        return refuse(GateRefusal::UnknownApp);
    };
    let app = match state.apps().at_address(host.clone()).await {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        Ok(app) => app,
    };

    // Who is visiting: the app's own pass, tied to a live Bottleship login.
    let login = match (&app, app_pass_token(&headers)) {
        (Some(app), Some(pass)) => match state.apps().pass_login(app.id, &pass, now()).await {
            Err(error) => {
                log_problem(&error);
                return unavailable();
            }
            Ok(login) => login,
        },
        _ => None,
    };
    let session = match login {
        None => None,
        Some(login) => match state.auth.session_for_fingerprint(login, now()).await {
            Err(error) => {
                log_problem(&error);
                return unavailable();
            }
            Ok(session) => session,
        },
    };
    let viewer = match state.sites().viewer_for(session.as_ref()).await {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        Ok(viewer) => viewer,
    };
    let at_home = arrived.at_home(&state.home_networks);
    let username = match &session {
        None => None,
        Some(session) => match state.auth.account_summary(&as_member(session)).await {
            Err(error) => {
                log_problem(&error);
                return unavailable();
            }
            Ok(summary) => summary.map(|summary| summary.username),
        },
    };
    // Only real entries into an app are counted, not the small files a
    // phone fetches to add it to the home screen.
    let mut counts_entry = true;
    // A guessed address Bottleship doesn't know: signed out, the same trip to
    // sign in as for a real app, so guessing tells nothing.
    let decision = match &app {
        None if matches!(viewer, crate::access::Viewer::Anonymous) => Decision::SignIn,
        None => Decision::Refuse(GateRefusal::UnknownApp),
        Some(app) => {
            let carries_key = app
                .api_key_hash
                .as_deref()
                .is_some_and(|saved| carries_api_key(&headers, saved, app.key_in_address));
            match decide(app, &viewer, username, at_home, carries_key) {
                // "Add to home screen": browsers fetch the app's name and
                // icons without the visitor's sign-in (2026-11-13).
                Decision::SignIn
                    if method_reads
                        && app.home_screen_icons
                        && is_home_screen_file(&original_uri(&headers)) =>
                {
                    counts_entry = false;
                    Decision::LetIn(None)
                }
                decision => decision,
            }
        }
    };
    match decision {
        Decision::LetIn(user) => {
            // The app, or the whole site, is in maintenance: an admin (or
            // Co-Admin) signed in goes through; everyone else gets "Back
            // soon". Runs after the person is known, so an admin signing in
            // first is never locked out.
            if let Some(app) = &app {
                let places = [
                    crate::maintenance::Place::Site,
                    crate::maintenance::Place::App(app.id),
                ];
                match state.maintenance().first_on(&places).await {
                    Err(error) => {
                        log_problem(&error);
                        return unavailable();
                    }
                    Ok(Some(notice)) if !matches!(viewer, crate::access::Viewer::Admin) => {
                        let zone = match state.auth.site_settings().await {
                            Ok(settings) => crate::auth::time_zone(&settings.time_zone)
                                .unwrap_or(jiff::tz::TimeZone::UTC),
                            Err(error) => {
                                log_problem(&error);
                                return unavailable();
                            }
                        };
                        let until = notice
                            .until
                            .map(|until| crate::web::clock::Moment::in_zone(until, &zone).shown);
                        return maintenance_page(
                            &notice,
                            until.as_deref(),
                            &domain,
                            arrived.proxy,
                            now(),
                        );
                    }
                    Ok(_) => {}
                }
                if counts_entry {
                    let agent = headers
                        .get(axum::http::header::USER_AGENT)
                        .and_then(|agent| agent.to_str().ok())
                        .unwrap_or("");
                    let who = match &session {
                        Some(session) => crate::visits::Who::Account(session.account_id().get()),
                        None => crate::visits::Who::Stranger {
                            address: arrived.visitor,
                            agent,
                        },
                    };
                    // The page the visitor first asked for is Caddy's
                    // `X-Forwarded-Uri`; only its query is read here (for
                    // `utm_` values), and the app is counted at "/".
                    let forwarded = headers
                        .get("x-forwarded-uri")
                        .and_then(|uri| uri.to_str().ok())
                        .unwrap_or("");
                    let seen = crate::visits::Seen {
                        agent,
                        referer: headers
                            .get(axum::http::header::REFERER)
                            .and_then(|referer| referer.to_str().ok()),
                        query: forwarded.split_once('?').map(|(_, query)| query),
                        address: Some(arrived.visitor),
                        at_home: arrived.at_home(&state.home_networks),
                        own: &[app.address.as_str()],
                    };
                    state.visits.entry_seen(
                        now(),
                        &format!("app:{}", app.address),
                        "/",
                        who,
                        &seen,
                    );
                }
            }
            let mut response = StatusCode::OK.into_response();
            // Traefik can't edit a cookie, but it can swap the whole header
            // for the one in this answer, or drop it when there is none.
            if arrived.proxy == crate::net::Proxy::Traefik
                && let Some(cookies) = cookies_without_pass(&headers)
            {
                response.headers_mut().insert(COOKIE, cookies);
            }
            if let Some(user) = user {
                // Headers carry plain ASCII only (#17): other characters,
                // and `%` itself, go as %XX, so "Sören" is `S%C3%B6ren` and
                // decoding always gives the name back. Never dropped.
                let encoded = header_name_value(&user);
                match HeaderValue::from_str(&encoded) {
                    Ok(value) => {
                        response.headers_mut().insert(USER_HEADER, value);
                        // Signed for this app's address (step 28): an app
                        // reached around Caddy can then tell a forged name.
                        if let Some(app) = &app {
                            let Some(signer) = state.auth.identity_signer() else {
                                return StatusCode::FORBIDDEN.into_response();
                            };
                            let signed = signer.sign(&encoded, &app.address, now());
                            match HeaderValue::from_str(&signed) {
                                Ok(value) => {
                                    response
                                        .headers_mut()
                                        .insert(crate::auth::identity::SIGNATURE_HEADER, value);
                                }
                                Err(_) => return StatusCode::FORBIDDEN.into_response(),
                            }
                        }
                    }
                    // Can't happen (the text is plain ASCII); refuse rather
                    // than let someone in unnamed.
                    Err(_) => return StatusCode::FORBIDDEN.into_response(),
                }
            }
            response
        }
        // nginx's auth_request can only pass on 2xx, 401 and 403; Bottleship's
        // nginx settings turn this 401 into the trip to sign in.
        Decision::SignIn if arrived.proxy == crate::net::Proxy::Nginx => {
            refusal_page(GateRefusal::SignInFirst, &domain)
        }
        Decision::SignIn if method_reads => {
            let uri = original_uri(&headers);
            let back = format!("https://{host}{uri}");
            let to = format!(
                "https://{domain}{GATE_CONTINUE_PATH}?to={}",
                percent_encode(&back)
            );
            let mut response = StatusCode::FOUND.into_response();
            if let Ok(value) = HeaderValue::from_str(&to) {
                response.headers_mut().insert(LOCATION, value);
            }
            response
        }
        Decision::SignIn => refusal_page(GateRefusal::SignInFirst, &domain),
        Decision::Refuse(refusal) => refusal_page(refusal, &domain),
    }
}

/// The gate's rule, with nothing else in the way, so it can be tested on
/// its own. Home network first: "home only" holds for admins too.
pub fn decide(
    app: &App,
    viewer: &crate::access::Viewer,
    username: Option<String>,
    at_home: bool,
    carries_key: bool,
) -> Decision {
    if app.home_only && !at_home {
        return Decision::Refuse(GateRefusal::HomeNetworkOnly);
    }
    if may_see(&app.access.visibility(), viewer) {
        return Decision::LetIn(username);
    }
    // A phone app with the app's own API key, which Bottleship was given: it is
    // meant to be there. The app checks the key again itself.
    if carries_key {
        return Decision::LetIn(None);
    }
    if matches!(viewer, crate::access::Viewer::Anonymous) {
        Decision::SignIn
    } else {
        Decision::Refuse(GateRefusal::NotForYou)
    }
}

/// The request carries the app's own API key, as the *arr apps and their
/// phone apps send it: an `X-Api-Key` header, or, only when the admin turned
/// it on for the app (#197: keys in addresses end up in logs and browser
/// history), `apikey` / `api_key` in the address (from `X-Forwarded-Uri`,
/// which the proxy sets). Compared by fingerprint, in constant time.
pub fn carries_api_key(headers: &HeaderMap, saved: &[u8], in_address_too: bool) -> bool {
    use subtle::ConstantTimeEq;
    let matches = |candidate: &str| {
        let candidate = candidate.trim();
        !candidate.is_empty()
            && bool::from(
                crate::apps::api_key_fingerprint(candidate)
                    .as_slice()
                    .ct_eq(saved),
            )
    };
    let in_header = headers
        .get_all("x-api-key")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(matches);
    let in_address = in_address_too
        && crate::net::only_one(headers, "x-forwarded-uri")
            .and_then(|uri| uri.split_once('?'))
            .is_some_and(|(_, query)| {
                query.split('&').any(|pair| {
                    pair.split_once('=').is_some_and(|(name, value)| {
                        (name.eq_ignore_ascii_case("apikey")
                            || name.eq_ignore_ascii_case("api_key"))
                            && matches(value)
                    })
                })
            });
    in_header || in_address
}

fn as_member(session: &Session) -> crate::auth::UserSession {
    match session {
        Session::Member(member) => member.clone(),
        Session::Admin(admin) => admin.as_member(),
        Session::TwoStepAdmin(admin) => admin.as_admin().as_member(),
    }
}

/// A username as `X-Bottleship-User` carries it (#17): visible ASCII as it is,
/// everything else and `%` as %XX of its UTF-8 bytes.
pub fn header_name_value(user: &str) -> String {
    const KEEP_AS_IS: &percent_encoding::AsciiSet =
        &percent_encoding::CONTROLS.add(b' ').add(b'%').add(0x7f);
    percent_encoding::utf8_percent_encode(user, KEEP_AS_IS).to_string()
}

/// Whether a path is one of the small files a browser fetches without the
/// visitor's sign-in when someone adds an app to their home screen: the
/// web-app manifest (the app's name and colours) and icons. Judged by the
/// file name only, so nothing else of the app opens: `manifest.json`,
/// `*.webmanifest`, and pictures with an icon name (`favicon-32x32.png`,
/// `apple-touch-icon.png`, `touchicon.f5bb.png`).
///
/// Folders may go deep (Sonarr's are under `/Content/Images/Icons/`), so the
/// name is what is strict (#499): a picture named `icon-final.png` or
/// `icons-of-the-80s.webp` in a file server is someone's file, not an icon.
pub fn is_home_screen_file(uri: &str) -> bool {
    let (path, query) = match uri.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (uri, None),
    };
    if path.contains('#')
        || path.contains("..")
        || path.contains('%')
        || path.contains("//")
        // Tomcat and Jetty drop `;params`: `/manager/html;.webmanifest`
        // would reach `/manager/html` (2026-11-17 review).
        || path.contains(';')
    {
        return false;
    }
    if !query.is_none_or(is_version_tag) {
        return false;
    }
    // Every folder before the file name must be a plain name. Many servers
    // route on an earlier part: PHP runs `/admin/index.php/favicon.png` as
    // `index.php` (2026-11-17 review). A folder with a dot or anything
    // unusual means the visitor signs in first, which is only ever cosmetic.
    let (folders, file) = path.rsplit_once('/').unwrap_or(("", path));
    if !folders.split('/').all(|folder| {
        folder
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    }) {
        return false;
    }
    let name = file.to_ascii_lowercase();
    if name == "manifest.json" || name.ends_with(".webmanifest") {
        return true;
    }
    let Some((stem, ending)) = name.rsplit_once('.') else {
        return false;
    };
    if !["png", "ico", "svg", "webp"].contains(&ending) {
        return false;
    }
    // Known icon names only: the name must start like an icon file, so
    // `lexicon.png` or `silicon.webp` do not count.
    [
        "favicon",
        "apple-touch-icon",
        "touchicon",
        "android-chrome",
        "mstile",
    ]
    .iter()
    .any(|start| stem.starts_with(start))
        || is_plain_icon_name(stem)
}

/// `icon` or `icons` on its own, or followed only by sizes and hashes:
/// `icon`, `icon-192`, `icon-192x192`, `icon_512`, `icon.f5bb`. Not
/// `icon-final` or `icons-of-the-80s` (#499).
fn is_plain_icon_name(stem: &str) -> bool {
    let Some(rest) = stem
        .strip_prefix("icons")
        .or_else(|| stem.strip_prefix("icon"))
    else {
        return false;
    };
    rest.split(['-', '_', '.']).enumerate().all(|(at, part)| {
        // Before the first separator there is nothing (the stem was exactly
        // `icon`/`icons`, or a separator follows at once).
        if at == 0 {
            return part.is_empty();
        }
        is_icon_size(part) || is_short_hash(part)
    })
}

/// `192` or `192x192`.
fn is_icon_size(part: &str) -> bool {
    let digits = |side: &str| {
        !side.is_empty() && side.len() <= 4 && side.bytes().all(|b| b.is_ascii_digit())
    };
    match part.split_once('x') {
        Some((wide, high)) => digits(wide) && digits(high),
        None => digits(part),
    }
}

/// A build hash like `f5bb` or `f5bbb798cb2c`: four or more hex digits, at
/// least one of them a number, so words like `face` or `beef` don't count.
fn is_short_hash(part: &str) -> bool {
    part.len() >= 4
        && part.bytes().all(|b| b.is_ascii_hexdigit())
        && part.bytes().any(|b| b.is_ascii_digit())
}

/// A short version tag after `?`, as apps add to icon addresses
/// (`h=...`, `v=3`): one of `v`, `h`, `hash`, then a short value.
fn is_version_tag(query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let Some((key, value)) = query.split_once('=') else {
        return false;
    };
    ["v", "h", "hash"].contains(&key)
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.+/=".contains(c))
}

/// The path the visitor asked the app for, as Caddy reports it. Anything
/// odd becomes `/`.
fn original_uri(headers: &HeaderMap) -> String {
    // Exactly one (#141): with two, either could be the visitor's own.
    crate::net::only_one(headers, "x-forwarded-uri")
        .filter(|uri| uri.starts_with('/') && !uri.starts_with("//"))
        .filter(|uri| !uri.chars().any(|c| c.is_control() || c == '\\'))
        .unwrap_or("/")
        .to_string()
}

fn refuse(refusal: GateRefusal) -> Response {
    (refusal.status(), refusal.message()).into_response()
}

/// A refusal as a small page in Bottleship's look. It is shown at the app's
/// address (Caddy passes Bottleship's answer to the visitor), so Bottleship's styles
/// and links use Bottleship's own full address, and the page carries its own
/// browser rules: styles from Bottleship only, nothing else.
fn refusal_page(refusal: GateRefusal, domain: &str) -> Response {
    let bottleship = format!("https://{domain}");
    let body = maud::html! {
        h1 { (GATE_TITLE) }
        p { (refusal.message()) }
        ul {
            li { a href=(format!("{bottleship}/")) { (GATE_TO_BOTTLESHIP) } }
            li { a href=(format!("{bottleship}/account")) { (GATE_YOUR_ACCOUNT) } }
        }
    };
    framed(refusal.status(), domain, GATE_TITLE, body)
}

/// The "Back soon" page for an app in maintenance, in Bottleship's look. nginx's
/// `auth_request` passes on only 2xx, 401 and 403 and drops the body of the
/// check, so for nginx the answer is 403, and Bottleship's nginx settings
/// (`error_page 403 = @bottleship_gate_page`) ask again as an ordinary request
/// to show this page. Written from nginx's manual, not run against nginx.
fn maintenance_page(
    notice: &crate::maintenance::Notice,
    until_shown: Option<&str>,
    domain: &str,
    proxy: crate::net::Proxy,
    now: i64,
) -> Response {
    let status = if proxy == crate::net::Proxy::Nginx {
        StatusCode::FORBIDDEN
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let words = if notice.message.is_empty() {
        crate::maintenance::BACK_SOON_DEFAULT
    } else {
        notice.message.as_str()
    };
    let body = maud::html! {
        h1 { (crate::maintenance::BACK_SOON_TITLE) }
        p role="status" { (words) }
        @if let Some(until) = until_shown {
            p { (crate::maintenance::BACK_SOON_UNTIL) " " (until) }
        }
    };
    let mut response = framed(status, domain, crate::maintenance::BACK_SOON_TITLE, body);
    crate::web::running::retry_after_header(&mut response, notice.until, now);
    response
}

fn framed(status: StatusCode, domain: &str, title: &str, body: maud::Markup) -> Response {
    let bottleship = format!("https://{domain}");
    let theme = format!("{bottleship}{}", crate::web::theme::THEME_PATH);
    let stylesheet = format!("{bottleship}{}", crate::web::ui::STYLESHEET_PATH);
    let page = maud::html! {
        (maud::DOCTYPE)
        html lang="en" dir="ltr" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                link rel="stylesheet" href=(theme);
                link rel="stylesheet" href=(stylesheet);
            }
            body {
                header.site-header { p.site-name.wordmark { "Bottleship" } }
                main id="main" {
                    (body)
                }
            }
        }
    };
    let mut response = (status, axum::response::Html(page.into_string())).into_response();
    let rules = format!(
        "default-src 'none'; style-src {bottleship}; img-src {bottleship}; font-src {bottleship}; form-action 'none'; frame-ancestors 'none'; base-uri 'none'"
    );
    if let Ok(value) = HeaderValue::from_str(&rules) {
        response
            .headers_mut()
            .insert(axum::http::header::CONTENT_SECURITY_POLICY, value);
    }
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    // The gate answers before the layer that adds these to every other page
    // (#141), so it adds them itself.
    for (name, value) in [
        (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (axum::http::header::X_FRAME_OPTIONS, "DENY"),
        (axum::http::header::REFERRER_POLICY, "no-referrer"),
        (
            axum::http::HeaderName::from_static("x-robots-tag"),
            "noindex",
        ),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}

/// Words on the refusal page. (It is drawn outside Bottleship's pages, so it
/// keeps its few words here, next to the refusal messages.)
const GATE_TITLE: &str = "Bottleship stopped you here";
const GATE_TO_BOTTLESHIP: &str = "Go to Bottleship";
const GATE_YOUR_ACCOUNT: &str = "Your account (sign in as someone else)";

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Bottleship can't check right now, so the app stays shut. Try again in a moment.",
    )
        .into_response()
}

/// The app's pass from the visitor's cookies. Two (one may have been
/// planted by the app's own pages) count as none.
pub fn app_pass_token(headers: &HeaderMap) -> Option<String> {
    let mut found = None;
    for header in headers.get_all(COOKIE) {
        let Ok(text) = header.to_str() else {
            continue;
        };
        for pair in text.split(';') {
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            if name.trim() == APP_PASS_COOKIE {
                if found.is_some() {
                    return None;
                }
                let value = value.trim();
                // Passes are hexadecimal; anything else is not one of ours.
                if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return None;
                }
                found = Some(value.to_string());
            }
        }
    }
    found
}

/// The visitor's cookies without the app's pass, as one header; `None` when
/// nothing is left. Other cookies stay as they came, whatever bytes they hold.
fn cookies_without_pass(headers: &HeaderMap) -> Option<HeaderValue> {
    let mut kept: Vec<u8> = Vec::new();
    for pair in headers
        .get_all(COOKIE)
        .iter()
        .flat_map(|header| header.as_bytes().split(|byte| *byte == b';'))
    {
        let pair = pair.trim_ascii();
        let name = pair.split(|byte| *byte == b'=').next().unwrap_or(pair);
        if pair.is_empty() || name.trim_ascii() == APP_PASS_COOKIE.as_bytes() {
            continue;
        }
        if !kept.is_empty() {
            kept.extend_from_slice(b"; ");
        }
        kept.extend_from_slice(pair);
    }
    if kept.is_empty() {
        return None;
    }
    HeaderValue::from_bytes(&kept).ok()
}

/// The pass cookie for an app, set at the app's own address.
pub fn app_pass_cookie(token: &str) -> String {
    format!(
        "{APP_PASS_COOKIE}={token}; Path=/; Max-Age={SESSION_MAX_SECONDS}; HttpOnly; Secure; SameSite=Lax"
    )
}

/// What `/.bottleship/pass` at an app's address was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PassAsked {
    /// `?ticket=`: swap Bottleship's one-time ticket for the app's pass.
    Ticket(String),
    /// `?begin=1&to=/path`: give this browser its value (see
    /// [`crate::web::bind`]) and go to Bottleship for a ticket.
    Begin { to: String },
    /// `?probe=1`: back after a failed swap; did the browser keep its
    /// value? (See [`crate::web::bind::PROBE`].)
    Probe,
}

impl PassAsked {
    fn from_query(query: &str) -> Self {
        let answers = crate::web::form::FormAnswers::parse(query);
        if crate::web::bind::is_probe(query) {
            return Self::Probe;
        }
        if answers.get("begin").is_some() {
            return Self::Begin {
                to: crate::sites::visitors::safe_return_path(answers.get("to").unwrap_or("/")),
            };
        }
        Self::Ticket(answers.get("ticket").unwrap_or("").to_string())
    }
}

/// Gives the browser its value, if it has none, and sends it to Bottleship's
/// `/gate/continue` with the value's mark, for a ticket only this browser
/// can use. Also where a failed swap goes, so a visitor is never left at a
/// dead end (2026-11-13).
fn to_bottleship_for_ticket(
    domain: &str,
    app_address: &str,
    path: &str,
    browser: Option<String>,
) -> Response {
    let (value, new_cookie) = match browser {
        Some(value) => (value, None),
        None => match crate::sites::visitors::new_token() {
            Ok(value) => {
                let cookie = crate::web::bind::set_cookie(&value, Exposure::Online);
                (value, Some(cookie))
            }
            Err(error) => {
                log_problem(&error);
                return unavailable();
            }
        },
    };
    // The mark goes first: nginx's settings send `to` unencoded, and
    // everything after `to=` is read as the address.
    let to = format!(
        "https://{domain}{GATE_CONTINUE_PATH}?{}={}&to={}",
        crate::web::bind::MARK,
        crate::web::bind::mark_of(&value),
        crate::web::form::percent_encode(&format!("https://{app_address}{path}")),
    );
    let Ok(location) = HeaderValue::from_str(&to) else {
        return unavailable();
    };
    let mut response = (StatusCode::SEE_OTHER, [(LOCATION, location)]).into_response();
    if let Some(cookie) = new_cookie.and_then(|cookie| HeaderValue::from_str(&cookie).ok()) {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    response
}

/// `/.bottleship/pass` at a gated app's address: either starts getting a ticket
/// for this browser ([`PassAsked::Begin`]), or swaps Bottleship's one-time ticket
/// for the app's pass cookie and goes where the visitor was heading in the
/// app. `None` if the address isn't an app's.
async fn app_pass(
    state: &AppState,
    host: Option<String>,
    asked: PassAsked,
    browser: Option<String>,
    checking: impl Future<
        Output = Result<(Exposure, crate::net::Arrival, crate::caddy::GateSettings), Box<Response>>,
    >,
) -> Option<Response> {
    let app = match state.apps().at_address(host?).await {
        Err(error) => {
            log_problem(&error);
            return Some(unavailable());
        }
        Ok(app) => app?,
    };
    // Online, through the proxy, over https (the same rules as the gate).
    let (exposure, arrived, settings) = match checking.await {
        Ok(checked) => checked,
        Err(refused) => return Some(*refused),
    };
    if exposure != Exposure::Online || !arrived.via_caddy {
        return Some(refuse(GateRefusal::UnknownApp));
    }
    let Some(domain) = settings.domain else {
        return Some(refuse(GateRefusal::UnknownApp));
    };
    let ticket = match asked {
        PassAsked::Begin { to } => {
            return Some(to_bottleship_for_ticket(
                &domain,
                &app.address,
                &to,
                browser,
            ));
        }
        // The browser kept its value: on through Bottleship. It didn't: it blocks
        // cookies here, and going round again would never end.
        PassAsked::Probe => {
            return Some(match browser {
                Some(_) => to_bottleship_for_ticket(&domain, &app.address, "/", browser),
                None => refusal_page(GateRefusal::CookieBlocked, &domain),
            });
        }
        PassAsked::Ticket(ticket) => ticket,
    };
    let pass = match state
        .apps()
        .redeem_ticket(app.id, &ticket, browser.clone(), now())
        .await
    {
        Err(error) => {
            log_problem(&error);
            return Some(unavailable());
        }
        // Run out, used, or made for another browser: back through Bottleship
        // (signing in if need be) for a ticket of this visitor's own.
        // A browser that sent no value is checked first: it may be blocking
        // cookies here.
        Ok(None) if browser.is_some() => {
            return Some(to_bottleship_for_ticket(
                &domain,
                &app.address,
                "/",
                browser,
            ));
        }
        Ok(None) => {
            return Some(
                crate::web::bind::probe(Exposure::Online).unwrap_or_else(|error| {
                    log_problem(&error);
                    unavailable()
                }),
            );
        }
        Ok(Some(pass)) => pass,
    };
    let (Ok(cookie), Ok(to)) = (
        HeaderValue::from_str(&app_pass_cookie(&pass.token)),
        HeaderValue::from_str(&pass.return_path),
    ) else {
        return Some(unavailable());
    };
    let mut response = (
        StatusCode::SEE_OTHER,
        [(SET_COOKIE, cookie), (LOCATION, to)],
    )
        .into_response();
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    Some(response)
}

/// Where `/gate/continue?to=` may send a visitor: an `https` address of an
/// app Bottleship gates, on the default port, with a plain path. Gives the app
/// and the path (with its query) within it.
pub fn continue_target<'a>(to: &str, apps: &'a [App]) -> Option<(&'a App, String)> {
    let (host, path) = continue_parts(to)?;
    apps.iter()
        .find(|app| app.address == host)
        .map(|app| (app, path))
}

/// The address (lower case) and path of a `to` for [`continue_target`], or
/// `None` when it isn't a plain `https://` address.
pub fn continue_parts(to: &str) -> Option<(String, String)> {
    let rest = to.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    };
    if path.starts_with("//") || to.chars().any(|c| c.is_control() || c == '\\') {
        return None;
    }
    Some((host.to_ascii_lowercase(), path.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::access::{Access, Viewer};
    use crate::apps::AppId;
    use crate::auth::{GroupId, Rank};

    #[test]
    fn every_name_goes_in_the_header_and_decodes_back() {
        for name in ["Sam", "robin.c62", "Sören", "日本", "50%off", "a;b@c\"d"] {
            let value = header_name_value(name);
            assert!(HeaderValue::from_str(&value).is_ok(), "{name}");
            let back = percent_encoding::percent_decode_str(&value)
                .decode_utf8()
                .unwrap();
            assert_eq!(back, name);
        }
        assert_eq!(header_name_value("Sam"), "Sam");
        assert_eq!(header_name_value("Sören"), "S%C3%B6ren");
        assert_eq!(header_name_value("50%off"), "50%25off");
    }

    fn app(access: Access, home_only: bool) -> App {
        App {
            id: AppId::new(1),
            name: "Sonarr".into(),
            address: "tv.example.com".into(),
            upstream: "localhost:8096".into(),
            access,
            home_only,
            api_key_hash: None,
            key_in_address: false,
            home_screen_icons: true,
        }
    }

    fn member(groups: &[i64]) -> Viewer {
        Viewer::Member {
            rank: Rank::User,
            groups: groups.iter().copied().map(GroupId::new).collect(),
        }
    }

    #[test]
    fn the_gate_follows_the_one_access_check() {
        let family = app(Access::Groups(vec![GroupId::new(7)]), false);
        assert_eq!(
            decide(&family, &member(&[7]), Some("robin".into()), false, false),
            Decision::LetIn(Some("robin".into()))
        );
        assert_eq!(
            decide(&family, &member(&[8]), Some("pat".into()), false, false),
            Decision::Refuse(GateRefusal::NotForYou)
        );
        assert_eq!(
            decide(&family, &Viewer::Anonymous, None, false, false),
            Decision::SignIn
        );
        assert_eq!(
            decide(&family, &Viewer::Admin, Some("sam".into()), false, false),
            Decision::LetIn(Some("sam".into()))
        );
        let open = app(Access::Everyone, false);
        assert_eq!(
            decide(&open, &Viewer::Anonymous, None, false, false),
            Decision::LetIn(None)
        );
        // Where a new app starts.
        let fresh = app(Access::Admins, false);
        assert_eq!(
            decide(&fresh, &member(&[]), Some("pat".into()), true, false),
            Decision::Refuse(GateRefusal::NotForYou)
        );
    }

    #[test]
    fn home_only_holds_for_everyone_even_admins() {
        let home = app(Access::Everyone, true);
        for viewer in [Viewer::Anonymous, member(&[]), Viewer::Admin] {
            assert_eq!(
                decide(&home, &viewer, None, false, false),
                Decision::Refuse(GateRefusal::HomeNetworkOnly),
                "{viewer:?}"
            );
            assert!(matches!(
                decide(&home, &viewer, None, true, false),
                Decision::LetIn(_)
            ));
        }
    }

    #[test]
    fn app_passes_are_read_carefully() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_static("a=1; __Host-bottleship_app_pass=00ff; b=2"),
        );
        assert_eq!(app_pass_token(&headers), Some("00ff".into()));
        // Two (one planted by the app's pages): neither is trusted.
        headers.append(
            COOKIE,
            HeaderValue::from_static("__Host-bottleship_app_pass=abcd"),
        );
        assert_eq!(app_pass_token(&headers), None);
        // Not one of ours, and the old shared gate cookie no longer counts.
        for odd in [
            "__Host-bottleship_app_pass=<script>",
            "__Secure-bottleship_gate=00ff",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(COOKIE, HeaderValue::from_static(odd));
            assert_eq!(app_pass_token(&headers), None, "{odd}");
        }
    }

    #[test]
    fn an_apps_cookies_are_kept_without_its_pass() {
        let without = |sent: &[&'static [u8]]| {
            let mut headers = HeaderMap::new();
            for cookies in sent {
                headers.append(COOKIE, HeaderValue::from_bytes(cookies).unwrap());
            }
            cookies_without_pass(&headers).map(|kept| kept.as_bytes().to_vec())
        };
        assert_eq!(
            without(&[b"a=1; __Host-bottleship_app_pass=00ff; b=x=y"]),
            Some(b"a=1; b=x=y".to_vec())
        );
        // Several headers, and more than one pass.
        assert_eq!(
            without(&[
                b"__Host-bottleship_app_pass=00ff;a=1",
                b"__Host-bottleship_app_pass =abcd; b=2"
            ]),
            Some(b"a=1; b=2".to_vec())
        );
        // An app's own odd bytes are its own business.
        assert_eq!(
            without(&[b"a=\xff; __Host-bottleship_app_pass=00ff"]),
            Some(b"a=\xff".to_vec())
        );
        assert_eq!(without(&[b"__Host-bottleship_app_pass=00ff"]), None);
        assert_eq!(without(&[]), None);
    }

    #[test]
    fn continuing_goes_only_to_a_gated_app_over_https() {
        let apps = [app(Access::SignedIn, false)];
        let found = |to: &str| continue_target(to, &apps).map(|(app, path)| (app.id, path));
        assert_eq!(
            found("https://tv.example.com/web/index.html?x=1"),
            Some((AppId::new(1), "/web/index.html?x=1".into()))
        );
        assert_eq!(
            found("https://TV.example.com"),
            Some((AppId::new(1), "/".into()))
        );
        for bad in [
            "http://tv.example.com/",
            "https://evil.example/",
            "https://tv.example.com.evil.example/",
            "https://tv.example.com:8443/",
            "https://tv.example.com//evil.example",
            "https://tv.example.com/\\evil",
            "javascript:alert(1)",
            "/admin",
        ] {
            assert!(continue_target(bad, &apps).is_none(), "{bad}");
        }
    }

    #[test]
    fn an_app_pass_is_for_its_own_address_only_and_https_only() {
        let cookie = app_pass_cookie("00ff");
        assert!(cookie.starts_with("__Host-bottleship_app_pass=00ff;"));
        // `__Host-` cookies may not name a Domain: only the address that set
        // it gets it back.
        assert!(!cookie.contains("Domain"));
        for part in ["HttpOnly", "Secure", "SameSite=Lax", "Path=/"] {
            assert!(cookie.contains(part), "{part}");
        }
    }

    #[test]
    fn only_home_screen_files_open_without_a_sign_in() {
        // As the real apps name them (Sonarr, Radarr, Bazarr, Jellyseerr,
        // Jellyfin), 2026-11-13.
        for fine in [
            // Allowed by design: the rule is a known icon name at the start
            // plus a picture ending, so this passes (the `.png.jpg` one in
            // the shut list below fails only on its ending, which is no proof
            // that prefixes are checked strictly).
            "/files/apple-touch-icon-of-my-cat.png",
            "/Content/manifest.json?h=ha7Qimh4kpwwtF1t/N273Q",
            "/Content/Images/Icons/apple-touch-icon.png?h=d+iS4xWxn2A2bjUwrERmSg",
            "/Content/Images/Icons/favicon-32x32.png",
            "/manifest.webmanifest",
            "/site.webmanifest",
            "/images/favicon.ico",
            "/web/touchicon.f5bbb798cb2c65908633.png",
            "/favicon.ico",
            "/icon-192.png?v=3",
            "/android-chrome-512x512.png",
            // Bare icon names with sizes or hashes (#499).
            "/icon.png",
            "/icons.png",
            "/icon-192x192.png",
            "/static/icon_512.webp",
            "/web/icon.f5bb.png",
            "/assets/icons/icon-512.svg",
        ] {
            assert!(is_home_screen_file(fine), "{fine}");
        }
        for shut in [
            "/",
            "/api/v3/calendar",
            "/api/v3/manifest.json/../system/status",
            "/api/v3/series?x=manifest.json",
            "/MediaCover/1/poster.jpg",
            "/Content/manifest.json.bak",
            // Servers that route on an earlier part (2026-11-17 review).
            "/index.php/favicon.png",
            "/admin/index.php/manifest.json",
            "/manager/html;.webmanifest",
            "/manager/html;x/favicon.ico",
            "/app.cgi/icon-192.png",
            "/icons/",
            "/icon.png%2F..%2Fapi",
            "/images/icon.jpg",
            "/static/lexicon.png",
            "/static/silicon.webp",
            "/identicon.svg?user=admin",
            "/favicon.ico?user=admin",
            "/icon.png?v=has space",
            // Someone's files, named like icons (#499, 2026-12-08 review).
            "/files/2025/icon-final.png",
            "/photos/icons-of-the-80s.webp",
            "/files/icon-face.png",
            "/files/iconic.png",
            "/files/icon-.png",
            "/files/apple-touch-icon-of-my-cat.png.jpg",
        ] {
            assert!(!is_home_screen_file(shut), "{shut}");
        }
    }

    #[test]
    fn the_apps_own_api_key_lets_a_phone_app_in() {
        let saved = crate::apps::api_key_fingerprint("0123456789abcdef0123456789abcdef");
        let with = |pairs: &[(&'static str, &'static str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in pairs {
                headers.append(*name, HeaderValue::from_static(value));
            }
            carries_api_key(&headers, &saved, true)
        };
        assert!(with(&[("x-api-key", "0123456789abcdef0123456789abcdef")]));
        assert!(with(&[(
            "x-forwarded-uri",
            "/api/v3/series?apikey=0123456789abcdef0123456789abcdef"
        )]));
        assert!(with(&[(
            "x-forwarded-uri",
            "/api?x=1&API_KEY=0123456789abcdef0123456789abcdef"
        )]));
        assert!(!with(&[]));
        assert!(!with(&[("x-api-key", "wrong")]));
        assert!(!with(&[("x-api-key", "")]));
        // The key's name in the address, not just anywhere.
        assert!(!with(&[(
            "x-forwarded-uri",
            "/?token=0123456789abcdef0123456789abcdef"
        )]));
        // In the address only when the app allows it (#197); the header
        // always works.
        let mut headers = HeaderMap::new();
        headers.append(
            "x-forwarded-uri",
            HeaderValue::from_static("/api/v3/series?apikey=0123456789abcdef0123456789abcdef"),
        );
        assert!(!carries_api_key(&headers, &saved, false));
        let mut headers = HeaderMap::new();
        headers.append(
            "x-api-key",
            HeaderValue::from_static("0123456789abcdef0123456789abcdef"),
        );
        assert!(carries_api_key(&headers, &saved, false));

        let mut sonarr = app(Access::Admins, false);
        sonarr.api_key_hash = Some(saved.clone());
        assert_eq!(
            decide(&sonarr, &Viewer::Anonymous, None, false, true),
            Decision::LetIn(None)
        );
        assert_eq!(
            decide(&sonarr, &Viewer::Anonymous, None, false, false),
            Decision::SignIn
        );
        // Home only still wins.
        sonarr.home_only = true;
        assert_eq!(
            decide(&sonarr, &Viewer::Anonymous, None, false, true),
            Decision::Refuse(GateRefusal::HomeNetworkOnly)
        );
    }
}
