//! The cookie that ties a Plex sign-in (or an admin connecting Plex) to the
//! browser that started it (roadmap step 18). Only a random value is in it;
//! the PIN's number stays on the server.

use crate::net::Scheme;

/// How long the browser keeps the cookie: as long as a PIN is good.
const COOKIE_SECONDS: i64 = crate::plex::PIN_SECONDS;

/// The cookie's name. Over https the `__Host-` prefix makes browsers refuse
/// it unless it came over https from exactly this address.
pub fn cookie_name(scheme: Scheme) -> &'static str {
    match scheme {
        Scheme::Https => "__Host-bottleship_plex",
        Scheme::Http => "bottleship_plex",
    }
}

/// `Lax` (not `Strict`): the browser comes back from Plex's page by
/// following a link from another site, and must still bring the cookie.
pub fn set_cookie(scheme: Scheme, token: &str) -> String {
    let secure = if scheme == Scheme::Https {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{}={token}; Path=/; Max-Age={COOKIE_SECONDS}; HttpOnly; SameSite=Lax{secure}",
        cookie_name(scheme)
    )
}

pub fn clear_cookie(scheme: Scheme) -> String {
    let secure = if scheme == Scheme::Https {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure}",
        cookie_name(scheme)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_the_cookie_is_host_locked_and_secure() {
        let online = set_cookie(Scheme::Https, "abc");
        assert!(
            online.starts_with("__Host-bottleship_plex=abc; Path=/; "),
            "{online}"
        );
        assert!(online.ends_with("; Secure"));
        assert!(online.contains("HttpOnly") && online.contains("SameSite=Lax"));
        assert!(!online.contains("Domain"));
        let home = set_cookie(Scheme::Http, "abc");
        assert!(home.starts_with("bottleship_plex=abc; "));
        assert!(!home.contains("Secure"));
        assert!(clear_cookie(Scheme::Https).contains("Max-Age=0"));
        assert!(clear_cookie(Scheme::Https).starts_with("__Host-bottleship_plex=; "));
    }
}
