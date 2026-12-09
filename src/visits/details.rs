//! What a visit says about where it came from and what it was seen with
//! (#460): worked out in memory from one request, and only the answer is
//! counted. The `User-Agent`, the full referring address and the visitor's
//! address are never kept.
//!
//! The browser, system and device come from a small reading of the
//! `User-Agent` (no list from elsewhere): good enough for "mostly phones,
//! mostly Firefox", and nothing more is wanted.

/// The most characters a counted value keeps (a referring site's name, a
/// campaign).
pub const MAX_VALUE_CHARS: usize = 60;

/// A `Host` header's name without its port.
pub fn host_only(host: &str) -> &str {
    match host.rfind(':') {
        Some(colon) if !host.ends_with(']') => &host[..colon],
        _ => host,
    }
}

/// The browser family named in a `User-Agent`.
pub fn browser(agent: &str) -> &'static str {
    let a = agent.to_ascii_lowercase();
    // Order matters: many browsers also say "chrome" and "safari".
    if a.contains("edg/") || a.contains("edge/") || a.contains("edga/") || a.contains("edgios/") {
        "Edge"
    } else if a.contains("opr/") || a.contains("opera") {
        "Opera"
    } else if a.contains("samsungbrowser/") {
        "Samsung Internet"
    } else if a.contains("vivaldi/") {
        "Vivaldi"
    } else if a.contains("firefox/") || a.contains("fxios/") {
        "Firefox"
    } else if a.contains("chrome/") || a.contains("crios/") || a.contains("chromium/") {
        "Chrome"
    } else if a.contains("safari/") && (a.contains("version/") || a.contains("mobile/")) {
        "Safari"
    } else if a.is_empty() {
        "Unknown"
    } else {
        "Other"
    }
}

/// The operating system named in a `User-Agent`.
pub fn system(agent: &str) -> &'static str {
    let a = agent.to_ascii_lowercase();
    if a.contains("android") {
        "Android"
    } else if a.contains("iphone") || a.contains("ipad") || a.contains("ipod") {
        "iOS"
    } else if a.contains("cros") {
        "ChromeOS"
    } else if a.contains("windows") {
        "Windows"
    } else if a.contains("mac os x") || a.contains("macintosh") {
        "macOS"
    } else if a.contains("linux") || a.contains("x11") {
        "Linux"
    } else if a.is_empty() {
        "Unknown"
    } else {
        "Other"
    }
}

/// Phone, tablet or desktop, from a `User-Agent`.
pub fn device(agent: &str) -> &'static str {
    let a = agent.to_ascii_lowercase();
    if a.contains("ipad")
        || a.contains("tablet")
        || (a.contains("android") && !a.contains("mobile"))
    {
        "Tablet"
    } else if a.contains("mobile") || a.contains("iphone") || a.contains("ipod") {
        "Phone"
    } else if a.is_empty() {
        "Unknown"
    } else {
        "Desktop"
    }
}

/// The referring site's name from a `Referer`, or `None` when there is none,
/// it isn't a web address, or it is one of `own` (moving about the same
/// Bottleship isn't a source). Only the name is kept: never the path or the
/// query, which can hold anything.
pub fn referring_site(referer: Option<&str>, own: &[&str]) -> Option<String> {
    let referer = referer?.trim();
    let rest = referer
        .strip_prefix("https://")
        .or_else(|| referer.strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    // No user names in the count (`user@host`).
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host.rfind(':') {
        Some(colon)
            if !host.ends_with(']') && host[colon + 1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            &host[..colon]
        }
        _ => host,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if host.is_empty()
        || host.len() > MAX_VALUE_CHARS
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'[' | b']' | b':'))
    {
        return None;
    }
    let is_own = own.iter().any(|name| {
        let name = name.trim_end_matches('.').to_ascii_lowercase();
        let name = name.strip_prefix("www.").unwrap_or(&name);
        host == name
    });
    (!is_own).then_some(host)
}

/// A `utm_` value from a page's query (`source` for `utm_source`), tidied:
/// lower case, letters, digits and `-_.` only, at most [`MAX_VALUE_CHARS`].
pub fn campaign_value(query: Option<&str>, name: &str) -> Option<String> {
    let wanted = format!("utm_{name}");
    query?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        if !key.eq_ignore_ascii_case(&wanted) {
            return None;
        }
        let value: String = percent_encoding::percent_decode_str(&value.replace('+', " "))
            .decode_utf8_lossy()
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| if c.is_whitespace() { '-' } else { c })
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .take(MAX_VALUE_CHARS)
            .collect();
        (!value.is_empty()).then_some(value)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const FIREFOX_LINUX: &str =
        "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";
    const CHROME_WINDOWS: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
    const EDGE_WINDOWS: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
    const SAFARI_IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
    const SAFARI_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";
    const CHROME_ANDROID_PHONE: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";
    const SAMSUNG_TABLET: &str = "Mozilla/5.0 (Linux; Android 13; SM-X700) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/26.0 Chrome/122.0.0.0 Safari/537.36";
    const IPAD: &str = "Mozilla/5.0 (iPad; CPU OS 17_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.6 Mobile/15E148 Safari/604.1";
    const FIREFOX_IOS: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) FxiOS/133.0 Mobile/15E148 Safari/605.1.15";
    const CHROMEBOOK: &str = "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

    #[test]
    fn common_browsers_systems_and_devices_are_named() {
        for (agent, b, s, d) in [
            (FIREFOX_LINUX, "Firefox", "Linux", "Desktop"),
            (CHROME_WINDOWS, "Chrome", "Windows", "Desktop"),
            (EDGE_WINDOWS, "Edge", "Windows", "Desktop"),
            (SAFARI_IPHONE, "Safari", "iOS", "Phone"),
            (SAFARI_MAC, "Safari", "macOS", "Desktop"),
            (CHROME_ANDROID_PHONE, "Chrome", "Android", "Phone"),
            (SAMSUNG_TABLET, "Samsung Internet", "Android", "Tablet"),
            (IPAD, "Safari", "iOS", "Tablet"),
            (FIREFOX_IOS, "Firefox", "iOS", "Phone"),
            (CHROMEBOOK, "Chrome", "ChromeOS", "Desktop"),
            ("", "Unknown", "Unknown", "Unknown"),
            ("curl/8.11.1", "Other", "Other", "Desktop"),
        ] {
            assert_eq!(
                (browser(agent), system(agent), device(agent)),
                (b, s, d),
                "{agent}"
            );
        }
    }

    #[test]
    fn only_the_referring_sites_name_is_kept() {
        let own = ["example.com", "blog.example.com"];
        for (referer, want) in [
            (
                Some("https://www.google.com/search?q=secret+thing"),
                Some("google.com"),
            ),
            (
                Some("https://news.ycombinator.com/item?id=1"),
                Some("news.ycombinator.com"),
            ),
            (
                Some("http://Someone:pw@Forum.Example.ORG:8443/t/1"),
                Some("forum.example.org"),
            ),
            (Some("https://example.com/admin"), None),
            (Some("https://www.example.com/"), None),
            (Some("https://blog.example.com/post"), None),
            (Some("android-app://com.google.android.gm/"), None),
            (Some("not a link"), None),
            (Some("https:///nothing"), None),
            (Some("https://[2001:db8::1]:8080/x"), Some("[2001:db8::1]")),
            (None, None),
        ] {
            assert_eq!(
                referring_site(referer, &own).as_deref(),
                want,
                "{referer:?}"
            );
        }
    }

    #[test]
    fn campaign_values_are_read_and_tidied() {
        let q = Some("a=1&utm_source=Newsletter%20Dec&UTM_CAMPAIGN=winter+sale!&utm_medium=email");
        assert_eq!(
            campaign_value(q, "source").as_deref(),
            Some("newsletter-dec")
        );
        assert_eq!(
            campaign_value(q, "campaign").as_deref(),
            Some("winter-sale")
        );
        assert_eq!(campaign_value(Some("utm_source="), "source"), None);
        assert_eq!(campaign_value(Some("x=1"), "source"), None);
        assert_eq!(campaign_value(None, "source"), None);
        let long = format!("utm_source={}", "a".repeat(500));
        assert_eq!(
            campaign_value(Some(&long), "source").unwrap().len(),
            MAX_VALUE_CHARS
        );
        assert_eq!(
            campaign_value(Some("utm_source=%3Cscript%3E"), "source").as_deref(),
            Some("script")
        );
    }
}
