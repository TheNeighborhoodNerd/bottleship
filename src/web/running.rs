//! What the gate does for "running the site" (step 22): the announcement
//! banners, the maintenance rule for Bottleship's own pages, and the private
//! visitor count for them.

use std::net::IpAddr;
use std::sync::Arc;

use axum::http::header::{RETRY_AFTER, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, Method, Response as HttpResponse};
use jiff::tz::TimeZone;

use crate::announcements::Kind;
use crate::auth::Session;
use crate::visits::{PLACE_BOTTLESHIP, Seen, Who};
use crate::web::clock::Moment;
use crate::web::ui::Banner;
use crate::web::{AppState, log_problem};

/// The banners the visitor sees on this page: the live announcements for
/// them, soonest end first. A problem reading them shows none (a banner is
/// never worth a broken page).
pub(super) async fn banners(
    state: &AppState,
    session: Option<&Session>,
    site: crate::hub_site::HubSiteId,
    zone: &TimeZone,
    now: i64,
) -> Arc<[Banner]> {
    // Called before the request's site is set, so the site is given.
    let announcements = state.announcements().in_site(site);
    match announcements.any_showing(now).await {
        Ok(false) => return Arc::from([]),
        Ok(true) => {}
        Err(error) => {
            log_problem(&error);
            return Arc::from([]);
        }
    }
    let viewer = match state.sites().viewer_for(session).await {
        Ok(viewer) => viewer,
        Err(error) => {
            log_problem(&error);
            return Arc::from([]);
        }
    };
    match announcements.showing_to(&viewer, now).await {
        Ok(showing) => showing
            .into_iter()
            .map(|announcement| Banner {
                warning: announcement.kind == Kind::Warning,
                message: announcement.message,
                until: Moment::in_zone(announcement.ends_at, zone).shown,
            })
            .collect(),
        Err(error) => {
            log_problem(&error);
            Arc::from([])
        }
    }
}

/// Pages that are never put in maintenance, so an admin can always sign in
/// and switch it off: signing in and out, two-factor, the account page, the
/// admin pages, first-run set-up, and the files every page needs.
pub(super) fn stays_open(path: &str) -> bool {
    // Build jobs and Git webhooks keep working too (step 34).
    // The status page too (step 40): it is what visitors look at then.
    const OPEN: [&str; 10] = [
        "/login", "/logout", "/account", "/admin", "/setup", "/healthz", "/api", "/hooks",
        "/status", "/badge",
    ];
    OPEN.iter().any(|open| {
        path == *open
            || path
                .strip_prefix(open)
                .is_some_and(|rest| rest.starts_with('/'))
    }) || path.starts_with("/static/")
        || path == crate::web::theme::THEME_PATH
        || path == crate::web::theme::PAGE_THEME_PATH
        || path == crate::web::theme::CUSTOM_CSS_PATH
        || path == crate::web::theme::THEME_OFF_PATH
        || path == crate::web::theme::THEME_ON_PATH
        || path == "/email/confirm"
        || path == crate::web::ui::LOGO_PATH
        || path == crate::theme::look::BACKGROUND_PATH
        || path == crate::web::ui::FAVICON_PATH
}

/// A `Retry-After` header for a maintenance answer, if there is an expected
/// end.
pub fn retry_after_header<B>(response: &mut HttpResponse<B>, until: Option<i64>, now: i64) {
    if let Some(seconds) = crate::maintenance::retry_after(until, now)
        && let Ok(value) = HeaderValue::from_str(&seconds.to_string())
    {
        response.headers_mut().insert(RETRY_AFTER, value);
    }
}

/// What to count for a request to Bottleship's own pages, worked out before the
/// request is handed on and used once the answer is known.
pub(super) struct ToCount {
    path: String,
    account: Option<i64>,
    address: IpAddr,
    agent: String,
    /// For the breakdowns (#460), held only until the answer is counted.
    referer: Option<String>,
    query: Option<String>,
    host: Option<String>,
    at_home: bool,
}

impl ToCount {
    /// `None` for anything that isn't a public or template page, or a
    /// dashboard: only these are counted, and only a `GET`.
    pub(super) fn of(
        method: &Method,
        path: &str,
        query: Option<&str>,
        headers: &HeaderMap,
        session: Option<&Session>,
        address: IpAddr,
        at_home: bool,
    ) -> Option<Self> {
        if method != Method::GET {
            return None;
        }
        let path = countable_path(path, query)?;
        let agent = headers
            .get(USER_AGENT)
            .and_then(|agent| agent.to_str().ok())
            .unwrap_or("")
            .to_string();
        let header = |name: axum::http::HeaderName| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };
        Some(Self {
            path,
            account: session.map(|session| session.account_id().get()),
            address,
            agent,
            referer: header(axum::http::header::REFERER),
            query: query.map(str::to_string),
            host: header(axum::http::header::HOST)
                .map(|host| crate::visits::details::host_only(&host).to_string()),
            at_home,
        })
    }

    /// Counts it, if the page was answered.
    pub(super) fn count(&self, state: &AppState, status: axum::http::StatusCode, now: i64) {
        if status != axum::http::StatusCode::OK {
            return;
        }
        let who = match self.account {
            Some(id) => Who::Account(id),
            None => Who::Stranger {
                address: self.address,
                agent: &self.agent,
            },
        };
        let own: Vec<&str> = self.host.as_deref().into_iter().collect();
        let seen = Seen {
            agent: &self.agent,
            referer: self.referer.as_deref(),
            query: self.query.as_deref(),
            address: Some(self.address),
            at_home: self.at_home,
            own: &own,
        };
        state
            .visits
            .view_seen(now, PLACE_BOTTLESHIP, &self.path, who, &seen);
    }
}

/// The name a page is counted under, or `None` if it isn't counted:
/// the front door, the lists of websites, dashboards and pages, a dashboard
/// (by number) and a template page. Never admin pages, forms, files or
/// anything with a visitor's own words in it.
fn countable_path(path: &str, query: Option<&str>) -> Option<String> {
    use crate::web::pages::common::{DASHBOARD, DASHBOARDS, HOME, PAGE_PREFIX, PAGES, SITES_MENU};
    if [HOME, SITES_MENU, DASHBOARDS, PAGES].contains(&path) {
        return Some(path.to_string());
    }
    if path == DASHBOARD {
        let id = crate::web::form::FormAnswers::parse(query.unwrap_or(""))
            .get("id")
            .map(str::to_string)?;
        let plain = !id.is_empty() && id.len() <= 10 && id.bytes().all(|b| b.is_ascii_digit());
        return plain.then(|| format!("{DASHBOARD}/{id}"));
    }
    path.strip_prefix(PAGE_PREFIX)
        .filter(|slug| {
            !slug.is_empty()
                && slug.len() <= 100
                && slug
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .map(|_| path.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn signing_in_and_the_admin_pages_are_never_in_maintenance() {
        for open in [
            "/login",
            "/login/code",
            "/login/forgot",
            "/logout",
            "/account",
            "/account/two-factor/start",
            "/admin",
            "/admin/maintenance",
            "/setup",
            "/healthz",
            "/static/bottleship.css",
            "/theme-off",
            "/email/confirm",
            "/site-logo",
            "/favicon.ico",
        ] {
            assert!(stays_open(open), "{open}");
        }
        for shut in [
            "/",
            "/sites",
            "/dashboards",
            "/dashboard",
            "/p/help",
            "/join",
            "/accounting",
            "/administrator",
            "/gate/continue",
        ] {
            assert!(!stays_open(shut), "{shut}");
        }
    }

    #[test]
    fn only_public_and_template_pages_and_dashboards_are_counted() {
        assert_eq!(countable_path("/", None).as_deref(), Some("/"));
        assert_eq!(countable_path("/sites", None).as_deref(), Some("/sites"));
        assert_eq!(
            countable_path("/dashboard", Some("id=3")).as_deref(),
            Some("/dashboard/3")
        );
        assert_eq!(countable_path("/dashboard", Some("id=x")), None);
        assert_eq!(countable_path("/dashboard", None), None);
        assert_eq!(
            countable_path("/p/help-me", None).as_deref(),
            Some("/p/help-me")
        );
        for not in [
            "/admin",
            "/admin/users",
            "/login",
            "/account",
            "/dashboard/status",
            "/page-picture",
            "/static/bottleship.css",
            "/p/",
            "/p/a b",
            "/sites/enter",
        ] {
            assert_eq!(countable_path(not, None), None, "{not}");
        }
    }
}
