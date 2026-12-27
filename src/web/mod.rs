//! The web server.
//!
//! Every request is checked against the home network (while Bottleship is in that
//! mode) and has its login session looked up, before any page code runs.
//! Every answer then gets the browser safety rules in [`safety_headers`].
//!
//! Screens are built from the blocks in [`ui`], with their words in [`text`].

pub mod assets;
pub mod bind;
pub mod board_day;
pub mod clock;
pub mod confirm;
pub mod country_map;
pub mod csrf;
#[cfg(test)]
mod faces_tests;
pub mod form;
pub mod gate;
pub mod hosted;
pub mod hub_pass;
pub mod logs_bits;
pub mod logs_view;
pub mod month;
pub mod page_files;
pub mod pages;
mod passkeys;
pub mod pieces;
pub mod plex_cookie;
#[cfg(test)]
mod pulse_tests;
mod ranges;
mod request;
mod router;
mod routes;
pub(crate) mod running;
pub mod seo;
pub mod server;
pub mod settings_rows;
pub mod settings_words;
pub mod shell;
pub mod site_scope;
pub mod system_bits;
pub mod text;
pub mod theme;
pub mod ui;
pub mod user_table;
pub mod visits_graph;

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, COOKIE, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY,
    X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};

use crate::auth::{Auth, Exposure, SESSION_MAX_SECONDS};
use crate::caddy::edge::EdgeKind;
use crate::caddy::{Caddy, GateSettings};
use crate::db::Db;
use crate::maintenance::Place;
use crate::net::{
    Arrival, CaddyRefusal, HomeRefusal, Network, Scheme, arrival, home_network_check,
    is_home_address,
};
use crate::sites::Sites;

pub use request::{
    Context, FileUpload, MAX_FORM_BYTES, Posted, PostedList, SessionToken, Uploaded, UploadedSite,
};
pub use router::router;
pub use routes::Routes;
pub use server::serve;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub auth: Auth,
    /// Extra "home network" ranges from `BOTTLESHIP_HOME_NETWORKS`.
    pub home_networks: Arc<[Network]>,
    /// Bottleship's side of Caddy (step 11).
    pub caddy: Caddy,
    /// Bottleship's side of Traefik, when that is the proxy.
    pub traefik: crate::traefik::Traefik,
    /// Backups (step 14).
    pub backups: crate::backup::Backups,
    /// Email (step 16). Optional: works as "not set up" until an admin
    /// connects a mail service.
    pub mail: crate::mail::Mail,
    /// Jellyfin (step 17). Optional: "Sign in with Jellyfin" shows only
    /// once an admin connects it.
    pub jellyfin: crate::jellyfin::Jellyfin,
    /// Plex (step 18). Optional: "Sign in with Plex" shows only once an
    /// admin connects it.
    pub plex: crate::plex::Plex,
    /// Sign-in services (step 19). Optional: their buttons show only once
    /// an admin adds one.
    pub oidc: crate::oidc::Oidc,
    /// Private visitor counts (step 22), in memory until written each minute.
    pub visits: crate::visits::Visits,
    /// The daily check for a new Bottleship version (step 22).
    pub updates: crate::updates::Updates,
    /// Pictures for sidebar items (step 24): downloaded app icons and uploads.
    pub icons: crate::icons::Icons,
    /// Events (step 29): delivered each second to listeners granted them;
    /// the API and code plugins subscribe here.
    pub events: crate::events::Events,
    /// An online plugin library (step 32), only when `BOTTLESHIP_LIBRARY_URL`
    /// is set. Unused for now: plugins come with the image (#426; deferred,
    /// image-only for now, 2026-12-04, #427).
    pub library: Option<crate::library::Library>,
    /// The themes to download (0.0.6). `None` when only one of the two
    /// settings for a list of one's own is set: "Get more themes" isn't shown.
    pub themes: Option<crate::theme::downloads::Downloads>,
    /// How many report pictures are decoded at the same time.
    pub pictures: crate::reports::images::PictureGate,
}

impl AppState {
    // The doors to a site's things below are set to the site of the request
    // being answered ([`ui::Ui::chosen_site`]): the site visited, or on the
    // main domain the one a site's settings page names. Outside a request
    // (background work) it is the main site. (Step 48c.)
    /// The app connections (step 29), kept in the same database.
    pub fn connections(&self) -> crate::connections::Connections {
        crate::connections::Connections::new(self.db.clone(), self.auth.widget_sealer())
    }

    /// The sites of the hub (step 48a), kept in the same database.
    pub fn hub_sites(&self) -> crate::hub_site::HubSites {
        crate::hub_site::HubSites::new(self.db.clone())
    }

    /// The sidebar's rows, kept in the same database.
    pub fn sidebar(&self) -> crate::sidebar::Sidebar {
        crate::sidebar::Sidebar::new(self.db.clone()).in_site(ui::Ui::chosen_site())
    }

    /// The hosted websites, kept in the same database.
    pub fn sites(&self) -> Sites {
        Sites::new(self.db.clone()).in_hub_site(ui::Ui::chosen_site())
    }

    /// The redirects, kept in the same database.
    pub fn redirects(&self) -> crate::redirects::Redirects {
        crate::redirects::Redirects::new(self.db.clone()).in_site(ui::Ui::chosen_site())
    }

    /// Collections (step 27b), kept in the same database.
    pub fn collections(&self) -> crate::collections::Collections {
        crate::collections::Collections::new(self.db.clone())
    }

    /// Code plugins (step 36): what they compile is kept for the process.
    pub fn code_plugins(&self) -> crate::codeplugins::CodePlugins {
        crate::codeplugins::CodePlugins::new(self.db.clone())
    }

    /// Bottleship's own template pages, kept in the same database.
    pub fn pages(&self) -> crate::content::Pages {
        crate::content::Pages::new(self.db.clone()).in_site(ui::Ui::chosen_site())
    }

    /// The apps behind the login gate, kept in the same database.
    pub fn apps(&self) -> crate::apps::Apps {
        crate::apps::Apps::new(self.db.clone()).in_site(ui::Ui::chosen_site())
    }

    /// Announcement banners, kept in the same database.
    pub fn announcements(&self) -> crate::announcements::Announcements {
        crate::announcements::Announcements::new(self.db.clone()).in_site(ui::Ui::chosen_site())
    }

    /// Maintenance switches, kept in the same database.
    pub fn maintenance(&self) -> crate::maintenance::Maintenance {
        crate::maintenance::Maintenance::new(self.db.clone())
    }

    /// The dashboards, kept in the same database.
    pub fn dashboards(&self) -> crate::dashboards::Dashboards {
        crate::dashboards::Dashboards::new(self.db.clone(), self.auth.widget_sealer())
            .in_site(ui::Ui::chosen_site())
    }
}

/// The address a request really came from, worked out once per request by
/// [`client_address`]. Page code that needs it (login, for the guessing
/// limits) asks for this, and never reads forwarding headers itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientAddress(pub IpAddr);

/// Records a problem in the server's log (the container's output). Pages
/// show people a general message and never the detail, which may name files
/// or settings.
pub fn log_problem(error: &dyn std::fmt::Display) {
    eprintln!("Bottleship hit a problem while answering a request: {error}");
}

/// The current time, in whole seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or(0)
}

/// Finishes a set of routes so that every one of them runs behind [`gate`],
/// and every answer (refusals included) carries [`safety_headers`].
///
/// In front of all of it, a request for a hosted website's address is
/// answered by that website instead (see [`hosted`]).
fn behind_the_gate(routes: Routes<AppState>, state: AppState) -> Router {
    routes
        .with_state(state.clone())
        .layer(DefaultBodyLimit::max(MAX_FORM_BYTES))
        .layer(middleware::from_fn_with_state(state.clone(), gate))
        .layer(middleware::from_fn(safety_headers))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            hosted::sites_first,
        ))
        .layer(middleware::from_fn_with_state(
            state,
            gate::gate_check_first,
        ))
        .layer(middleware::from_fn(server::time_limit))
}

/// What browsers may do with Bottleship's own pages.
///
/// - Only Bottleship's own stylesheets, images, forms and script files. No script
///   from anywhere else, and no script written into a page (step 9: "only
///   run our scripts"). If a visitor's text ever slipped past escaping, the
///   browser would still refuse to run it.
/// - Forms may only send to Bottleship itself.
/// - No other site may show Bottleship inside a frame, so it can't be dressed up
///   to trick someone into clicking.
/// - Browsers must not guess a file's type, and must not tell other sites
///   which Bottleship page a visitor came from (`same-origin`: the page is
///   only ever named to Bottleship itself). Not `no-referrer`: with that,
///   browsers send `Origin: null` on Bottleship's own forms over plain
///   `http` at home, where they send no `Sec-Fetch-Site` either, and the
///   CSRF check rightly refuses them (found 2026-11-17: nobody could sign
///   in at `http://<home address>` in Chromium 156 or Firefox 153).
///
/// Every page is also marked "don't keep a copy". Pages show account details,
/// and sometimes secrets shown once (recovery codes), so they must not sit in
/// the browser's cache or a shared computer's history. A page that sets its
/// own caching rule (the stylesheet) keeps it.
///
/// The sites Bottleship hosts for you (a later step) get their own, looser rules.
const SAFETY_HEADERS: [(HeaderName, &str); 4] = [
    (CONTENT_SECURITY_POLICY, PAGE_POLICY),
    (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (X_FRAME_OPTIONS, "DENY"),
    (REFERRER_POLICY, "same-origin"),
];

/// What Bottleship's own pages may load and run: only its own files.
const PAGE_POLICY: &str = "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

/// Gives uploaded HTML's answer its own sandboxed content rule (one that
/// lists the outside sites allowed for it, #464). [`safety_headers`] keeps
/// it because it starts with `sandbox`.
pub fn with_sandboxed_policy(mut response: Response, policy: &str) -> Response {
    if policy.starts_with("sandbox ")
        && let Ok(value) = HeaderValue::from_str(policy)
    {
        response
            .headers_mut()
            .insert(CONTENT_SECURITY_POLICY, value);
        response.extensions_mut().insert(OwnPolicy);
    }
    response
}

/// The content rule of a downloaded picture (a file, never shown as a page):
/// nothing may load, and its own style block may apply.
pub const DOWNLOAD_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'";

/// Gives a downloaded file [`DOWNLOAD_POLICY`] instead of the page rule.
pub fn with_download_policy(mut response: Response) -> Response {
    response.headers_mut().insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(DOWNLOAD_POLICY),
    );
    response.extensions_mut().insert(OwnPolicy);
    response
}

/// [`PAGE_POLICY`] for a container's console (C5 Task 8): xterm.js draws
/// its colours and cursor through `<style>` elements it makes, so styles
/// made on the page are allowed there. Scripts stay Bottleship's own files.
pub fn page_policy_for_console() -> Option<HeaderValue> {
    HeaderValue::from_str(
        &PAGE_POLICY.replace("style-src 'self'", "style-src 'self' 'unsafe-inline'"),
    )
    .ok()
}

/// [`PAGE_POLICY`] for a page whose HTML is shown inside the site's menu
/// (#464): frames from Bottleship's own address only (the page's sandboxed
/// files under `/p-files/`).
pub fn page_policy_with_own_frames() -> Option<HeaderValue> {
    HeaderValue::from_str(&format!("{PAGE_POLICY}; frame-src 'self'")).ok()
}

/// [`PAGE_POLICY`], with frames from these origins only (a board's frame
/// items, step 48, 64e). `None` when there are none, or one isn't plain:
/// the usual policy, which shows no frames, then stays.
pub fn page_policy_with_frames(origins: &[String], media: &[String]) -> Option<HeaderValue> {
    let plain =
        |origin: &String| crate::boards::faces::frame_origin(origin).as_ref() == Some(origin);
    if (origins.is_empty() && media.is_empty())
        || !origins.iter().all(plain)
        || !media.iter().all(plain)
    {
        return None;
    }
    let mut policy = PAGE_POLICY.to_string();
    if !origins.is_empty() {
        policy.push_str(&format!("; frame-src {}", origins.join(" ")));
    }
    // Videos on the board load from their own addresses only.
    if !media.is_empty() {
        policy.push_str(&format!("; media-src {}", media.join(" ")));
    }
    HeaderValue::from_str(&policy).ok()
}

/// Put on an answer that sets its own content policy (a scene picture's
/// stricter `sandbox`, #142; a board with frames): [`safety_headers`] keeps
/// it instead of the usual one.
#[derive(Debug, Clone, Copy)]
pub struct OwnPolicy;

async fn safety_headers(request: Request, next: Next) -> Response {
    // A page's HTML and its files (#464) run on Bottleship's own address, so
    // every answer for them is sandboxed, whatever answered it. Decided from
    // the path as well as the answer, so even a refusal or a "not found"
    // under `/p-files/` can't run as Bottleship.
    let page_files_path = request
        .uri()
        .path()
        .starts_with(pages::common::PAGE_FILES_PREFIX);
    // What a sandboxed page (no origin of its own) loads from Bottleship:
    // its files, `/theme.css`, the fonts and the Home backdrops (#461).
    // Behind Caddy, `Cross-Origin-Resource-Policy: same-origin` would make
    // the browser refuse them, so these say `cross-origin` themselves.
    let for_sandboxed_pages = {
        let path = request.uri().path();
        page_files_path
            || path == theme::PAGE_THEME_PATH
            || path.starts_with("/static/fonts/")
            // A badge is shown on other sites' pages.
            || path.starts_with(crate::uptime::badges::PREFIX)
            || path.starts_with(pages::common::HOME_BACKDROPS_PREFIX)
    };
    let mut response = next.run(request).await;
    let page_html = page_files_path
        || response
            .extensions()
            .get::<page_files::PageHtml>()
            .is_some();
    let own_policy = response.extensions().get::<OwnPolicy>().is_some();
    let headers = response.headers_mut();
    for (name, value) in SAFETY_HEADERS {
        if name == CONTENT_SECURITY_POLICY && own_policy && headers.contains_key(&name) {
            continue;
        }
        if name == REFERRER_POLICY {
            // A page with a secret in its address (a reset or invite code)
            // sets a stricter rule of its own; keep it.
            headers
                .entry(name)
                .or_insert(HeaderValue::from_static(value));
        } else {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    // An answer for uploaded HTML may set its own rule (its allowed outside
    // sites, #464), but only a sandboxed one; anything else gets the fixed
    // rule below, which allows no outside site at all.
    let own_sandbox = own_policy
        && headers
            .get(CONTENT_SECURITY_POLICY)
            .is_some_and(|policy| policy.as_bytes().starts_with(b"sandbox "));
    if page_html && !own_sandbox {
        headers.insert(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(page_files::PAGE_HTML_CONTENT_POLICY),
        );
    }
    if page_files_path {
        headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
    }
    if for_sandboxed_pages {
        headers.insert(
            HeaderName::from_static("cross-origin-resource-policy"),
            HeaderValue::from_static("cross-origin"),
        );
    }
    headers
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    // Only a public page, the sign-in screen, robots.txt, the sitemap and
    // the logo may be indexed; everything else says so (f31).
    if response.extensions().get::<seo::Indexable>().is_none() {
        response.headers_mut().insert(
            HeaderName::from_static("x-robots-tag"),
            HeaderValue::from_static("noindex"),
        );
    }
    response
}

/// `GET /settings`: the old name for the Settings overview.
async fn settings_redirect() -> Response {
    pages::common::redirect(pages::common::ADMIN_HOME)
}

/// Does this request draw a page with the frame around it? Files, the
/// health check, pictures, the status lights and the search-engine files
/// never do, so they cost no extra lookups.
///
/// A form that was sent (a `POST`) still gets the frame: when it is refused
/// the same page is drawn again, and it must look like every other page.
fn needs_shell(path: &str) -> bool {
    !(path.starts_with("/static/")
        || path == theme::PAGE_THEME_PATH
        || path.starts_with("/icon/")
        || path.starts_with(crate::uptime::badges::PREFIX)
        || path.starts_with(pages::common::PAGE_FILES_PREFIX)
        || path.starts_with(pages::common::HOME_BACKDROPS_PREFIX)
        || matches!(
            path,
            "/healthz"
                | "/favicon.ico"
                | "/site-logo"
                | crate::theme::look::BACKGROUND_PATH
                | "/dashboard/status"
                | pages::common::DASHBOARD_CSS
                | pages::common::TILE_ICON
                | pages::common::LINE_PICTURE
                | "/page-picture"
                | "/robots.txt"
                | "/sitemap.xml"
        ))
}

/// Addresses only scripts use (step 34): an admin token's uploads and Git
/// webhooks.
pub fn is_script_path(path: &str) -> bool {
    path.starts_with(SCRIPT_API_PREFIX)
        || path.starts_with(SCRIPT_HOOKS_PREFIX)
        || path.starts_with(SCRIPT_GHOSTSHIP_PREFIX)
        || path.starts_with(SCRIPT_HEARTBEAT_PREFIX)
        || path.starts_with(SCRIPT_NOTICE_PREFIX)
}

/// Where Ghostship connects (step 44a).
pub const SCRIPT_GHOSTSHIP_PREFIX: &str = "/ghostship/";

/// Where scripts with an admin token send things.
pub const SCRIPT_API_PREFIX: &str = "/api/";
/// Where Git hosts send webhooks.
pub const SCRIPT_HOOKS_PREFIX: &str = "/hooks/";
/// Where a job pings its heartbeat (step 49e, #144). The secret in the
/// address is the only key, and `curl -X POST` sends no Origin, so the form
/// check must not apply.
pub const SCRIPT_HEARTBEAT_PREFIX: &str = "/heartbeat/";
/// Where a donation site posts a notice for a table (job 7, part B). The
/// secret in the address and the site's verification token are the keys; the
/// site is a server, not a browser, so the form check must not apply.
pub const SCRIPT_NOTICE_PREFIX: &str = "/notice/";

/// How long a form waits for Traefik to take what it changed.
const TRAEFIK_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Runs before every page.
///
/// 1. In home-network mode, refuses anything that looks like it arrived from
///    the internet (see [`crate::net`]).
/// 2. Refuses forms that were not sent from Bottleship's own pages (see
///    [`csrf`]).
/// 3. Looks up the login session for the request's cookie, if there is one,
///    and attaches it. Pages get it by asking for an `AdminSession`,
///    `UserSession` and so on; with nothing attached they answer "sign in".
async fn gate(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let unavailable = database_unavailable;

    let (exposure, arrived, gate_settings) = match arrival_check(&state, &request).await {
        Ok(checked) => checked,
        Err(refused) => return *refused,
    };
    // Online, Bottleship's own pages answer only to its domain. (Hosted websites
    // were matched by their own names before this, in `hosted`.)
    // Another site of the hub (step 48c) answers to its own domain, matched
    // exactly; any other name is refused. At home and by IP address it is
    // always the main site.
    let mut visited = crate::hub_site::HubSiteId::MAIN;
    if exposure == Exposure::Online && arrived.via_caddy {
        let host = request
            .headers()
            .get(axum::http::header::HOST)
            .and_then(|host| host.to_str().ok())
            .and_then(crate::sites::host_name);
        if host.is_none() {
            return refuse(StatusCode::MISDIRECTED_REQUEST, CaddyRefusal::WrongName);
        }
        if host != gate_settings.domain {
            let found = match host.as_deref() {
                Some(host) => state.hub_sites().by_domain(host).await,
                None => Ok(None),
            };
            match found {
                Err(_) => return unavailable(),
                Ok(None) => {
                    return refuse(StatusCode::MISDIRECTED_REQUEST, CaddyRefusal::WrongName);
                }
                Ok(Some(site)) => {
                    visited = site;
                    // Only a visit that came through the proxy with the key
                    // gets here (`via_caddy`), so a bare Host header can't
                    // mark a site live (#579).
                    if let Some(host) = host.as_deref()
                        && let Err(error) = state.hub_sites().note_served(site, host).await
                    {
                        log_problem(&error);
                    }
                }
            }
        }
    }
    let mut not_here = false;
    if visited != crate::hub_site::HubSiteId::MAIN {
        // Signing in here goes through the main domain (step 48d).
        let main_domain = gate_settings.domain.as_deref().unwrap_or_default();
        let reading = request.method() == axum::http::Method::GET
            || request.method() == axum::http::Method::HEAD;
        if reading && !main_domain.is_empty() {
            let path = request.uri().path();
            if path == hosted::PASS_PATH {
                return hub_pass::take_ticket(
                    &state,
                    visited,
                    main_domain,
                    request.uri().query(),
                    request.headers(),
                )
                .await;
            }
            if path == pages::common::SIGN_IN {
                let next = form::FormAnswers::parse(request.uri().query().unwrap_or(""))
                    .get("next")
                    .unwrap_or("/")
                    .to_string();
                return hub_pass::to_main(visited, main_domain, &next, request.headers());
            }
        }
        match site_scope::off_main_domain(
            request.method(),
            request.uri().path(),
            request.uri().query(),
            gate_settings.domain.as_deref(),
        ) {
            site_scope::OffMain::Answer => {}
            site_scope::OffMain::SendTo(answer) => return answer,
            // Answered below by the site's own "not found", once the
            // request knows its site.
            site_scope::OffMain::NotHere => not_here = true,
        }
    }

    // Addresses for scripts (step 34) answer only to a token in the
    // `Authorization` header or a webhook's signature, never to a sign-in
    // cookie: a browser can't be tricked into sending either, so the form
    // check doesn't apply, and no session is attached below.
    let for_scripts = is_script_path(request.uri().path());
    if !for_scripts
        && csrf::needs_check(request.method())
        && let Err(refusal) = csrf::check(request.headers(), arrived.scheme)
    {
        return (StatusCode::FORBIDDEN, refusal.message()).into_response();
    }

    request
        .extensions_mut()
        .insert(ClientAddress(arrived.visitor));
    request.extensions_mut().insert(arrived);

    // Another site's domain never carries a sign-in (step 48c): signing in,
    // accounts and Settings are on the main domain.
    let on_main = visited == crate::hub_site::HubSiteId::MAIN;
    if !on_main {
        // Who is visiting, from this domain's own pass (step 48d): only
        // for the pages the site shows to signed-in people.
        match hub_pass::session_on_site(&state, visited, request.headers()).await {
            Err(_) => return unavailable(),
            Ok(Some(session)) => {
                request.extensions_mut().insert(session);
            }
            Ok(None) => {}
        }
    }
    if on_main
        && !for_scripts
        && let Some(token) = session_token(request.headers(), exposure)
    {
        match state.auth.session_for_token(&token, now()).await {
            Ok(Some(session)) => {
                // #412: the one place `BOTTLESHIP_SECOND_STEP` applies,
                // judged again on every request.
                let session = crate::auth::under_second_step_rule(
                    session,
                    state.auth.second_step_rule(),
                    exposure,
                    arrived.at_home(&state.home_networks),
                );
                // An admin at work isn't asked for the password every 10
                // minutes (#636). Only their admin forms count, not pages
                // that refresh by themselves.
                if csrf::needs_check(request.method())
                    && is_admin_path(request.uri().path())
                    && matches!(
                        session,
                        crate::auth::Session::Admin(_) | crate::auth::Session::TwoStepAdmin(_)
                    )
                    && state.auth.note_admin_action(&token, now()).await.is_err()
                {
                    return unavailable();
                }
                request.extensions_mut().insert(session);
                request.extensions_mut().insert(SessionToken::new(token));
            }
            Ok(None) => {}
            Err(_) => return unavailable(),
        }
    }
    // Online, the admin may keep Bottleship's admin pages to the home network or
    // VPN (f71). Admins away from home see a page saying so; the way back
    // is to connect from home, or `bottleship offline` on the server.
    let admin_shut = exposure == Exposure::Online
        && gate_settings.admin_home_only
        // Only ever switched on while trusted; if trust went, it can't lock
        // the admins out of the page that restores it.
        && gate_settings.home_trust.trusts(arrived.proxy)
        && !arrived.at_home(&state.home_networks);
    if admin_shut && is_admin_path(request.uri().path()) {
        return (
            StatusCode::FORBIDDEN,
            "Bottleship's admin pages only open from the home network (or its VPN). Connect from home and try again.",
        )
            .into_response();
    }

    // Every page in this request shows the site's current name.
    // The site being visited: its name, look, tagline and icon.
    let site_auth = state.auth.in_site(visited);
    let Ok(settings) = site_auth.site_settings().await else {
        return unavailable();
    };
    let Ok(look) = site_auth.look().await else {
        return unavailable();
    };
    let zone = crate::auth::time_zone(&settings.time_zone).unwrap_or(jiff::tz::TimeZone::UTC);
    let seen_at = now();
    let banners = running::banners(
        &state,
        request.extensions().get::<crate::auth::Session>(),
        visited,
        &zone,
        seen_at,
    )
    .await;
    let signed_in = request.extensions().get::<crate::auth::Session>();
    let personal = match signed_in {
        Some(session) => match state.auth.personal_look(session.account_id()).await {
            Ok(personal) => personal,
            Err(_) => return unavailable(),
        },
        None => crate::auth::PersonalLook::default(),
    };
    // A fun theme's colour set (step 26): the person's own, else the
    // site's, else the theme's own. Only a key from the live theme's own
    // list reaches the page.
    let downloaded_sets: Option<Arc<[crate::theme::scene::ColourSet]>> =
        if crate::theme::builtin::get(&look.theme).is_some() {
            None
        } else {
            match site_auth.downloaded_sets(&look.theme).await {
                Ok(sets) => sets.map(Into::into),
                Err(_) => return unavailable(),
            }
        };
    let live_sets = downloaded_sets
        .as_deref()
        .unwrap_or_else(|| crate::theme::scene::sets(&look.theme));
    let colour_set = if !live_sets.is_empty() {
        let person = match signed_in {
            Some(session) => match state.auth.personal_colour_set(session.account_id()).await {
                Ok(set) => set,
                Err(_) => return unavailable(),
            },
            None => None,
        };
        crate::theme::scene::chosen_of(live_sets, person.as_deref(), look.colour_set.as_deref())
            .map(|set| set.key.as_str().into())
    } else {
        None
    };
    let session_seen = request.extensions().get::<crate::auth::Session>().cloned();
    let cookie_mode = shell::mode_from_cookie(
        hosted::cookie_value(request.headers(), shell::mode_cookie_name(exposure)).as_deref(),
    );
    let path = request.uri().path();
    let wants_shell = needs_shell(path);
    // The invite pages, and a shared network map, are the plain page for everyone, signed in or not
    // (2026-12-13: an admin who opened one got the whole menu around it).
    let joining = path == pages::common::JOIN
        || path == pages::common::SHARED_MAP
        || path
            .strip_prefix(pages::common::JOIN)
            .is_some_and(|rest| rest.starts_with('/'));
    let shell = if joining {
        shell::Shell {
            mode: cookie_mode,
            signed_in_plain: session_seen.is_some(),
            ..shell::Shell::default()
        }
    } else if wants_shell {
        let reach = shell::Reach {
            online: exposure == Exposure::Online,
            host: request
                .headers()
                .get(axum::http::header::HOST)
                .and_then(|host| host.to_str().ok())
                .map(str::to_string),
            at_home: if arrived.via_caddy {
                arrived.at_home(&state.home_networks)
            } else {
                crate::net::home_network_check(
                    arrived.visitor,
                    request.headers(),
                    &state.home_networks,
                )
                .is_ok()
            },
        };
        // Only a site's own settings pages choose a site (`?site=`); everything else is
        // the main site's until other domains are served.
        let asked_site = site_scope::is_per_site(request.uri().path())
            .then(|| {
                request.uri().query().and_then(|query| {
                    form::FormAnswers::parse(query)
                        .get("site")
                        .map(str::to_string)
                })
            })
            .flatten();
        // The bell's list, on any page (`?bell=new`, `all` or an id).
        let asked_bell = request.uri().query().and_then(|query| {
            form::FormAnswers::parse(query)
                .get("bell")
                .map(str::to_string)
        });
        match shell::build(
            &state,
            session_seen.as_ref(),
            cookie_mode,
            &reach,
            asked_site.as_deref(),
            asked_bell.as_deref(),
        )
        .await
        {
            Ok(shell) => shell,
            Err(_) => return unavailable(),
        }
    } else {
        shell::Shell::default()
    };
    // A container page under another address keeps the Containers side menu.
    let beside = match &session_seen {
        Some(crate::auth::Session::Admin(_) | crate::auth::Session::TwoStepAdmin(_))
            if wants_shell && on_main && !joining =>
        {
            pages::containers_section::beside_for(
                &state.db,
                request.uri().path(),
                request.uri().query().unwrap_or(""),
            )
            .await
        }
        _ => None,
    };
    // The Containers menu is folded in this browser: only its cookie says so.
    let shell = shell::Shell {
        admin_shut,
        section_folded: hosted::cookie_value(
            request.headers(),
            shell::section_cookie_name(exposure),
        )
        .as_deref()
            == Some("1"),
        beside,
        logs_view: hosted::cookie_value(request.headers(), logs_view::cookie_name(exposure))
            .map(|text| logs_view::LogsView::from_cookie(&text))
            .unwrap_or_default(),
        ..shell
    };
    // On another site's domain, every page shows that site's things.
    // On another site's domain, every page shows that site's things, and
    // never Settings' frame: Settings are on the main domain.
    let shell = if on_main {
        shell
    } else {
        shell::Shell {
            site: visited,
            mode: cookie_mode,
            ..shell::Shell::default()
        }
    };
    // The tagline and the icon are only drawn in the frame.
    let (tagline, icon_version) = if wants_shell {
        let (Ok(tagline), Ok(icon_version)) = (
            site_auth.tagline().await,
            site_auth.site_icon_version().await,
        ) else {
            return unavailable();
        };
        (tagline, icon_version)
    } else {
        (String::new(), None)
    };
    // What's new after an update (#491): signed-in people, on Bottleship's
    // own pages, when a page is opened. A problem reading it shows nothing
    // (never worth a broken page).
    let whats_new_admin = matches!(
        signed_in,
        Some(crate::auth::Session::Admin(_) | crate::auth::Session::TwoStepAdmin(_))
    );
    let whats_new = match signed_in {
        Some(session)
            if on_main
                && wants_shell
                && request.method() == axum::http::Method::GET
                && !pages::whats_new::never_here(request.uri().path()) =>
        {
            match state
                .auth
                .whats_new_for(session.account_id(), whats_new_admin)
                .await
            {
                Ok(notes) => notes.into(),
                Err(error) => {
                    log_problem(&error);
                    std::sync::Arc::from([])
                }
            }
        }
        _ => std::sync::Arc::from([]),
    };
    let traefik = if signed_in.is_some() && wants_shell {
        match state.traefik.is_on().await {
            Ok(on) => on,
            Err(_) => return unavailable(),
        }
    } else {
        false
    };
    // After anything an admin did, whatever came of it.
    let catch_up = whats_new_admin && csrf::needs_check(request.method());
    let mut ui = ui::Ui {
        traefik,
        traefik_behind: traefik && whats_new_admin && state.traefik.behind().is_some(),
        whats_new,
        whats_new_admin,
        tagline: tagline.into(),
        icon_version,
        shell,
        banners,
        personal,
        public_page: signed_in.is_none(),
        look_version: look.version,
        colour_set,
        downloaded_sets,
        theme_downloads: state.themes.is_some(),
        theme_has_dark: theme::has_dark(&state, &look.theme).await,
        top_bar: crate::theme::top_bar::TopBar::from_stored(look.top_bar.as_deref()),
        globe: look
            .globe
            .as_deref()
            .and_then(crate::theme::globe::Globe::parse)
            .unwrap_or_default(),
        motion_script: crate::theme::manifest::Motion::needs_script(
            look.motion.as_deref(),
            &look.theme,
        ),
        theme: look.theme.as_str().into(),
        custom_css_version: look.custom_css_version.map(Into::into),
        plugin_css: look
            .plugin_css
            .into_iter()
            .map(|(key, version)| (key.into(), version))
            .collect(),
        plain_look: has_cookie(request.headers(), theme::plain_look_cookie_name(exposure)),
        time_zone: zone,
        site_name: settings.site_name.into(),
        site_description: settings.description.into(),
        logo_version: look.logo_version,
        home_network_only: exposure == Exposure::HomeNetworkOnly,
        here: request
            .uri()
            .path_and_query()
            .map_or("/", |here| here.as_str())
            .into(),
        came_from: confirm::page_behind(&request).unwrap_or_default().into(),
        ..ui::Ui::default()
    };

    // The whole site in maintenance (step 22, f16): visitors see "Back
    // soon"; admins and Co-Admins get in, with a notice. Signing in, the
    // account page and the admin pages are never put in maintenance.
    if !running::stays_open(request.uri().path()) {
        match state.maintenance().first_on(&[Place::Site]).await {
            Err(_) => return unavailable(),
            Ok(None) => {}
            Ok(Some(notice)) => {
                let is_admin = matches!(
                    request.extensions().get::<crate::auth::Session>(),
                    Some(crate::auth::Session::Admin(_) | crate::auth::Session::TwoStepAdmin(_))
                );
                if is_admin {
                    ui.in_maintenance = true;
                } else {
                    return ui
                        .scope(async move {
                            pages::back_soon::show(&ui::Ui::current(), &notice, seen_at)
                        })
                        .await;
                }
            }
        }
    }

    // Someone whose account an admin made must choose their own password
    // before anything else (2026-11-12). Only the password form, signing
    // out and the stylesheet stay open to them meanwhile.
    let to_check = {
        let path = request.uri().path();
        let open_anyway = [
            pages::common::ACCOUNT,
            pages::common::CHANGE_PASSWORD,
            pages::common::SIGN_OUT,
            ui::FAVICON_PATH,
            ui::STYLESHEET_PATH,
            theme::THEME_PATH,
            theme::PAGE_THEME_PATH,
            theme::CUSTOM_CSS_PATH,
            theme::THEME_OFF_PATH,
            theme::THEME_ON_PATH,
        ]
        .contains(&path)
            // Files the page itself needs, as `running::stays_open` lets through.
            || path.starts_with("/static/")
            || path == crate::theme::look::BACKGROUND_PATH;
        request
            .extensions()
            .get::<crate::auth::Session>()
            .map(crate::auth::Session::account_id)
            .filter(|_| !open_anyway)
    };
    if let Some(account) = to_check {
        match state.auth.must_change_password(account).await {
            Err(_) => return unavailable(),
            Ok(true) => {
                let to = choose_password_first(&ui.here, request.method());
                return ui.scope(async move { pages::common::redirect(&to) }).await;
            }
            Ok(false) => {}
        }
    }
    // What a successful view of a public page counts as (step 22, f17).
    let to_count = running::ToCount::of(
        request.method(),
        request.uri().path(),
        request.uri().query(),
        request.headers(),
        request.extensions().get::<crate::auth::Session>(),
        arrived.visitor,
        arrived.at_home(&state.home_networks),
    );
    let chosen_site = ui.shell.site;
    let mut response = if not_here {
        ui.scope(not_found_here(state.clone(), request)).await
    } else {
        ui.scope(next.run(request)).await
    };
    if catch_up {
        // It goes on by itself when this takes longer; every admin page says
        // so until Traefik has it ([`ui::Ui::traefik_behind`]).
        let sent = state.traefik.catch_up(now());
        if let Ok(Err(error)) = tokio::time::timeout(TRAEFIK_WAIT, sent).await {
            log_problem(&error);
        }
    }
    // A redirect from one of a site's settings pages keeps the site.
    if on_main
        && chosen_site != crate::hub_site::HubSiteId::MAIN
        && let Some(location) = response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|location| location.to_str().ok())
            .and_then(|location| site_scope::carry_in_location(location, chosen_site))
        && let Ok(location) = HeaderValue::from_str(&location)
    {
        response
            .headers_mut()
            .insert(axum::http::header::LOCATION, location);
    }
    if let Some(to_count) = to_count {
        to_count.count(&state, response.status(), seen_at);
    }
    if exposure == Exposure::Online {
        // Online, Bottleship is reached over HTTPS. Telling browsers to insist on
        // it stops a later plain-HTTP link from sending the login cookie's
        // companion requests in the clear.
        response.headers_mut().insert(
            STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    response
}

/// A request on another site's domain that the domain doesn't answer
/// (step 48c): that site's redirects, else its "not found" page. Never the
/// route the address would reach on the main domain.
async fn not_found_here(state: AppState, request: Request) -> Response {
    let (mut parts, _body) = request.into_parts();
    let method = parts.method.clone();
    let uri = parts.uri.clone();
    match <Context as axum::extract::FromRequestParts<AppState>>::from_request_parts(
        &mut parts, &state,
    )
    .await
    {
        Ok(context) => pages::not_found::show(context, method, uri).await,
        Err(refused) => refused,
    }
}

/// Where someone who must choose their own password first is sent. The
/// page they were opening goes along as `next`, so they still land on it
/// afterwards (2026-11-12: you land on the page you were trying to open).
fn choose_password_first(here: &str, method: &axum::http::Method) -> String {
    const FORM: &str = "/account?notice=choose_password";
    // Only a page someone was opening is worth going back to: not a form
    // they sent, and not the front door (`/` is where they'd land anyway).
    if method != axum::http::Method::GET || here == "/" {
        return FORM.to_string();
    }
    match pages::common::next_page(here) {
        Some(next) => format!("{FORM}&next={}", form::percent_encode(&next)),
        None => FORM.to_string(),
    }
}

/// Bottleship's admin pages: `/admin` and everything under it, and the
/// admins' views that live outside it (Machines and Containers; audit
/// 2026-11-30, #390: "admin pages only from home" missed them). A test
/// checks every admin route in the router is covered.
pub(crate) fn is_admin_path(path: &str) -> bool {
    // Every page under /machines is an admin page (the list, a machine, a
    // container's page and logs, storage, bulk changes): the whole prefix,
    // so a new one can't slip past the home-only gate (f71).
    path == "/admin"
        || path.starts_with("/admin/")
        || path == pages::common::MACHINES
        || path.starts_with("/machines/")
        || path == pages::common::CONTAINERS
        || path.starts_with("/containers/")
}

fn database_unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Bottleship can't reach its database right now.",
    )
        .into_response()
}

/// The real connection's address, recorded by the server for each request.
fn connection_address(request: &Request) -> Option<IpAddr> {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(peer)| peer.ip())
}

fn no_connection_address() -> Response {
    // If the server wasn't started in a way that records it, refuse rather
    // than guess.
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Bottleship could not tell where this request came from.",
    )
        .into_response()
}

/// The current mode (home network only, or online).
pub(crate) async fn current_exposure(state: &AppState) -> Result<Exposure, Box<Response>> {
    state
        .auth
        .exposure()
        .await
        .map_err(|_| Box::new(database_unavailable()))
}

/// The first check on every request, for Bottleship's pages and hosted websites
/// alike. Works out where the request came from (see [`crate::net::arrival`])
/// and refuses what the current mode doesn't allow:
///
/// - Home-network mode: anything that looks like it arrived from the
///   internet (see [`crate::net`]), and anything Caddy passes on (with a page
///   saying Bottleship isn't online yet; the Caddy screen notes that it arrived).
/// - Online: anything that didn't come through Caddy, or came over plain
///   http. The one exception is `/healthz` from the server itself, so a
///   container health check keeps working.
pub(crate) fn arrival_check<'a>(
    state: &'a AppState,
    request: &Request,
) -> impl Future<Output = Result<(Exposure, Arrival, GateSettings), Box<Response>>> + Send + use<'a>
{
    // Only what is needed is kept across the waits that follow: a request's
    // body can't be shared between threads.
    let peer = connection_address(request);
    let headers = request.headers().clone();
    let health_path = request.uri().path() == "/healthz";
    async move { arrival_check_parts(state, peer, &headers, health_path).await }
}

async fn arrival_check_parts(
    state: &AppState,
    peer: Option<IpAddr>,
    headers: &HeaderMap,
    health_path: bool,
) -> Result<(Exposure, Arrival, GateSettings), Box<Response>> {
    let exposure = current_exposure(state).await?;
    let gate_settings = state
        .caddy
        .gate_settings()
        .await
        .map_err(|_| Box::new(database_unavailable()))?;
    let Some(peer) = peer else {
        return Err(Box::new(no_connection_address()));
    };
    let edge = &state.caddy;
    let checked_at = now();
    let mut found = arrival(
        peer,
        headers,
        gate_settings.proxy_key.as_deref(),
        &state.home_networks,
    );
    // Just after "Make a new key", Caddy may still send the old one.
    if let (Ok(direct), Some((old_key, until))) = (&found, &gate_settings.previous_key)
        && !direct.via_caddy
        && checked_at <= *until
    {
        found = arrival(peer, headers, Some(old_key), &state.home_networks);
    }
    let mut arrived = found.map_err(|_| {
        edge.note_edge(EdgeKind::BrokenHeaders, peer, checked_at);
        Box::new(refuse(
            StatusCode::BAD_REQUEST,
            CaddyRefusal::BrokenProxyHeaders,
        ))
    })?;
    if arrived.via_caddy {
        // Home addresses from the proxy count only once the outside check
        // passed for it (see `crate::caddy::home_trust`), and never when
        // another proxy stood before Caddy (step 28).
        // Only Caddy's own headers are known (Traefik and nginx send X-Real-IP).
        let before_caddy =
            arrived.proxy == crate::net::Proxy::Caddy && crate::net::proxy_before_caddy(headers);
        arrived.home_trusted = gate_settings.home_trust.trusts(arrived.proxy) && !before_caddy;
        // Bottleship's own look at its address from outside (#632): what it
        // came to find out is noted, and it is no visitor.
        let own_look = state.caddy.is_outside_look(headers);
        if arrived.proxy == crate::net::Proxy::Caddy {
            state.caddy.note_caddy_at(peer);
        }
        if own_look {
            state.caddy.outside_arrived(
                arrived.visitor,
                peer,
                headers.contains_key("cf-connecting-ip"),
            );
        }
        if before_caddy && !gate_settings.front_proxy_expected && !own_look {
            edge.note_edge(EdgeKind::ProxyBeforeCaddy, arrived.visitor, checked_at);
        }
        // A Cloudflare tunnel hands every visit to Caddy itself, so Caddy
        // reports one home address for everyone (#421): counted, so the
        // Proxy page can offer to take visitors' real addresses from it.
        if before_caddy
            && headers.contains_key("cf-connecting-ip")
            && crate::net::is_home_address(arrived.visitor, &state.home_networks)
        {
            state.caddy.note_tunnel_visit(arrived.visitor, checked_at);
        }
        if !own_look
            && !state.caddy.is_self_test(headers)
            && let Err(error) = state
                .caddy
                .note_visit(
                    &arrived,
                    peer,
                    &state.home_networks,
                    &gate_settings.home_trust,
                    checked_at,
                )
                .await
        {
            log_problem(&error);
        }
    }

    match exposure {
        Exposure::HomeNetworkOnly => {
            if arrived.via_caddy {
                state.caddy.saw_caddy(checked_at);
                return Err(Box::new(refuse(
                    StatusCode::FORBIDDEN,
                    CaddyRefusal::NotOnlineYet,
                )));
            }
            if let Err(refusal) = home_network_check(peer, headers, &state.home_networks) {
                let kind = if carries_any_key(headers, &gate_settings, checked_at) {
                    EdgeKind::KeyFromOutside
                } else {
                    match refusal {
                        HomeRefusal::OutsideAddress => EdgeKind::OutsideAtHome,
                        HomeRefusal::CameThroughProxy => EdgeKind::ProxyAtHome,
                        HomeRefusal::PublicName => EdgeKind::PublicNameAtHome,
                    }
                };
                edge.note_edge(kind, peer, checked_at);
                return Err(Box::new(
                    (StatusCode::FORBIDDEN, refusal.message()).into_response(),
                ));
            }
            // #497: kept to notice a network that hides who is visiting.
            edge.note_direct_visit(peer);
        }
        Exposure::Online => {
            if !arrived.via_caddy {
                let health_check = health_path && is_home_address(peer, &state.home_networks);
                if !health_check {
                    let kind = if carries_any_key(headers, &gate_settings, checked_at) {
                        EdgeKind::KeyFromOutside
                    } else {
                        EdgeKind::NotThroughCaddy
                    };
                    edge.note_edge(kind, peer, checked_at);
                    return Err(Box::new(refuse(
                        StatusCode::FORBIDDEN,
                        CaddyRefusal::NotThroughCaddy,
                    )));
                }
            } else if arrived.scheme != Scheme::Https {
                return Err(Box::new(refuse(
                    StatusCode::FORBIDDEN,
                    CaddyRefusal::NotHttps,
                )));
            }
        }
    }
    Ok((exposure, arrived, gate_settings))
}

/// The current key, or the previous one while it still counts (step 28).
fn carries_any_key(headers: &HeaderMap, gate: &GateSettings, now: i64) -> bool {
    crate::net::carries_key(headers, gate.proxy_key.as_deref())
        || gate.previous_key.as_ref().is_some_and(|(key, until)| {
            now <= *until && crate::net::carries_key(headers, Some(key))
        })
}

fn refuse(status: StatusCode, refusal: CaddyRefusal) -> Response {
    (status, refusal.message()).into_response()
}

/// The name of the login cookie.
///
/// Online, the `__Host-` prefix makes browsers refuse the cookie unless it
/// came over HTTPS from exactly this address, so another subdomain can't
/// plant or read it. On the home network Bottleship is plain HTTP, where that
/// prefix can't work, so the cookie has an ordinary name.
pub fn session_cookie_name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::HomeNetworkOnly => "bottleship_session",
        Exposure::Online => "__Host-bottleship_session",
    }
}

/// The `Set-Cookie` value that logs a browser in.
pub fn session_cookie(exposure: Exposure, token: &str) -> String {
    let name = session_cookie_name(exposure);
    let secure = match exposure {
        Exposure::HomeNetworkOnly => "",
        Exposure::Online => "; Secure",
    };
    format!("{name}={token}; Path=/; Max-Age={SESSION_MAX_SECONDS}; HttpOnly; SameSite=Lax{secure}")
}

/// The `Set-Cookie` value that logs a browser out.
pub fn clear_session_cookie(exposure: Exposure) -> String {
    let name = session_cookie_name(exposure);
    let secure = match exposure {
        Exposure::HomeNetworkOnly => "",
        Exposure::Online => "; Secure",
    };
    format!("{name}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure}")
}

/// Finds the login token among a request's cookies. Only the cookie name for
/// the current mode is accepted: once Bottleship is online, a leftover plain-HTTP
/// cookie from home-network days is ignored.
/// Whether the request carries a cookie of this name, whatever its value.
fn has_cookie(headers: &HeaderMap, wanted: &str) -> bool {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|text| text.split(';'))
        .any(|pair| pair.split('=').next().map(str::trim) == Some(wanted))
}

fn session_token(headers: &HeaderMap, exposure: Exposure) -> Option<String> {
    let wanted = session_cookie_name(exposure);
    let mut found = None;
    for header in headers.get_all(COOKIE) {
        let Ok(text) = header.to_str() else {
            continue;
        };
        for pair in text.split(';') {
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            if name.trim() == wanted {
                if found.is_some() {
                    // Two cookies with the login name: one may have been
                    // planted. Trust neither.
                    return None;
                }
                found = Some(value.trim().to_string());
            }
        }
    }
    found.filter(|token| !token.is_empty())
}

/// Used by the container's health check: "ok" only if the database answers.
/// Says nothing about versions or settings, since anyone can call it.
async fn healthz(State(state): State<AppState>) -> (StatusCode, &'static str) {
    let answer = state
        .db
        .read(|connection| connection.query_row("SELECT 1", [], |row| row.get::<_, i64>(0)))
        .await;

    match answer {
        Ok(_) => (StatusCode::OK, "ok"),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "database unavailable"),
    }
}

#[cfg(test)]
mod tests;
