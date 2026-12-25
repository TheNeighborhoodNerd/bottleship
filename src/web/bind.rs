//! Ties a one-time ticket to the browser that asked for it.
//!
//! A ticket (for a private website or a gated app) arrives in a link,
//! `/.bottleship/pass?ticket=...`, and is swapped there for a pass tied to the
//! Bottleship login that made it. On its own, such a link could be sent to someone
//! else, who would then browse as the sender (security review, 2026-11-13;
//! fix it). So before going to Bottleship for a ticket, the website's or app's
//! own address gives the browser a random value in a cookie, and sends only
//! its fingerprint (the "mark") along to Bottleship. The ticket remembers the mark,
//! and the swap only works with the cookie that matches it.
//!
//! The cookie is only ever sent to `/.bottleship/pass`, which every proxy already
//! passes to Bottleship, so apps never see it and no proxy settings change.

use axum::http::HeaderMap;
use axum::http::header::COOKIE;

use crate::auth::{AuthError, Exposure};
use crate::sites::visitors::{fingerprint, new_token};

/// The cookie's name in home-network mode (plain http).
pub const COOKIE_AT_HOME: &str = "bottleship_bind";
/// The cookie's name online: `__Secure-` cookies only come over https.
/// (Not `__Host-`, which needs `Path=/` and would reach the app.)
pub const COOKIE_ONLINE: &str = "__Secure-bottleship_bind";
/// How long the browser keeps the value: long enough to sign in.
pub const BIND_SECONDS: i64 = 15 * 60;
/// The query name the mark travels under.
pub const MARK: &str = "bind";
/// `/.bottleship/pass?probe=1`: after a failed swap in a browser that sent no
/// value, the value is given again and the browser comes back here once.
/// If it still sends none, it blocks cookies for this address: going round
/// through Bottleship again would never end (found in dev-box's runs,
/// 2026-11-14), so the visitor is told instead (2026-11-14).
pub const PROBE: &str = "probe";

pub fn cookie_name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::HomeNetworkOnly => COOKIE_AT_HOME,
        Exposure::Online => COOKIE_ONLINE,
    }
}

/// The browser's value, if it sent exactly one that looks like Bottleship's.
/// Two count as none: one may have been planted by another address.
pub fn from_cookies(headers: &HeaderMap, exposure: Exposure) -> Option<String> {
    let wanted = cookie_name(exposure);
    let mut found = None;
    for header in headers.get_all(COOKIE) {
        let Ok(text) = header.to_str() else {
            continue;
        };
        for pair in text.split(';') {
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            if name.trim() != wanted {
                continue;
            }
            if found.is_some() {
                return None;
            }
            let value = value.trim();
            if !is_hex(value, 64) {
                return None;
            }
            found = Some(value.to_string());
        }
    }
    found
}

/// The browser's value if it has one, or a new one (and the cookie that
/// gives it to the browser). Reusing a value keeps two tabs signing in at
/// once from undoing each other.
pub fn value_for(
    headers: &HeaderMap,
    exposure: Exposure,
) -> Result<(String, Option<String>), AuthError> {
    if let Some(value) = from_cookies(headers, exposure) {
        return Ok((value, None));
    }
    let value = new_token()?;
    let cookie = set_cookie(&value, exposure);
    Ok((value, Some(cookie)))
}

/// The `Set-Cookie` text giving the browser `value`, for this address only.
pub fn set_cookie(value: &str, exposure: Exposure) -> String {
    let secure = match exposure {
        Exposure::HomeNetworkOnly => "",
        Exposure::Online => "; Secure",
    };
    format!(
        "{}={value}; Path={}; Max-Age={BIND_SECONDS}; HttpOnly; SameSite=Lax{secure}",
        cookie_name(exposure),
        crate::web::hosted::PASS_PATH,
    )
}

/// The answer to a failed swap in a browser that sent no value: a new
/// value, and back to this address's `/.bottleship/pass?probe=1` to see whether
/// the browser kept it.
pub fn probe(exposure: Exposure) -> Result<axum::response::Response, AuthError> {
    use axum::http::header::{CACHE_CONTROL, LOCATION, SET_COOKIE};
    use axum::http::{HeaderValue, StatusCode};
    use axum::response::IntoResponse;

    let cookie = set_cookie(&new_token()?, exposure);
    let mut response = (
        StatusCode::SEE_OTHER,
        [(
            LOCATION,
            HeaderValue::from_static(concat!("/.bottleship/pass?", "probe", "=1")),
        )],
    )
        .into_response();
    let headers = response.headers_mut();
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        headers.append(SET_COOKIE, cookie);
    }
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// Whether a `/.bottleship/pass` query is the probe's return.
pub fn is_probe(query: &str) -> bool {
    crate::web::form::FormAnswers::parse(query)
        .get(PROBE)
        .is_some()
}

/// The mark for a value, as it goes in a link (hexadecimal).
pub fn mark_of(value: &str) -> String {
    crate::auth::hex(&fingerprint(value))
}

/// A mark read from a link, as stored with a ticket. `None` unless it is
/// exactly a fingerprint's length of hexadecimal.
pub fn read_mark(text: &str) -> Option<Vec<u8>> {
    if !is_hex(text, 64) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// Whether the browser's value matches the mark stored with a ticket.
pub fn matches(value: Option<&str>, stored: Option<&[u8]>) -> bool {
    let (Some(value), Some(stored)) = (value, stored) else {
        return false;
    };
    subtle::ConstantTimeEq::ct_eq(fingerprint(value).as_slice(), stored).into()
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use axum::http::HeaderValue;

    fn with_cookie(text: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, HeaderValue::from_str(text).unwrap());
        headers
    }

    #[test]
    fn a_value_matches_only_its_own_mark() {
        let value = new_token().unwrap();
        let other = new_token().unwrap();
        let mark = read_mark(&mark_of(&value)).unwrap();
        assert!(matches(Some(&value), Some(&mark)));
        assert!(!matches(Some(&other), Some(&mark)));
        assert!(!matches(None, Some(&mark)));
        assert!(!matches(Some(&value), None));
    }

    #[test]
    fn only_one_well_formed_cookie_counts() {
        let value = "a".repeat(64);
        let one = with_cookie(&format!("bottleship_bind={value}"));
        assert_eq!(
            from_cookies(&one, Exposure::HomeNetworkOnly),
            Some(value.clone())
        );
        // Online, only the `__Secure-` name counts.
        assert_eq!(from_cookies(&one, Exposure::Online), None);
        let two = with_cookie(&format!("bottleship_bind={value}; bottleship_bind={value}"));
        assert_eq!(from_cookies(&two, Exposure::HomeNetworkOnly), None);
        let odd = with_cookie("bottleship_bind=not-hex");
        assert_eq!(from_cookies(&odd, Exposure::HomeNetworkOnly), None);
    }

    #[test]
    fn marks_must_be_a_whole_fingerprint() {
        assert!(read_mark(&"0f".repeat(32)).is_some());
        for bad in ["", "0f", &"0f".repeat(33), &"zz".repeat(32)] {
            assert!(read_mark(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_probe_gives_a_value_and_comes_back_to_the_pass_address() {
        let response = probe(Exposure::Online).unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::SEE_OTHER);
        let location = response
            .headers()
            .get(axum::http::header::LOCATION)
            .unwrap();
        assert_eq!(
            location,
            &format!("{}?{PROBE}=1", crate::web::hosted::PASS_PATH)
        );
        assert!(is_probe(
            location.to_str().unwrap().split_once('?').unwrap().1
        ));
        let cookie = response
            .headers()
            .get(axum::http::header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(cookie.starts_with("__Secure-bottleship_bind="), "{cookie}");
        assert!(!is_probe("ticket=abc"));
    }

    #[test]
    fn the_cookie_only_goes_to_the_pass_address() {
        let cookie = set_cookie("ab", Exposure::Online);
        assert!(cookie.starts_with("__Secure-bottleship_bind=ab; Path=/.bottleship/pass;"));
        assert!(cookie.contains("HttpOnly") && cookie.contains("Secure"));
        assert!(!set_cookie("ab", Exposure::HomeNetworkOnly).contains("Secure"));
    }
}
