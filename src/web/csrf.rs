//! Refusing forms sent from other websites (cross-site request forgery).
//!
//! The risk: a visitor is logged in to Bottleship, opens some other website, and
//! that site quietly sends a form to Bottleship ("create an admin", "sign out
//! everywhere"). The browser attaches the login cookie to it, so Bottleship would
//! think the visitor asked.
//!
//! The defence: every request that changes something must prove it was sent
//! from Bottleship's own pages. Browsers state this in two headers that web pages
//! can't set or fake:
//!
//! 1. `Sec-Fetch-Site`, sent by all current browsers. Bottleship accepts only
//!    `same-origin`.
//! 2. `Origin`, the address of the page that sent the form. Bottleship accepts it
//!    only when it names the same scheme (`http`/`https`) and host as the
//!    request itself.
//!
//! A request with neither is refused too. Browsers always send one of them on
//! a form, so a missing header means the sender isn't an ordinary browser,
//! and a script on the server's own network has no business changing things
//! without saying where it comes from.
//!
//! `SameSite=Lax` on the login cookie helps but isn't enough on its own:
//! `donate.example.com` and `bottleship.example.com` count as the same site, so a
//! hosted page could still send forms to Bottleship's admin address (see the plan
//! corrections of 2026-11-05).
//!
//! The request's own host is its `Host` header, which Caddy passes on
//! unchanged. Its scheme is plain `http` when visitors reach Bottleship directly,
//! and what Caddy says (see [`crate::net::arrival`]) when it comes through
//! Caddy. Comparing the scheme too means a page on `http://example.com`
//! can't send forms to `https://example.com`.

use axum::http::header::{HOST, ORIGIN};
use axum::http::{HeaderMap, Method};

use crate::net::Scheme;

/// Why a request that changes something was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossSiteRefusal {
    /// The browser says it came from another site.
    FromAnotherSite,
    /// It says nothing about where it came from.
    NoSign,
}

impl CrossSiteRefusal {
    /// What to tell the sender. Deliberately short: it is for people whose
    /// own page was open for too long, and for people being tricked.
    pub fn message(self) -> &'static str {
        match self {
            Self::FromAnotherSite => {
                "Bottleship only accepts forms sent from its own pages. Open Bottleship directly and try again."
            }
            Self::NoSign => {
                "Bottleship could not tell where this form came from, so it was not accepted. Open Bottleship's own page and try again."
            }
        }
    }
}

/// Only reading never needs checking. Everything else (POST, PUT, DELETE,
/// and any method not known yet) does.
pub fn needs_check(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD)
}

/// Accepts the request only if it proves it came from Bottleship's own pages.
/// `scheme` is how the visitor reached Bottleship.
pub fn check(headers: &HeaderMap, scheme: Scheme) -> Result<(), CrossSiteRefusal> {
    if let Some(site) = headers.get("sec-fetch-site") {
        return if site.as_bytes() == b"same-origin" {
            Ok(())
        } else {
            Err(CrossSiteRefusal::FromAnotherSite)
        };
    }

    let Some(origin) = headers.get(ORIGIN).and_then(|value| value.to_str().ok()) else {
        return Err(if headers.contains_key(ORIGIN) {
            // Present but unreadable: certainly not a browser's honest answer.
            CrossSiteRefusal::FromAnotherSite
        } else {
            CrossSiteRefusal::NoSign
        });
    };
    let host = headers.get(HOST).and_then(|value| value.to_str().ok());

    match (origin_parts(origin), host) {
        (Some((from_scheme, from)), Some(host))
            if from_scheme == scheme && from.eq_ignore_ascii_case(host) =>
        {
            Ok(())
        }
        _ => Err(CrossSiteRefusal::FromAnotherSite),
    }
}

/// The scheme and `host:port` of an `Origin` value such as
/// `https://bottleship.example`. `None` for `null` (what browsers send from
/// sandboxed pages) and for anything that isn't a plain web origin.
fn origin_parts(origin: &str) -> Option<(Scheme, &str)> {
    let (scheme, authority) = if let Some(rest) = origin.strip_prefix("https://") {
        (Scheme::Https, rest)
    } else {
        (Scheme::Http, origin.strip_prefix("http://")?)
    };
    // An origin has no path, query or login details.
    if authority.is_empty() || authority.contains(['/', '?', '#', '@']) {
        return None;
    }
    Some((scheme, authority))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn check_http(headers: &HeaderMap) -> Result<(), CrossSiteRefusal> {
        check(headers, Scheme::Http)
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(
                *name,
                HeaderValue::from_str(value).unwrap_or_else(|_| HeaderValue::from_static("")),
            );
        }
        map
    }

    #[test]
    fn only_reading_goes_unchecked() {
        assert!(!needs_check(&Method::GET));
        assert!(!needs_check(&Method::HEAD));
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            assert!(needs_check(&method), "{method}");
        }
    }

    #[test]
    fn a_browser_saying_same_origin_is_accepted() {
        assert_eq!(
            check_http(&headers(&[("sec-fetch-site", "same-origin")])),
            Ok(())
        );
    }

    #[test]
    fn a_browser_saying_another_site_is_refused_whatever_else_it_says() {
        for site in ["cross-site", "same-site", "none", ""] {
            let sent = headers(&[
                ("sec-fetch-site", site),
                ("origin", "http://bottleship.lan:8585"),
                ("host", "bottleship.lan:8585"),
            ]);
            assert_eq!(
                check_http(&sent),
                Err(CrossSiteRefusal::FromAnotherSite),
                "{site:?}"
            );
        }
    }

    #[test]
    fn an_origin_naming_this_host_is_accepted() {
        for (origin, host) in [
            ("http://bottleship.lan:8585", "bottleship.lan:8585"),
            ("http://192.168.1.5:8585", "192.168.1.5:8585"),
        ] {
            assert_eq!(
                check_http(&headers(&[("origin", origin), ("host", host)])),
                Ok(()),
                "{origin} vs {host}"
            );
        }
        // Through Caddy over https.
        for (origin, host) in [
            ("https://example.com", "example.com"),
            ("https://Example.com", "example.com"),
        ] {
            assert_eq!(
                check(
                    &headers(&[("origin", origin), ("host", host)]),
                    Scheme::Https
                ),
                Ok(()),
                "{origin} vs {host}"
            );
        }
    }

    #[test]
    fn the_scheme_must_match_too() {
        // A plain-http page can't send forms to the https Bottleship, and the
        // other way round.
        assert_eq!(
            check(
                &headers(&[("origin", "http://example.com"), ("host", "example.com")]),
                Scheme::Https
            ),
            Err(CrossSiteRefusal::FromAnotherSite)
        );
        assert_eq!(
            check_http(&headers(&[
                ("origin", "https://bottleship.lan"),
                ("host", "bottleship.lan")
            ])),
            Err(CrossSiteRefusal::FromAnotherSite)
        );
    }

    #[test]
    fn an_origin_naming_any_other_host_is_refused() {
        for (origin, host) in [
            ("https://evil.example", "bottleship.example.com"),
            // Same name, different port: a different origin.
            ("http://bottleship.lan:9999", "bottleship.lan:8585"),
            ("http://bottleship.lan", "bottleship.lan:8585"),
            // A look-alike that merely starts with the right name.
            (
                "https://bottleship.example.com.evil.example",
                "bottleship.example.com",
            ),
            // A sibling subdomain, such as a hosted page, is another origin.
            ("https://donate.example.com", "bottleship.example.com"),
        ] {
            assert_eq!(
                check_http(&headers(&[("origin", origin), ("host", host)])),
                Err(CrossSiteRefusal::FromAnotherSite),
                "{origin} vs {host}"
            );
        }
    }

    #[test]
    fn odd_origins_are_refused() {
        for origin in [
            "null",
            "",
            "bottleship.lan:8585",
            "ftp://bottleship.lan:8585",
            "http://bottleship.lan:8585/",
            "http://bottleship.lan:8585/path",
            "http://user@bottleship.lan:8585",
            "http://",
        ] {
            assert_eq!(
                check_http(&headers(&[
                    ("origin", origin),
                    ("host", "bottleship.lan:8585")
                ])),
                Err(CrossSiteRefusal::FromAnotherSite),
                "{origin:?}"
            );
        }
    }

    #[test]
    fn an_origin_with_no_host_to_compare_is_refused() {
        assert_eq!(
            check_http(&headers(&[("origin", "http://bottleship.lan:8585")])),
            Err(CrossSiteRefusal::FromAnotherSite)
        );
    }

    #[test]
    fn saying_nothing_is_refused() {
        assert_eq!(
            check_http(&headers(&[("host", "bottleship.lan:8585")])),
            Err(CrossSiteRefusal::NoSign)
        );
        assert_eq!(check_http(&HeaderMap::new()), Err(CrossSiteRefusal::NoSign));
    }
}
