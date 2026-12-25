//! Which site's settings an admin page shows (step 48a).
//!
//! With more than one site, the settings pages for a site's own things
//! (Homepage, Dashboards, Pages, Branding, Look, Notices, Redirects, the
//! site's Details, Users > Page access and the "page not found" choice)
//! take `?site=<number>`. The gate checks the number against
//! the real sites (a missing or unknown one means the main site, never an
//! error) and every such page reads and writes only that site.
//!
//! Forms, links and redirects on those pages must keep the number. Rather
//! than every page remembering to, [`carry_in_page`] and [`carry_in_location`]
//! add it once, where the page and the redirect leave Bottleship.

use crate::hub_site::HubSiteId;
use crate::web::pages::common::{
    ADMIN_ANNOUNCEMENTS, ADMIN_BOARD_APPS, ADMIN_BOARD_CARD, ADMIN_BOARD_EDIT, ADMIN_BOARD_ITEM,
    ADMIN_BOARD_PICTURE, ADMIN_BOARD_REMOVE, ADMIN_BOARD_SAVE, ADMIN_BOARD_SETTINGS,
    ADMIN_BOARD_TASK, ADMIN_BRANDING, ADMIN_DASHBOARD, ADMIN_DASHBOARDS, ADMIN_HUB_SITE,
    ADMIN_LANDING, ADMIN_LOOK, ADMIN_LOOK_TEMPLATE, ADMIN_PAGE, ADMIN_PAGE_ACCESS, ADMIN_PAGES,
    ADMIN_REDIRECTS, ADMIN_SETTINGS_NOT_FOUND,
};

/// The settings pages (and the addresses under them) that belong to one site.
pub const PER_SITE: &[&str] = &[
    ADMIN_LANDING,
    ADMIN_DASHBOARDS,
    ADMIN_DASHBOARD,
    // The apps boards show: each site has its own (step 48b, #116).
    ADMIN_BOARD_APPS,
    // A board's own forms: they find boards and items in the chosen site
    // only, so another site's board can't be changed by number (#204 review).
    ADMIN_BOARD_CARD,
    ADMIN_BOARD_EDIT,
    ADMIN_BOARD_ITEM,
    ADMIN_BOARD_REMOVE,
    ADMIN_BOARD_SAVE,
    ADMIN_BOARD_SETTINGS,
    ADMIN_BOARD_TASK,
    ADMIN_BOARD_PICTURE,
    ADMIN_PAGES,
    ADMIN_PAGE,
    ADMIN_BRANDING,
    ADMIN_LOOK,
    ADMIN_LOOK_TEMPLATE,
    ADMIN_ANNOUNCEMENTS,
    ADMIN_REDIRECTS,
    ADMIN_HUB_SITE,
    // Who may open each page, app and website: one site's at a time (#182).
    ADMIN_PAGE_ACCESS,
    // Chosen on the Pages page; each site has its own (#182).
    ADMIN_SETTINGS_NOT_FOUND,
];

/// Is this address (without its query) one of a site's own settings pages?
pub fn is_per_site(path: &str) -> bool {
    PER_SITE.iter().any(|page| {
        path == *page
            || path
                .strip_prefix(page)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// `href` with `site=<id>` added, for a settings link of one site. The
/// address is built here, never typed by anyone.
pub fn with_site(href: &str, site: HubSiteId) -> String {
    let (before, fragment) = match href.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (href, None),
    };
    let joiner = if before.contains('?') { '&' } else { '?' };
    let mut out = format!("{before}{joiner}site={}", site.get());
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

fn already_has_site(query: &str) -> bool {
    query
        .split(['&', ';'])
        .any(|pair| pair == "site" || pair.starts_with("site="))
}

/// A same-site path that needs the site number added, if it does.
fn needs_site(value: &str) -> bool {
    if !value.starts_with('/') || value.starts_with("//") {
        return false;
    }
    let without_fragment = value.split('#').next().unwrap_or("");
    let (path, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));
    is_per_site(path) && !already_has_site(&query.replace("&amp;", "&"))
}

/// Adds `site=<id>` to every form action and link in a finished page that
/// leads to one of a site's own settings pages and doesn't name a site yet.
/// Only for a site other than the main one: a missing number means main.
pub fn carry_in_page(html: &str, site: HubSiteId) -> String {
    if site == HubSiteId::MAIN {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len() + 256);
    let mut rest = html;
    loop {
        let found = ["action=\"", "href=\""]
            .iter()
            .filter_map(|marker| rest.find(marker).map(|at| (at, marker.len())))
            .min_by_key(|(at, _)| *at);
        let Some((at, marker_len)) = found else {
            out.push_str(rest);
            return out;
        };
        let value_start = at + marker_len;
        out.push_str(&rest[..value_start]);
        rest = &rest[value_start..];
        let end = rest.find('"').unwrap_or(rest.len());
        let value = &rest[..end];
        if needs_site(value) {
            // Inside an attribute a `&` is written `&amp;`.
            let (before, fragment) = match value.split_once('#') {
                Some((before, fragment)) => (before, Some(fragment)),
                None => (value, None),
            };
            out.push_str(before);
            out.push_str(if before.contains('?') { "&amp;" } else { "?" });
            out.push_str(&format!("site={}", site.get()));
            if let Some(fragment) = fragment {
                out.push('#');
                out.push_str(fragment);
            }
        } else {
            out.push_str(value);
        }
        rest = &rest[end..];
    }
}

/// The redirect address with `site=<id>` added, when it leads to one of a
/// site's own settings pages and doesn't name a site yet.
pub fn carry_in_location(location: &str, site: HubSiteId) -> Option<String> {
    (site != HubSiteId::MAIN && needs_site(location)).then(|| with_site(location, site))
}

// ----- serving another site's domain (step 48c) ----------------------------

/// What another site's domain answers itself: its public pages and the
/// files they need. Everything else (signing in, joining, accounts, setup,
/// Settings, the API, hooks, files, status) belongs to the main domain.
const ON_ANOTHER_DOMAIN_EXACT: &[&str] = &[
    crate::web::pages::common::HOME,
    crate::web::pages::common::HOME_BUILTIN,
    crate::web::pages::common::PAGES,
    crate::web::pages::common::PAGE_PICTURE,
    crate::web::pages::common::DASHBOARDS,
    crate::web::pages::common::DASHBOARD,
    crate::web::pages::common::DASHBOARD_STATUS,
    crate::web::pages::common::DASHBOARD_CSS,
    crate::web::pages::common::TILE_ICON,
    "/robots.txt",
    "/sitemap.xml",
    crate::web::ui::FAVICON_PATH,
    crate::web::ui::LOGO_PATH,
    crate::theme::look::BACKGROUND_PATH,
    crate::web::theme::THEME_OFF_PATH,
    crate::web::theme::PLUGINS_OFF_PATH,
    crate::web::theme::THEME_ON_PATH,
    crate::web::theme::PAGE_THEME_PATH,
];

/// Address beginnings another site's domain answers (pages, the homepage's
/// own files, and Bottleship's stylesheets, scripts and pictures).
const ON_ANOTHER_DOMAIN_PREFIX: &[&str] = &[
    crate::web::pages::common::PAGE_PREFIX,
    crate::web::pages::common::PAGE_FILES_PREFIX,
    crate::web::pages::common::HOME_BACKDROPS_PREFIX,
    "/static/",
];

/// Pages a person may have followed a link to, which the main domain
/// answers: on another site's domain they are sent there instead.
const SENT_TO_THE_MAIN_DOMAIN: &[&str] = &[
    crate::web::pages::common::SIGN_IN,
    crate::web::pages::common::JOIN,
    crate::web::pages::common::SHARED_MAP,
    crate::web::pages::common::ACCOUNT,
    crate::web::pages::common::ADMIN_HOME,
    crate::web::pages::common::SITES_MENU,
];

/// Whether another site's domain answers `path` itself. Only reading
/// (GET and HEAD), plus the contact form, which files the message under
/// that site.
pub fn answered_on_another_domain(method: &axum::http::Method, path: &str) -> bool {
    use axum::http::Method;
    if *method == Method::POST {
        return path == crate::web::pages::common::CONTACT;
    }
    if *method != Method::GET && *method != Method::HEAD {
        return false;
    }
    ON_ANOTHER_DOMAIN_EXACT.contains(&path)
        || ON_ANOTHER_DOMAIN_PREFIX
            .iter()
            .any(|prefix| path.starts_with(prefix) && !path.contains(".."))
}

/// What happens to a request on another site's domain.
#[derive(Debug)]
pub enum OffMain {
    /// One of the site's public pages: answered as usual.
    Answer,
    /// A page of the main domain a person may have followed a link to.
    SendTo(axum::response::Response),
    /// Not answered here: the site's own "not found" (its redirects first).
    NotHere,
}

/// What to do with a request on another site's domain: its public pages
/// are answered; a link to sign in, an account or Settings goes to the same
/// page on the main domain (only when there is one); anything else is
/// that site's "not found".
///
/// Decided by Claude, 2026-11-22, because people follow links: a redirect
/// for the few pages a person opens by hand is kinder than an error, and
/// sending every other address (the API, hooks, forms) away would only
/// invite guessing. The redirect address is built from the stored domain,
/// never the request's.
pub fn off_main_domain(
    method: &axum::http::Method,
    path: &str,
    query: Option<&str>,
    main_domain: Option<&str>,
) -> OffMain {
    use axum::http::{Method, StatusCode, header};
    use axum::response::IntoResponse;
    if answered_on_another_domain(method, path) {
        return OffMain::Answer;
    }
    let for_a_person = (*method == Method::GET || *method == Method::HEAD)
        && SENT_TO_THE_MAIN_DOMAIN.iter().any(|page| {
            path == *page
                || path
                    .strip_prefix(page)
                    .is_some_and(|rest| rest.starts_with('/'))
        });
    if for_a_person && let Some(main) = main_domain.filter(|main| !main.is_empty()) {
        let mut to = format!("https://{main}{path}");
        if let Some(query) = query.filter(|query| !query.is_empty()) {
            to.push('?');
            to.push_str(query);
        }
        if let Ok(to) = axum::http::HeaderValue::from_str(&to) {
            return OffMain::SendTo(
                (StatusCode::SEE_OTHER, [(header::LOCATION, to)]).into_response(),
            );
        }
    }
    OffMain::NotHere
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sites_own_pages_carry_the_number() {
        let two = HubSiteId(2);
        assert!(is_per_site("/admin/look"));
        assert!(is_per_site("/admin/pages/subdomains"));
        assert!(!is_per_site("/admin/users"));
        assert!(!is_per_site("/admin/lookup"));
        let html = r#"<form method="post" action="/admin/look/apply"><a href="/admin/pages?x=1#top">a</a><a href="/admin/users">u</a><a href="/admin/look?site=3">k</a><a href="https://example.com/admin/look">o</a>"#;
        let done = carry_in_page(html, two);
        assert!(done.contains(r#"action="/admin/look/apply?site=2""#));
        assert!(done.contains(r#"href="/admin/pages?x=1&amp;site=2#top""#));
        assert!(done.contains(r#"href="/admin/users""#));
        assert!(done.contains(r#"href="/admin/look?site=3""#));
        assert!(done.contains(r#"href="https://example.com/admin/look""#));
        // The main site's links are left alone.
        assert_eq!(carry_in_page(html, HubSiteId::MAIN), html);
    }

    #[test]
    fn a_buttons_own_address_keeps_the_site_too() {
        // The import's Tick all button (#296) posts somewhere else.
        let button = r#"<button formaction="/admin/dashboards/import/tick">t</button>"#;
        assert!(
            carry_in_page(button, HubSiteId(2))
                .contains(r#"formaction="/admin/dashboards/import/tick?site=2""#)
        );
    }

    #[test]
    fn redirects_keep_the_site() {
        let two = HubSiteId(2);
        assert_eq!(
            carry_in_location("/admin/redirects?notice=added", two).as_deref(),
            Some("/admin/redirects?notice=added&site=2")
        );
        assert_eq!(carry_in_location("/admin/users", two), None);
        assert_eq!(carry_in_location("//evil.example/admin/look", two), None);
        assert_eq!(carry_in_location("/admin/look", HubSiteId::MAIN), None);
    }

    #[test]
    fn another_domain_answers_only_public_pages() {
        use axum::http::Method;
        for path in [
            "/",
            "/home",
            "/p/about",
            "/dashboards",
            "/robots.txt",
            "/sitemap.xml",
            "/static/bottleship.css",
            "/site-logo",
        ] {
            assert!(answered_on_another_domain(&Method::GET, path), "{path}");
        }
        for path in [
            "/login",
            "/account",
            "/admin",
            "/admin/look",
            "/setup",
            "/join",
            "/api/sites/x/upload",
            "/healthz",
            "/email/confirm",
            "/sites",
        ] {
            assert!(!answered_on_another_domain(&Method::GET, path), "{path}");
        }
        assert!(answered_on_another_domain(&Method::POST, "/contact"));
        assert!(!answered_on_another_domain(&Method::POST, "/login"));
        assert!(!answered_on_another_domain(&Method::DELETE, "/p/about"));
    }

    #[test]
    fn signing_in_on_another_domain_goes_to_the_main_one() {
        use axum::http::Method;
        let sent = off_main_domain(
            &Method::GET,
            "/login",
            Some("next=/p/a"),
            Some("second.example"),
        );
        assert!(matches!(sent, OffMain::SendTo(_)), "{sent:?}");
        if let OffMain::SendTo(sent) = sent {
            assert_eq!(sent.status(), axum::http::StatusCode::SEE_OTHER);
            assert_eq!(
                sent.headers()["location"],
                "https://second.example/login?next=/p/a"
            );
        }
        assert!(matches!(
            off_main_domain(&Method::POST, "/login", None, Some("second.example")),
            OffMain::NotHere
        ));
        assert!(matches!(
            off_main_domain(&Method::GET, "/admin", None, None),
            OffMain::NotHere
        ));
        assert!(matches!(
            off_main_domain(&Method::GET, "/p/about", None, None),
            OffMain::Answer
        ));
    }
}
