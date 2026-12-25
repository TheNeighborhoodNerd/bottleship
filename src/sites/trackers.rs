//! Companies known for following people from site to site (#464,
//! 2026-12-03: known trackers get a stronger warning than other
//! outside sites). An admin may still allow them: this only chooses the warning.
//!
//! By the end of the site's name, so `www.example.com` and
//! `cdn.example.com` both match `example.com`. Kept short and well known;
//! anything not here gets the ordinary warning, which already says what
//! every outside site receives. `scripts/no-google.sh` skips this file: it
//! names these sites to warn against them.

/// (end of the site's name, the company), in order of the company.
const TRACKERS: &[(&str, &str)] = &[
    ("amazon-adsystem.com", "Amazon"),
    ("clarity.ms", "Microsoft"),
    ("bing.com", "Microsoft"),
    ("criteo.com", "Criteo"),
    ("criteo.net", "Criteo"),
    ("doubleclick.net", "Google"),
    ("google-analytics.com", "Google"),
    ("googleadservices.com", "Google"),
    ("googleapis.com", "Google"),
    ("googlesyndication.com", "Google"),
    ("googletagmanager.com", "Google"),
    ("googleusercontent.com", "Google"),
    ("google.com", "Google"),
    ("gstatic.com", "Google"),
    ("recaptcha.net", "Google"),
    ("youtube.com", "Google"),
    ("youtube-nocookie.com", "Google"),
    ("ytimg.com", "Google"),
    ("hotjar.com", "Hotjar"),
    ("hotjar.io", "Hotjar"),
    ("hs-analytics.net", "HubSpot"),
    ("hs-scripts.com", "HubSpot"),
    ("licdn.com", "LinkedIn"),
    ("linkedin.com", "LinkedIn"),
    ("facebook.com", "Meta"),
    ("facebook.net", "Meta"),
    ("fbcdn.net", "Meta"),
    ("instagram.com", "Meta"),
    ("mixpanel.com", "Mixpanel"),
    ("outbrain.com", "Outbrain"),
    ("pinimg.com", "Pinterest"),
    ("pinterest.com", "Pinterest"),
    ("quantserve.com", "Quantcast"),
    ("scorecardresearch.com", "Comscore"),
    ("segment.com", "Segment"),
    ("segment.io", "Segment"),
    ("sc-static.net", "Snap"),
    ("snapchat.com", "Snap"),
    ("taboola.com", "Taboola"),
    ("tiktok.com", "TikTok"),
    ("tiktokcdn.com", "TikTok"),
    ("twimg.com", "X (Twitter)"),
    ("twitter.com", "X (Twitter)"),
    ("x.com", "X (Twitter)"),
    ("mc.yandex.ru", "Yandex"),
    ("yandex.ru", "Yandex"),
];

/// The company behind `host`, when it is a known tracker.
pub fn company(host: &str) -> Option<&'static str> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    TRACKERS
        .iter()
        .find(|(end, _)| {
            host == *end
                || host
                    .strip_suffix(end)
                    .is_some_and(|before| before.ends_with('.'))
        })
        .map(|(_, company)| *company)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_matches_by_the_end_of_its_name_only() {
        assert_eq!(company("fonts.googleapis.com"), Some("Google"));
        assert_eq!(company("WWW.YOUTUBE-NOCOOKIE.COM."), Some("Google"));
        assert_eq!(company("connect.facebook.net"), Some("Meta"));
        assert_eq!(company("x.com"), Some("X (Twitter)"));
        // Only whole parts of the name count.
        assert_eq!(company("notfacebook.com"), None);
        assert_eq!(company("box.com"), None);
        assert_eq!(company("cdn.jsdelivr.net"), None);
        assert_eq!(company("facebook.com.example.org"), None);
    }
}
