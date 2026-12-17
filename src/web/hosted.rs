//! Serving the websites Bottleship hosts (roadmap step 7, f24).
//!
//! This runs before anything else for every request. If the address the
//! browser asked for (the `Host` header) belongs to a hosted site, the site
//! answers and Bottleship's own pages are never reached: `blog.example.com/admin`
//! is the site's `/admin`, not Bottleship's. Requests for any other address go on
//! to Bottleship as usual.
//!
//! Site requests skip Bottleship's login lookup entirely. A site's pages may run
//! their own scripts, so they must never be handed anything of Bottleship's.
//!
//! A site that isn't open to everyone (step 8) checks a pass cookie of its
//! own on every request; see [`crate::sites::visitors`] for how a signed-in
//! person gets one.

use axum::extract::{Request, State};
use axum::http::header::{
    ACCEPT_RANGES, ALLOW, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE,
    CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, HOST, IF_NONE_MATCH, LOCATION, REFERRER_POLICY,
    STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use axum::http::HeaderMap;
use axum::http::header::{COOKIE, SET_COOKIE};

use crate::access::may_see;
use crate::auth::{Exposure, SESSION_MAX_SECONDS};
use crate::maintenance::{Notice, Place as Switch};
use crate::redirects::Place;
use crate::sites::visitors::Door;
use crate::sites::{Found, SiteFile, host_name};
use crate::visits::Who;
use crate::web::{AppState, arrival_check, log_problem, now};

/// Where a site swaps Bottleship's one-time ticket for its own pass cookie. The
/// leading dot keeps it out of the way of any real page on the site.
pub const PASS_PATH: &str = "/.bottleship/pass";

/// The pass cookie's name. Online, `__Host-` makes browsers refuse it unless
/// it came over HTTPS from exactly this address.
fn pass_cookie_name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::HomeNetworkOnly => "bottleship_site_pass",
        Exposure::Online => "__Host-bottleship_site_pass",
    }
}

/// Runs before every request: a hosted site's address gets the site.
pub(super) async fn sites_first(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let host = request
        .headers()
        .get(HOST)
        .and_then(|host| host.to_str().ok())
        .and_then(host_name);
    let Some(host) = host else {
        return next.run(request).await;
    };
    let sites = state.sites();
    let door = match sites.door(host.clone()).await {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        Ok(None) => return next.run(request).await,
        Ok(Some(door)) => door,
    };

    // The same rules as Bottleship's own pages: home network only, or online
    // through Caddy over https.
    let (exposure, arrived) = match arrival_check(&state, &request).await {
        Ok((exposure, arrived, _)) => (exposure, arrived),
        Err(refused) => return *refused,
    };
    // Online, only websites with public addresses are served: the ones
    // Bottleship's Caddy file names. (Caddy routes only those here anyway.)
    if exposure == Exposure::Online && crate::caddy::check_domain(&host).is_err() {
        return plain(StatusCode::MISDIRECTED_REQUEST, "Not found");
    }

    let response = if request.method() != Method::GET && request.method() != Method::HEAD {
        // A hosted site is files only: nothing on it can be sent a form.
        let mut response = plain(StatusCode::METHOD_NOT_ALLOWED, "Not allowed");
        response
            .headers_mut()
            .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
        response
    } else {
        // Only owned copies are kept from here on: the request itself can't
        // be held while waiting for the database.
        let asked = Asked {
            path: request.uri().path().to_string(),
            query: request.uri().query().map(str::to_string),
            headers: request.headers().clone(),
        };
        let counts_views = request.method() == Method::GET;
        drop(request);
        if !door.access.is_public() && asked.path == PASS_PATH {
            if asked
                .query
                .as_deref()
                .is_some_and(crate::web::bind::is_probe)
            {
                probed(&state, &door, &asked, exposure).await
            } else {
                take_ticket(&state, &door, &asked, exposure).await
            }
        } else if let Some(robots) = private_robots(&state, &door, &asked).await {
            robots
        } else {
            match visitor_may_enter(&state, &door, &asked.headers, exposure).await {
                Entry::Unavailable => unavailable(),
                Entry::SignInFirst => to_bottleship(&state, &door, &asked, exposure).await,
                // Exactly what a missing page says, so a guess shows nothing.
                Entry::NotForYou => plain(StatusCode::NOT_FOUND, "Not found"),
                Entry::Welcome(visitor) => {
                    welcome(
                        &state,
                        &door,
                        &asked,
                        &visitor,
                        &arrived,
                        counts_views,
                        exposure,
                    )
                    .await
                }
            }
        }
    };

    // Embeds from allowed sites wait for a click (#464).
    let mut response = crate::web::page_files::with_click_to_load(response, &door.allowed).await;
    if !door.access.is_public() {
        // A private site's pages must not be kept by shared caches. A page
        // filled from tables that is "no-store" keeps being that.
        let kept = private_cache_control(response.headers().get(CACHE_CONTROL));
        response.headers_mut().insert(CACHE_CONTROL, kept);
        // And not listed by search engines, as a second guard.
        response.headers_mut().insert(
            HeaderName::from_static("x-robots-tag"),
            HeaderValue::from_static("noindex"),
        );
    }
    let headers = response.headers_mut();
    for (name, value) in SITE_HEADERS {
        headers.insert(name, HeaderValue::from_static(value));
    }
    if let Ok(policy) = HeaderValue::from_str(&site_content_policy(&door.allowed)) {
        headers.insert(CONTENT_SECURITY_POLICY, policy);
    }
    if exposure == Exposure::Online {
        headers.insert(
            STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    response
}

/// The `Cache-Control` of a page of a site that is not open to everyone:
/// `private, no-cache`, unless the page already said `no-store` (a page
/// filled with a table's words), which is stronger and stays.
fn private_cache_control(existing: Option<&HeaderValue>) -> HeaderValue {
    match existing {
        Some(value) if value.as_bytes().windows(8).any(|part| part == b"no-store") => value.clone(),
        _ => HeaderValue::from_static("private, no-cache"),
    }
}

/// The generated `robots.txt` of a site that is not open to everyone, which
/// crawlers must get before any sign-in check (they would otherwise see
/// only a redirect to a sign-in page and learn nothing). Only Bottleship's own
/// file: a site whose zip has a `robots.txt` keeps it behind the check.
async fn private_robots(state: &AppState, door: &Door, asked: &Asked) -> Option<Response> {
    if door.access.is_public() || asked.path != "/robots.txt" {
        return None;
    }
    match state
        .sites()
        .find(door.version, "robots.txt".to_string())
        .await
    {
        Err(error) => {
            log_problem(&error);
            Some(unavailable())
        }
        Ok(Found::Missing(_)) => Some(generated(
            "text/plain; charset=utf-8",
            crate::web::seo::website_robots_text(None),
        )),
        Ok(_) => None,
    }
}

/// What was asked for, kept from the request.
struct Asked {
    path: String,
    query: Option<String>,
    headers: HeaderMap,
}

/// A visitor who may see the site: its files, unless it is in maintenance
/// (or the whole site is) and the visitor isn't an admin Bottleship can tell.
/// A successful view of a page is counted (step 22, f17).
async fn welcome(
    state: &AppState,
    door: &Door,
    asked: &Asked,
    visitor: &Option<Known>,
    arrived: &crate::net::Arrival,
    counts_views: bool,
    exposure: Exposure,
) -> Response {
    let address = arrived.visitor;
    let at_home = arrived.at_home(&state.home_networks);
    let places = [Switch::Site, Switch::Website(door.site)];
    match state.maintenance().first_on(&places).await {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        Ok(Some(notice)) if !visitor.as_ref().is_some_and(|known| known.admin) => {
            return back_soon(state, &notice).await;
        }
        Ok(_) => {}
    }
    let viewer = visitor
        .as_ref()
        .map_or(crate::access::Viewer::Anonymous, |known| {
            known.viewer.clone()
        });
    let response = serve(state, door, asked, exposure, &viewer).await;
    let is_page = response.status() == StatusCode::OK
        && response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|kind| kind.to_str().ok())
            .is_some_and(|kind| kind.starts_with("text/html"));
    if counts_views && is_page {
        let agent = asked
            .headers
            .get(axum::http::header::USER_AGENT)
            .and_then(|agent| agent.to_str().ok())
            .unwrap_or("");
        let who = match visitor {
            Some(known) => Who::Account(known.account),
            None => Who::Stranger { address, agent },
        };
        let seen = crate::visits::Seen {
            agent,
            referer: asked
                .headers
                .get(axum::http::header::REFERER)
                .and_then(|referer| referer.to_str().ok()),
            query: asked.query.as_deref(),
            address: Some(address),
            at_home,
            own: &[door.address.as_str()],
        };
        state.visits.view_seen(
            now(),
            &format!("site:{}", door.address),
            &asked.path,
            who,
            &seen,
        );
    }
    response
}

/// A website (or the whole site) in maintenance: a short page of its own,
/// status 503, and `Retry-After` when the admin gave an expected end.
async fn back_soon(state: &AppState, notice: &Notice) -> Response {
    let zone = match state.auth.site_settings().await {
        Ok(settings) => {
            crate::auth::time_zone(&settings.time_zone).unwrap_or(jiff::tz::TimeZone::UTC)
        }
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
    };
    let until = notice
        .until
        .map(|until| crate::web::clock::Moment::in_zone(until, &zone).shown);
    let page = crate::maintenance::site_page_html(&notice.message, until.as_deref());
    let mut response = (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (CONTENT_TYPE, "text/html; charset=utf-8"),
            (CACHE_CONTROL, "no-store"),
        ],
        page,
    )
        .into_response();
    crate::web::running::retry_after_header(&mut response, notice.until, now());
    response
}

/// The site's own files, for a visitor who may see them.
async fn serve(
    state: &AppState,
    door: &Door,
    asked: &Asked,
    exposure: Exposure,
    viewer: &crate::access::Viewer,
) -> Response {
    let Some(path) = decoded_path(&asked.path) else {
        return plain(StatusCode::NOT_FOUND, "Not found");
    };
    match state.sites().find(door.version, path.clone()).await {
        Err(error) => {
            log_problem(&error);
            unavailable()
        }
        Ok(Found::File(file)) => {
            if let Some(filled) =
                with_placeholders(state, &file, &door.access, viewer, asked.query.as_deref()).await
            {
                return filled;
            }
            file_answer(StatusCode::OK, &file, &asked.headers).await
        }
        Ok(Found::Folder) => add_slash(asked),
        Ok(Found::Missing(page)) => missing(state, door, asked, exposure, &path, page).await,
    }
}

/// The largest HTML file whose collection placeholders are filled in.
/// Bigger ones are sent as they are, so memory doesn't grow with uploads.
const FILL_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// An HTML file of up to [`FILL_MAX_BYTES`] holding `{{bs:` placeholders
/// (step 27b), with each filled from a collection that everyone who may open
/// this site may also see (anything else is empty; see
/// [`crate::access::Access::covers`]). It is never decided by the one
/// visitor: whoever can put a page on a site could read, through an admin
/// who opens it, what only admins may see. `None`: send the file as it is.
/// The answer is never kept by any cache (it changes with the data) and has
/// no parts or cache tag.
async fn with_placeholders(
    state: &AppState,
    file: &crate::sites::SiteFile,
    site: &crate::access::Access,
    viewer: &crate::access::Viewer,
    query: Option<&str>,
) -> Option<Response> {
    let lower = file.path.to_ascii_lowercase();
    if file.size > FILL_MAX_BYTES || !(lower.ends_with(".html") || lower.ends_with(".htm")) {
        return None;
    }
    // With no collection at all (most sites), files are never read here.
    match state.collections().any().await {
        Ok(true) => {}
        Ok(false) => return None,
        Err(error) => {
            log_problem(&error);
            return None;
        }
    }
    let bytes = match &file.body {
        crate::sites::FileBody::Stored(data) => data.clone(),
        crate::sites::FileBody::OnDisk(path) => match tokio::fs::read(path).await {
            Ok(bytes) => bytes,
            Err(error) => {
                log_problem(&error);
                return None;
            }
        },
    };
    let html = String::from_utf8(bytes).ok()?;
    let has_tags = html.to_ascii_lowercase().contains("<bottleship-block");
    if !html.contains("{{bs:") && !has_tags {
        return None;
    }
    let shapes = match state.auth.plugin_shapes().await {
        Ok(shapes) => shapes,
        Err(error) => {
            log_problem(&error);
            Vec::new()
        }
    };
    let mut found = std::collections::HashMap::new();
    for slug in crate::collections::placeholder_slugs(&html) {
        let Ok(Some((collection, rows))) = state.collections().with_rows(&slug).await else {
            continue;
        };
        // Only a table everyone who may open this site may see, and only
        // while its plugin is on.
        if !collection.access.covers(site) {
            continue;
        }
        let Some((block, _)) =
            crate::web::pages::collection_blocks::block_from(&shapes, &collection)
        else {
            continue;
        };
        found.insert(slug, (collection, rows, Some(block)));
    }
    // Filled away from the threads that answer requests: a page of
    // placeholders and tables is real work.
    let filled = match tokio::task::spawn_blocking(move || {
        crate::collections::fill_placeholders(&html, &|slug| found.get(slug))
    })
    .await
    {
        Ok(filled) => filled,
        Err(error) => {
            log_problem(&error);
            return None;
        }
    };
    let filled = if has_tags {
        fill_table_tags(state, &filled, viewer, query).await
    } else {
        filled
    };
    let mut response = (StatusCode::OK, filled).into_response();
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Some(response)
}

/// An own HTML page's file with its table tags filled in (#523 task 4), or
/// `None` to send it as it is (not HTML, too big, or no tag in it). Own pages
/// are shown without a cookie, so only tables open to everyone are drawn.
pub(crate) async fn with_table_tags(
    state: &AppState,
    file: &crate::sites::SiteFile,
    query: Option<&str>,
) -> Option<Response> {
    let lower = file.path.to_ascii_lowercase();
    if file.size > FILL_MAX_BYTES || !(lower.ends_with(".html") || lower.ends_with(".htm")) {
        return None;
    }
    let bytes = match &file.body {
        crate::sites::FileBody::Stored(data) => data.clone(),
        crate::sites::FileBody::OnDisk(path) => match tokio::fs::read(path).await {
            Ok(bytes) => bytes,
            Err(error) => {
                log_problem(&error);
                return None;
            }
        },
    };
    let html = std::str::from_utf8(&bytes).ok()?;
    if !html.to_ascii_lowercase().contains("<bottleship-block") {
        return None;
    }
    let filled = fill_table_tags(state, html, &crate::access::Viewer::Anonymous, query).await;
    let mut response = (StatusCode::OK, filled).into_response();
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Some(response)
}

/// The month a visitor moved a table's calendar to, from the web address
/// (`?m-<table>=2026-12`).
fn month_in(query: Option<&str>, slug: &str) -> Option<String> {
    let name = ["m-", slug, "="].concat();
    query?
        .split('&')
        .find_map(|part| part.strip_prefix(name.as_str()))
        .filter(|month| {
            month.len() == 7
                && month.bytes().enumerate().all(|(at, b)| {
                    if at == 4 {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
        })
        .map(str::to_string)
}

/// A table as the tags of one page see it.
enum Table {
    /// Open to everyone, and its plugin on: drawn.
    Open(
        Box<crate::collections::Collection>,
        Vec<crate::collections::Row>,
    ),
    Closed,
    Missing,
}

/// Fills each `<bottleship-block table="…" view="…">` in a page with that
/// table drawn the way a page's simple block is (#523 task 4). Only tables
/// open to everyone are drawn, whoever is looking: a page is for visitors,
/// and an own page may be copied or shown to anyone. Another table is an
/// empty element (with a note, for an admin who looks). The first
/// [`crate::collections::embed::MOST_TAGS`] tags are drawn, as far as the
/// tables added to the page stay under
/// [`crate::collections::embed::MOST_DRAWN_BYTES`]; the page's other bytes
/// come through as they were. The drawing is done on a thread of its own.
pub(crate) async fn fill_table_tags(
    state: &AppState,
    html: &str,
    viewer: &crate::access::Viewer,
    query: Option<&str>,
) -> String {
    use crate::collections::embed;
    let mut found = std::collections::HashMap::new();
    for slug in embed::tag_slugs(html) {
        let there = match state.collections().with_rows(&slug).await {
            Ok(Some((collection, rows))) => {
                if collection.visible_to(&crate::access::Viewer::Anonymous)
                    && crate::web::pages::collection_blocks::block_of(state, &collection)
                        .await
                        .is_some()
                {
                    Table::Open(Box::new(collection), rows)
                } else {
                    Table::Closed
                }
            }
            Ok(None) => Table::Missing,
            Err(error) => {
                log_problem(&error);
                Table::Missing
            }
        };
        found.insert(slug, there);
    }
    let is_admin = matches!(viewer, crate::access::Viewer::Admin);
    let ui = crate::web::ui::Ui::current();
    let (html, query) = (html.to_string(), query.map(str::to_string));
    match tokio::task::spawn_blocking(move || {
        draw_tags(&html, &found, &ui, is_admin, query.as_deref())
    })
    .await
    {
        Ok(drawn) => drawn,
        Err(error) => {
            log_problem(&error);
            String::new()
        }
    }
}

/// [`fill_table_tags`]' drawing, from the tables already read.
fn draw_tags(
    html: &str,
    found: &std::collections::HashMap<String, Table>,
    ui: &crate::web::ui::Ui,
    is_admin: bool,
    query: Option<&str>,
) -> String {
    use crate::collections::embed::{self, Found};
    let drawn = std::cell::Cell::new(0usize);
    embed::fill_tags(
        html,
        &|slug| match found.get(slug) {
            Some(Table::Open(collection, rows)) => Found::Open(collection, rows),
            Some(Table::Closed) => Found::Closed,
            _ => Found::Missing,
        },
        &|there, spec| match there {
            Found::Open(collection, rows) => {
                let month = month_in(query, &collection.slug);
                let view = crate::web::pages::collection_embed::draw(
                    ui,
                    collection,
                    rows,
                    spec,
                    month.as_deref(),
                    is_admin,
                );
                let mut count = drawn.get();
                let out = crate::web::pages::collection_embed::page_fill(ui, &mut count, view);
                drawn.set(count);
                out
            }
            Found::Closed if is_admin => {
                crate::web::pages::collection_embed::closed_note(ui).into_string()
            }
            Found::Closed | Found::Missing => embed::EMPTY.to_string(),
        },
    )
}

/// Nothing is at this address on the site. In order: Bottleship's own
/// `robots.txt` and `sitemap.xml` (only because the zip has none), a
/// redirect an admin made, the zip's own `404.html`, and last a short,
/// self-contained "page not found". The site's own files always win, and a
/// redirect only fills a gap.
///
/// This runs after the site's access check, so a redirect can't tell a
/// stranger where a private site's pages went.
async fn missing(
    state: &AppState,
    door: &Door,
    asked: &Asked,
    exposure: Exposure,
    path: &str,
    page: Option<SiteFile>,
) -> Response {
    let public_online = door.access.is_public() && exposure == Exposure::Online;
    match path {
        "robots.txt" => {
            let host = public_online.then_some(door.address.as_str());
            return generated(
                "text/plain; charset=utf-8",
                crate::web::seo::website_robots_text(host),
            );
        }
        "sitemap.xml" if public_online => {
            return match state
                .sites()
                .html_paths(door.version, crate::web::seo::SITEMAP_MAX_URLS)
                .await
            {
                Err(error) => {
                    log_problem(&error);
                    unavailable()
                }
                Ok(files) => generated(
                    "application/xml; charset=utf-8",
                    crate::web::seo::website_sitemap(&door.address, &files),
                ),
            };
        }
        _ => {}
    }
    match state
        .redirects()
        .find(Place::Site(door.site.get()), &asked.path)
        .await
    {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        Ok(Some(target)) => return redirect_answer(&target),
        Ok(None) => {}
    }
    match page {
        Some(page) => file_answer(StatusCode::NOT_FOUND, &page, &asked.headers).await,
        None => (
            StatusCode::NOT_FOUND,
            [(CONTENT_TYPE, "text/html; charset=utf-8")],
            FRIENDLY_NOT_FOUND,
        )
            .into_response(),
    }
}

/// An answer Bottleship wrote for a site that has no file of that name.
fn generated(kind: &'static str, body: String) -> Response {
    let mut response = (StatusCode::OK, [(CONTENT_TYPE, kind)], body).into_response();
    response.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=3600"),
    );
    response
}

/// The answer for a redirect an admin made: the "to" as the `Location`
/// (already checked when saved, and built here as a header value, so it can
/// never hold a new line). A permanent one may be kept by browsers for a
/// while; a temporary one never.
pub(crate) fn redirect_answer(target: &crate::redirects::Target) -> Response {
    let Ok(to) = HeaderValue::from_str(&target.to) else {
        // Checked when saved, so this means the stored value was changed
        // some other way: a fault, not a missing page.
        log_problem(&"a stored redirect has a target that is not a valid header");
        return plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            "This address can't be shown right now.",
        );
    };
    let (status, caching) = if target.permanent {
        (StatusCode::MOVED_PERMANENTLY, "public, max-age=300")
    } else {
        (StatusCode::FOUND, "no-store")
    };
    (
        status,
        [
            (LOCATION, to),
            (CACHE_CONTROL, HeaderValue::from_static(caching)),
        ],
    )
        .into_response()
}

/// A website without a `404.html` of its own gets this, instead of the bare
/// words "Not found". It uses nothing of Bottleship's: the site is on another
/// address, with other rules. It stays a constant here, not a `Text`: a
/// hosted website is served without Bottleship's visitor language or page code
/// (see the top of this file), and it must work with nothing of Bottleship's.
const FRIENDLY_NOT_FOUND: &str = concat!(
    "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">",
    "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
    "<title>Page not found</title>",
    "<style>body{font-family:system-ui,sans-serif;line-height:1.5;max-width:36rem;",
    "margin:3rem auto;padding:0 1rem;color:#1b1b1b;background:#fff}",
    "a{color:#0b4f9c}",
    "@media (prefers-color-scheme:dark){body{color:#eee;background:#161616}a{color:#8ab4f8}}",
    "</style></head><body><h1>Page not found</h1>",
    "<p>There is nothing at this address. It may have moved, or the link may have ",
    "a typing mistake.</p><p><a href=\"/\">Go to the start page</a></p></body></html>"
);

/// Who a pass belongs to, for a visitor Bottleship can tell. A public website's
/// visitors are strangers, so there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Known {
    account: i64,
    /// An admin or Co-Admin.
    admin: bool,
    /// What they may see, for the site's collection placeholders.
    viewer: crate::access::Viewer,
}

enum Entry {
    Welcome(Option<Known>),
    SignInFirst,
    NotForYou,
    Unavailable,
}

/// The access check at the site's own address. Runs on every request.
async fn visitor_may_enter(
    state: &AppState,
    door: &Door,
    headers: &HeaderMap,
    exposure: Exposure,
) -> Entry {
    if door.access.is_public() {
        return Entry::Welcome(None);
    }
    let Some(pass) = cookie_value(headers, pass_cookie_name(exposure)) else {
        return Entry::SignInFirst;
    };
    let sites = state.sites();
    let login = match sites.pass_login(door.site, &pass, now()).await {
        Err(error) => {
            log_problem(&error);
            return Entry::Unavailable;
        }
        Ok(None) => return Entry::SignInFirst,
        Ok(Some(login)) => login,
    };
    // The Bottleship login the pass came from must still be live: signing out
    // there, or the login running out, closes the site too.
    let session = match state.auth.session_for_fingerprint(login, now()).await {
        Err(error) => {
            log_problem(&error);
            return Entry::Unavailable;
        }
        Ok(None) => return Entry::SignInFirst,
        Ok(Some(session)) => session,
    };
    let viewer = match sites.viewer_for(Some(&session)).await {
        Err(error) => {
            log_problem(&error);
            return Entry::Unavailable;
        }
        Ok(viewer) => viewer,
    };
    if may_see(&door.access.visibility(), &viewer) {
        Entry::Welcome(Some(Known {
            account: session.account_id().get(),
            admin: matches!(
                session,
                crate::auth::Session::Admin(_) | crate::auth::Session::TwoStepAdmin(_)
            ),
            viewer,
        }))
    } else {
        Entry::NotForYou
    }
}

/// Sends a visitor with no good pass to Bottleship's own address, which checks
/// their login there and sends them back with a ticket.
async fn to_bottleship(
    state: &AppState,
    door: &Door,
    asked: &Asked,
    exposure: Exposure,
) -> Response {
    let bottleship = match state.auth.bottleship_address().await {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        Ok(bottleship) => bottleship,
    };
    let Some(bottleship) = bottleship else {
        // Bottleship doesn't know its own address yet (no admin has opened the
        // admin home). Say so plainly rather than guess.
        return plain(
            StatusCode::UNAUTHORIZED,
            "This subdomain is private. Sign in to Bottleship first, then open it from Bottleship's menu.",
        );
    };
    let scheme = match exposure {
        Exposure::HomeNetworkOnly => "http",
        Exposure::Online => "https",
    };
    let wanted = match &asked.query {
        Some(query) => format!("{}?{query}", asked.path),
        None => asked.path.clone(),
    };
    // The ticket Bottleship hands back will only work in this browser.
    let (value, new_cookie) = match crate::web::bind::value_for(&asked.headers, exposure) {
        Ok(found) => found,
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
    };
    let to = format!(
        "{scheme}://{bottleship}{}?site={}&path={}&{}={}",
        crate::web::pages::common::SITE_ENTER,
        door.site.get(),
        crate::web::form::percent_encode(&wanted),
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
    response
}

/// The site's front page, asked for with the visitor's own headers.
fn front_page(asked: &Asked) -> Asked {
    Asked {
        path: "/".to_string(),
        query: None,
        headers: asked.headers.clone(),
    }
}

/// `/.bottleship/pass?probe=1` (see [`crate::web::bind::PROBE`]): the browser
/// kept its value, so on through Bottleship; or it blocks cookies here, and is
/// told so instead of being sent round for ever.
async fn probed(state: &AppState, door: &Door, asked: &Asked, exposure: Exposure) -> Response {
    if crate::web::bind::from_cookies(&asked.headers, exposure).is_some() {
        return to_bottleship(state, door, &front_page(asked), exposure).await;
    }
    let mut response = plain(StatusCode::FORBIDDEN, COOKIE_BLOCKED);
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// What a browser that blocks Bottleship's cookie on a private website is told.
const COOKIE_BLOCKED: &str = "Your browser blocked Bottleship's cookie for this subdomain, so Bottleship can't let you in. Allow cookies for this subdomain's address (in LibreWolf or Firefox: the shield or padlock in the address bar), then open the subdomain again.";

/// `/.bottleship/pass?ticket=...` on the site: swaps Bottleship's one-time ticket for
/// the site's pass cookie, then goes where the visitor was heading.
async fn take_ticket(state: &AppState, door: &Door, asked: &Asked, exposure: Exposure) -> Response {
    let ticket = asked
        .query
        .as_deref()
        .and_then(|query| {
            crate::web::form::FormAnswers::parse(query)
                .get("ticket")
                .map(str::to_string)
        })
        .unwrap_or_default();
    let browser = crate::web::bind::from_cookies(&asked.headers, exposure);
    let browser_sent_one = browser.is_some();
    let pass = match state
        .sites()
        .redeem_ticket(door.site, &ticket, browser, now())
        .await
    {
        Err(error) => {
            log_problem(&error);
            return unavailable();
        }
        // Run out, used, or made for another browser: back through Bottleship
        // (signing in if need be) for a ticket of this visitor's own,
        // instead of a dead end (2026-11-13). A browser that sent no
        // value is checked first: it may be blocking cookies here.
        Ok(None) if browser_sent_one => {
            return to_bottleship(state, door, &front_page(asked), exposure).await;
        }
        Ok(None) => {
            return crate::web::bind::probe(exposure).unwrap_or_else(|error| {
                log_problem(&error);
                unavailable()
            });
        }
        Ok(Some(pass)) => pass,
    };
    let secure = match exposure {
        Exposure::HomeNetworkOnly => "",
        Exposure::Online => "; Secure",
    };
    let cookie = format!(
        "{}={}; Path=/; Max-Age={SESSION_MAX_SECONDS}; HttpOnly; SameSite=Lax{secure}",
        pass_cookie_name(exposure),
        pass.token
    );
    let (Ok(cookie), Ok(to)) = (
        HeaderValue::from_str(&cookie),
        HeaderValue::from_str(&pass.return_path),
    ) else {
        return unavailable();
    };
    (
        StatusCode::SEE_OTHER,
        [(SET_COOKIE, cookie), (LOCATION, to)],
    )
        .into_response()
}

/// One cookie's value. Two cookies with the same name are trusted less than
/// one (a site's own scripts could have planted the second), so neither counts.
pub(crate) fn cookie_value(headers: &HeaderMap, wanted: &str) -> Option<String> {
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
                    return None;
                }
                found = Some(value.trim().to_string());
            }
        }
    }
    found.filter(|value| !value.is_empty())
}

/// The browser safety rules every hosted site gets (f24: "restrictive
/// security headers by default").
///
/// These are looser than Bottleship's own pages (see `SAFETY_HEADERS`): a site
/// may run scripts and load fonts or pictures from elsewhere. What stays
/// shut for every site:
///
/// - Browsers must not guess a file's type (`nosniff`), so a picture can't be
///   run as a script.
/// - Other sites may not show it inside a frame (to trick clicks).
/// - Other sites are told only which site a visitor came from, never the page.
/// - Camera, microphone, location, payments and USB are off.
/// - A page opened from the site can't reach back into it.
const SITE_HEADERS: [(HeaderName, &str); 5] = [
    (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (X_FRAME_OPTIONS, "SAMEORIGIN"),
    (REFERRER_POLICY, "strict-origin-when-cross-origin"),
    (
        HeaderName::from_static("permissions-policy"),
        "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
    ),
    (
        HeaderName::from_static("cross-origin-opener-policy"),
        "same-origin",
    ),
];

/// The content rule (Content-Security-Policy) for hosted sites: where a
/// site's pages may load scripts, styles, pictures and fonts from.
///
/// From the site itself, and from the outside sites an admin allowed for it,
/// one at a time (#464, 2026-12-03: "allowed per domain, never all of
/// https:"), over `https` only. Inline scripts and styles, and `eval`, are
/// allowed: most hand-made and generated sites use them. Never plugins
/// (`object-src 'none'`), never another `<base>`, and forms only to the site
/// itself or to an `https:` address (a contact-form service). Only the site
/// itself may frame its pages.
fn site_content_policy(allowed: &[String]) -> String {
    crate::sites::allowed::content_policy(None, allowed, "'self'")
}

fn plain(status: StatusCode, words: &'static str) -> Response {
    (status, [(CONTENT_TYPE, "text/plain; charset=utf-8")], words).into_response()
}

fn unavailable() -> Response {
    plain(
        StatusCode::SERVICE_UNAVAILABLE,
        "This subdomain can't be shown right now.",
    )
}

/// The path from a web address, decoded (`%20` is a space), without its
/// leading `/`. `None` for a path that can't name a file in a site: not
/// valid text, or holding `.` or `..` as a part.
pub(crate) fn decoded_path(raw: &str) -> Option<String> {
    let raw = raw.strip_prefix('/')?;
    // A broken `%` code is refused, not kept as typed.
    let codes_whole = raw.split('%').skip(1).all(|after| {
        after
            .as_bytes()
            .get(..2)
            .is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit))
    });
    if !codes_whole {
        return None;
    }
    let path = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?
        .into_owned();
    if path.split('/').any(|part| part == "." || part == "..") {
        return None;
    }
    Some(path)
}

/// Sends the browser on to the same address with a `/` added, keeping any
/// `?...` part. `/about` becomes `/about/`.
fn add_slash(asked: &Asked) -> Response {
    let to = match &asked.query {
        Some(query) => format!("{}/?{query}", asked.path),
        None => format!("{}/", asked.path),
    };
    match HeaderValue::from_str(&to) {
        Ok(to) => (StatusCode::PERMANENT_REDIRECT, [(LOCATION, to)]).into_response(),
        Err(_) => plain(StatusCode::NOT_FOUND, "Not found"),
    }
}

/// A file from the site, with its type, and a cache tag so a browser that
/// already has this exact file is told "unchanged" instead of sent it again.
/// A request for part of it (`Range`, for video) gets that part.
pub(crate) async fn file_answer(
    status: StatusCode,
    file: &SiteFile,
    headers: &HeaderMap,
) -> Response {
    let tag = crate::auth::hex(file.hash.get(..16).unwrap_or(&file.hash));
    let tag = format!("\"{tag}\"");
    let unchanged = headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|value| value.trim() == tag || value.trim() == "*");

    let (kind, download) = content_type(&file.path);
    let mut response = if unchanged && status == StatusCode::OK {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        // Parts only of a real file, never of the site's "not found" page.
        let wanted = if status == StatusCode::OK {
            crate::web::ranges::wanted(headers, file.size, &tag)
        } else {
            crate::web::ranges::Wanted::Whole
        };
        let (status, start, len, content_range) = match wanted {
            crate::web::ranges::Wanted::Whole => (status, 0, file.size, None),
            crate::web::ranges::Wanted::Part { start, len } => (
                StatusCode::PARTIAL_CONTENT,
                start,
                len,
                Some(format!("bytes {start}-{}/{}", start + len - 1, file.size)),
            ),
            crate::web::ranges::Wanted::Unsatisfiable => {
                let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
                if let Ok(value) = HeaderValue::from_str(&format!("bytes */{}", file.size)) {
                    response.headers_mut().insert(CONTENT_RANGE, value);
                }
                return response;
            }
        };
        let body = match crate::web::ranges::body(file, start, len).await {
            Ok(body) => body,
            Err(error) => {
                log_problem(&error);
                return unavailable();
            }
        };
        let mut response = (status, body).into_response();
        let answer = response.headers_mut();
        answer.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        answer.insert(CONTENT_LENGTH, HeaderValue::from(len));
        if let Some(value) = content_range.and_then(|text| HeaderValue::from_str(&text).ok()) {
            answer.insert(CONTENT_RANGE, value);
        }
        response.headers_mut().insert(CONTENT_TYPE, kind);
        if download {
            response
                .headers_mut()
                .insert(CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
        }
        response
    };
    let headers = response.headers_mut();
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        headers.insert(ETAG, tag);
    }
    // "Check with the server each time": a new upload shows up at once,
    // and unchanged files cost only a short "unchanged" answer.
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

/// The type to send a file as, from its name, and whether the browser
/// should save it rather than open it. The type comes from `mime_guess`
/// (#331); only well-known kinds open in the browser (pictures, sound,
/// video, fonts and the web's own files), and anything else is offered as
/// a download, so an unexpected file can never be run as a page.
fn content_type(path: &str) -> (HeaderValue, bool) {
    const DOWNLOAD: (HeaderValue, bool) =
        (HeaderValue::from_static("application/octet-stream"), true);
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let essence = match extension.as_str() {
        // The web's names, where the crate's list has none or an old one.
        "js" | "mjs" => "text/javascript".to_string(),
        "map" => "application/json".to_string(),
        "webmanifest" => "application/manifest+json".to_string(),
        "" => return DOWNLOAD,
        _ => match mime_guess::from_ext(&extension).first() {
            Some(kind) => kind.essence_str().to_string(),
            None => return DOWNLOAD,
        },
    };
    let family = essence.split('/').next().unwrap_or_default();
    let opens = matches!(family, "image" | "audio" | "video" | "font")
        || matches!(
            essence.as_str(),
            "text/html"
                | "text/css"
                | "text/javascript"
                | "text/plain"
                | "text/csv"
                | "application/json"
                | "application/manifest+json"
                | "application/xml"
                | "text/xml"
                | "application/pdf"
                | "application/wasm"
        );
    if !opens {
        return DOWNLOAD;
    }
    let value = if family == "text" {
        [essence.as_str(), "; charset=utf-8"].concat()
    } else {
        essence
    };
    match HeaderValue::from_str(&value) {
        Ok(value) => (value, false),
        Err(_) => DOWNLOAD,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_decoded_and_tricks_are_refused() {
        assert_eq!(decoded_path("/"), Some(String::new()));
        assert_eq!(decoded_path("/about/"), Some("about/".into()));
        assert_eq!(decoded_path("/my%20page.html"), Some("my page.html".into()));
        assert_eq!(decoded_path("/a+b.html"), Some("a+b.html".into()));
        assert_eq!(decoded_path("/../secret"), None);
        assert_eq!(decoded_path("/a/%2e%2e/b"), None);
        assert_eq!(decoded_path("/./index.html"), None);
        assert_eq!(decoded_path("/%zz"), None);
        assert_eq!(decoded_path("/%ff"), None);
        assert_eq!(decoded_path("no-slash"), None);
    }

    #[test]
    fn sites_load_from_themselves_and_only_the_sites_allowed() {
        let alone = site_content_policy(&[]);
        assert!(
            !alone
                .replace("form-action 'self' https:", "")
                .contains("https:"),
            "{alone}"
        );
        let policy = site_content_policy(&["cdn.example.net".to_string()]);
        assert!(policy.contains("https://cdn.example.net"), "{policy}");
        for part in policy.split(';') {
            let sources: Vec<&str> = part.split_whitespace().skip(1).collect();
            // No "http:" (anything over plain HTTP) and no "*" (anything at all).
            assert!(!sources.contains(&"http:"), "{part}");
            assert!(!sources.contains(&"*"), "{part}");
        }
        for rule in [
            "object-src 'none'",
            "base-uri 'self'",
            "frame-ancestors 'self'",
            "form-action 'self' https:",
        ] {
            assert!(policy.contains(rule), "{rule}");
        }
    }

    #[test]
    fn only_known_file_types_open_in_the_browser() {
        let kind = |path: &str| {
            let (value, download) = content_type(path);
            (value.to_str().unwrap_or_default().to_string(), download)
        };
        let opens = |path: &str, expected: &str| {
            assert_eq!(kind(path), (expected.to_string(), false), "{path}");
        };
        opens("index.html", "text/html; charset=utf-8");
        opens("img/Logo.PNG", "image/png");
        opens("app.js", "text/javascript; charset=utf-8");
        opens("app.mjs", "text/javascript; charset=utf-8");
        opens("style.css", "text/css; charset=utf-8");
        opens("app.js.map", "application/json");
        opens("site.webmanifest", "application/manifest+json");
        opens("logo.svg", "image/svg+xml");
        opens("font.woff2", "font/woff2");
        opens("clip.mp4", "video/mp4");
        opens("doc.pdf", "application/pdf");
        // Types the old hand-made list didn't know now open too.
        opens("photo.heic", "image/heic");
        opens("song.flac", "audio/flac");
        let saved = ("application/octet-stream".to_string(), true);
        for path in [
            "setup.exe",
            "README",
            "page.xhtml",
            "run.sh",
            "doc.docx",
            "x.unknownthing",
        ] {
            assert_eq!(kind(path), saved, "{path}");
        }
    }

    #[test]
    fn a_private_page_keeps_no_store_and_otherwise_is_private_no_cache() {
        let fixed = HeaderValue::from_static("private, no-cache");
        assert_eq!(private_cache_control(None), fixed);
        assert_eq!(
            private_cache_control(Some(&HeaderValue::from_static("max-age=60"))),
            fixed
        );
        let stored = HeaderValue::from_static("no-store");
        assert_eq!(private_cache_control(Some(&stored)), stored);
        let mixed = HeaderValue::from_static("private, no-store");
        assert_eq!(private_cache_control(Some(&mixed)), mixed);
    }
}
