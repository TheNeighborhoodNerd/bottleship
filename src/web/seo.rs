//! What search engines and link previews see (roadmap step 21, f30 and
//! f31): `robots.txt`, `sitemap.xml`, the tags in a public page's head, and
//! the "keep out" mark on everything else.
//!
//! One rule runs through all of it: only what a stranger may open is ever
//! named. The sitemap asks the same single access check a stranger opening
//! the page would meet ([`crate::content::Pages::public_pages`]), so it can
//! never list a page that needs sign-in, a rank, a group, or is a draft.
//!
//! Every Bottleship answer that is *not* a public page (and not the sign-in
//! screen, `robots.txt`, `sitemap.xml` or the logo) carries
//! `X-Robots-Tag: noindex`, as a second guard in case a private address is
//! ever linked from somewhere.

use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};

use crate::auth::Exposure;
use crate::web::pages::common::{PAGE_PREFIX, SIGN_IN, server_error};
use crate::web::pages::email_links::full_link;
use crate::web::ui::{LOGO_PATH, Meta, Preview, Ui};
use crate::web::{AppState, Context};

/// Marks an answer as one search engines may index. Answers without it get
/// `X-Robots-Tag: noindex` (see `safety_headers` in [`crate::web`]).
#[derive(Debug, Clone, Copy)]
pub struct Indexable;

/// Lets search engines index this answer.
pub fn indexable(mut response: Response) -> Response {
    response.extensions_mut().insert(Indexable);
    response
}

/// Bottleship's own addresses that are for signed-in people or for admins, kept
/// out of search engines by `robots.txt`. (The sign-in screen is not here:
/// it is listed in the sitemap and wanted in a link preview.)
const PRIVATE_PATHS: [&str; 12] = [
    "/admin",
    "/account",
    "/join",
    "/shared",
    "/gate",
    "/.bottleship",
    "/sites",
    "/dashboard",
    "/email",
    "/setup",
    "/logout",
    "/page-picture",
];

/// The largest sitemap a search engine reads.
pub const SITEMAP_MAX_URLS: usize = 50_000;

fn text(status: StatusCode, kind: &'static str, body: String) -> Response {
    (
        status,
        [
            (CONTENT_TYPE, kind),
            (CACHE_CONTROL, "public, max-age=3600"),
        ],
        body,
    )
        .into_response()
}

/// The domain Bottleship is reached at, online. `None` at home, or if it isn't
/// known (it always is online).
async fn online_origin(state: &AppState) -> Result<Option<String>, crate::auth::AuthError> {
    if state.auth.exposure().await? != Exposure::Online {
        return Ok(None);
    }
    // Another site of the hub (step 48c): its own stored domain, never the
    // request's Host.
    let site = crate::web::ui::Ui::chosen_site();
    if site != crate::hub_site::HubSiteId::MAIN {
        return Ok(state
            .hub_sites()
            .get(site)
            .await?
            .map(|site| site.domain)
            .filter(|domain| !domain.is_empty()));
    }
    Ok(state.caddy.settings().await?.domain)
}

/// What `robots.txt` says on Bottleship's own address.
pub fn robots_text(online_domain: Option<&str>) -> String {
    let Some(domain) = online_domain else {
        // A home-network site isn't for search engines.
        return "User-agent: *\nDisallow: /\n".to_string();
    };
    let mut out = String::from("User-agent: *\n");
    for path in PRIVATE_PATHS {
        out.push_str(&format!("Disallow: {path}\n"));
    }
    out.push_str("Allow: /\n");
    out.push_str(&format!("\nSitemap: https://{domain}/sitemap.xml\n"));
    out
}

/// `GET /robots.txt`.
pub async fn robots(context: Context) -> Response {
    match online_origin(&context.state).await {
        Err(error) => server_error(error),
        Ok(domain) => indexable(text(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            robots_text(domain.as_deref()),
        )),
    }
}

/// Escapes a value for XML text.
pub fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// A sitemap: each entry is a whole address and, when known, the day it
/// last changed. At most [`SITEMAP_MAX_URLS`] entries.
pub fn sitemap_xml(entries: &[(String, Option<i64>)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for (address, changed) in entries.iter().take(SITEMAP_MAX_URLS) {
        out.push_str(&format!(
            "  <url>\n    <loc>{}</loc>\n",
            xml_escape(address)
        ));
        if let Some(day) = changed.and_then(day_of) {
            out.push_str(&format!("    <lastmod>{day}</lastmod>\n"));
        }
        out.push_str("  </url>\n");
    }
    out.push_str("</urlset>\n");
    out
}

/// What `robots.txt` says on a hosted website that has none of its own. A
/// site open to everyone and online is welcome (with its sitemap); any other
/// is kept out.
pub fn website_robots_text(public_online_host: Option<&str>) -> String {
    match public_online_host {
        Some(host) => format!("User-agent: *\nAllow: /\n\nSitemap: https://{host}/sitemap.xml\n"),
        None => "User-agent: *\nDisallow: /\n".to_string(),
    }
}

/// The address path of one of a website's `.html` files: `index.html` is
/// its folder.
fn website_path(file: &str) -> String {
    use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
    const PATH: &AsciiSet = &CONTROLS
        .add(b' ')
        .add(b'"')
        .add(b'#')
        .add(b'%')
        .add(b'<')
        .add(b'>')
        .add(b'?')
        .add(b'`')
        .add(b'{')
        .add(b'}');
    let shown = match file.strip_suffix("index.html") {
        Some(folder) if folder.is_empty() || folder.ends_with('/') => folder,
        _ => file,
    };
    format!("/{}", utf8_percent_encode(shown, PATH))
}

/// A generated sitemap for a website: its `.html` files.
pub fn website_sitemap(host: &str, files: &[String]) -> String {
    let entries: Vec<(String, Option<i64>)> = files
        .iter()
        .map(|file| (format!("https://{host}{}", website_path(file)), None))
        .collect();
    sitemap_xml(&entries)
}

/// A time as `2026-11-16`, in UTC.
fn day_of(seconds: i64) -> Option<String> {
    let moment = jiff::Timestamp::from_second(seconds).ok()?;
    Some(
        moment
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .to_string(),
    )
}

/// `GET /sitemap.xml`: only online, with a domain. Lists the sign-in screen
/// and every page open to everyone that isn't a draft.
pub async fn sitemap(context: Context) -> Response {
    let domain = match online_origin(&context.state).await {
        Err(error) => return server_error(error),
        Ok(None) => return not_listed(),
        Ok(Some(domain)) => domain,
    };
    let pages = match context.state.pages().public_pages().await {
        Err(error) => return server_error(error),
        Ok(pages) => pages,
    };
    // Signing in is only on the main domain (step 48c).
    let mut entries = if crate::web::ui::Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN {
        vec![(format!("https://{domain}{SIGN_IN}"), None)]
    } else {
        Vec::new()
    };
    entries.extend(pages.into_iter().map(|(slug, changed)| {
        (
            format!("https://{domain}{PAGE_PREFIX}{slug}"),
            Some(changed),
        )
    }));
    indexable(text(
        StatusCode::OK,
        "application/xml; charset=utf-8",
        sitemap_xml(&entries),
    ))
}

fn not_listed() -> Response {
    indexable((StatusCode::NOT_FOUND, "Not found").into_response())
}

/// The built-in icon used when the admin has chosen neither an icon nor a
/// logo: the website's ship in a bottle (`static/brand/icon.svg`).
const OWN_ICON: &str = include_str!("../../static/brand/icon.svg");

/// `GET /.well-known/bottleship-user-key` (step 28): the public half of the
/// key that signs `X-Bottleship-User`, for apps and plugins that check it.
/// One line: `ed25519 <key in URL-safe base64>`.
pub async fn user_key(context: Context) -> Response {
    match context.state.auth.identity_signer() {
        None => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Some(signer) => (
            [
                (CONTENT_TYPE, "text/plain; charset=utf-8"),
                (CACHE_CONTROL, "public, max-age=3600"),
            ],
            format!("ed25519 {}\n", signer.public_key()),
        )
            .into_response(),
    }
}

/// `GET /favicon.ico`: the icon (or logo) with its real type, or Bottleship's own icon.
pub async fn favicon(context: Context) -> Response {
    // The square icon first; an older install's logo next (it used to be the
    // tab icon); then Bottleship's own.
    let chosen = match context.state.auth.site_icon().await {
        Ok(None) => context.state.auth.logo().await,
        other => other,
    };
    match chosen {
        Err(error) => server_error(error),
        Ok(Some(logo)) => logo_answer(&logo),
        Ok(None) => indexable(
            (
                [
                    (CONTENT_TYPE, "image/svg+xml"),
                    (CACHE_CONTROL, "public, max-age=3600"),
                ],
                OWN_ICON,
            )
                .into_response(),
        ),
    }
}

/// `GET /site-logo?v=3`: the logo. Public, since it is on the sign-in
/// screen anyway. The version in the address changes with the picture, so
/// browsers may keep it for a long time.
pub async fn logo(context: Context) -> Response {
    match context.state.auth.logo().await {
        Err(error) => server_error(error),
        Ok(None) => not_listed(),
        Ok(Some(found)) => logo_answer(&found),
    }
}

fn logo_answer(logo: &crate::auth::Logo) -> Response {
    // Only the four kinds stored by `set_logo`: never SVG.
    indexable(
        (
            [
                (CONTENT_TYPE, logo.content_type.clone()),
                (CACHE_CONTROL, "public, max-age=86400".to_string()),
            ],
            logo.data.clone(),
        )
            .into_response(),
    )
}

/// The head tags for a page open to everyone: a description (the page's
/// own, or else the site's) and, when Bottleship knows its own address, a link
/// preview. `path` is the page's address on Bottleship (`/p/help`).
pub async fn public_meta(
    context: &Context,
    ui: &Ui,
    path: &str,
    title: &str,
    page_description: &str,
) -> Meta {
    let site_description = ui.site_description.as_ref();
    let description = if page_description.is_empty() {
        site_description
    } else {
        page_description
    };
    let url = full_link(&context.state, path).await;
    let image = match ui.logo_version {
        Some(version) => full_link(&context.state, &format!("{LOGO_PATH}?v={version}")).await,
        None => None,
    };
    Meta {
        description: (!description.is_empty()).then(|| description.to_string()),
        preview: Some(Preview {
            title: title.to_string(),
            url,
            image,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_robots_names_the_sitemap_and_keeps_private_paths_out() {
        let text = robots_text(Some("example.com"));
        assert!(text.contains("Sitemap: https://example.com/sitemap.xml"));
        assert!(text.contains("Disallow: /admin\n"));
        assert!(text.contains("Disallow: /account\n"));
        assert!(text.contains("Allow: /\n"));
        assert!(!text.contains("Disallow: /\n"));
    }

    #[test]
    fn a_websites_files_become_addresses() {
        assert_eq!(website_path("index.html"), "/");
        assert_eq!(website_path("about/index.html"), "/about/");
        assert_eq!(website_path("about.html"), "/about.html");
        assert_eq!(website_path("my page.html"), "/my%20page.html");
        assert_eq!(website_path("reindex.html"), "/reindex.html");
    }

    #[test]
    fn at_home_robots_keeps_everyone_out() {
        assert_eq!(robots_text(None), "User-agent: *\nDisallow: /\n");
    }

    #[test]
    fn a_sitemap_escapes_addresses_and_writes_the_day() {
        let xml = sitemap_xml(&[
            ("https://example.com/p/a&b".to_string(), Some(0)),
            ("https://example.com/login".to_string(), None),
        ]);
        assert!(xml.contains("<loc>https://example.com/p/a&amp;b</loc>"));
        assert!(xml.contains("<lastmod>1970-01-01</lastmod>"));
        assert_eq!(xml.matches("<url>").count(), 2);
        assert_eq!(xml.matches("<lastmod>").count(), 1);
    }
}
