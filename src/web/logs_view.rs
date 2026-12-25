//! How the Logs screen shows its lines, as this browser last left it: one small cookie of
//! letters and digits (`t1w1f1l0h1c0r0z1k1`), so no one has to be signed in to a setting for it.
//! Unknown letters and values are ignored; anything missing is the default.

use crate::auth::Exposure;

/// The choices that are about looking, not about which lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogsView {
    pub times: bool,
    pub wrap: bool,
    pub fold: bool,
    /// Say which stream a line came from.
    pub labels: bool,
    /// Colour the error lines.
    pub highlight: bool,
    pub compact: bool,
    /// Lines as written, not readable.
    pub raw: bool,
    /// 0 small, 1 normal, 2 large.
    pub size: u8,
    /// Single-letter keys (D, C, I) on.
    pub keys: bool,
}

impl Default for LogsView {
    fn default() -> Self {
        Self {
            times: true,
            wrap: true,
            fold: true,
            labels: false,
            highlight: true,
            compact: false,
            raw: false,
            size: 1,
            keys: true,
        }
    }
}

impl LogsView {
    /// Read from a cookie's text; a bad part keeps its default.
    pub fn from_cookie(text: &str) -> Self {
        let mut view = Self::default();
        let mut chars = text.chars();
        while let (Some(letter), Some(digit)) = (chars.next(), chars.next()) {
            let on = digit == '1';
            match letter {
                't' => view.times = on,
                'w' => view.wrap = on,
                'f' => view.fold = on,
                'l' => view.labels = on,
                'h' => view.highlight = on,
                'c' => view.compact = on,
                'r' => view.raw = on,
                'k' => view.keys = on,
                'z' => {
                    if let Some(size) = digit.to_digit(10).filter(|size| *size <= 2) {
                        view.size = u8::try_from(size).unwrap_or(1);
                    }
                }
                _ => {}
            }
        }
        view
    }

    /// The cookie's text.
    pub fn to_cookie(self) -> String {
        let flag = |on: bool| if on { '1' } else { '0' };
        format!(
            "t{}w{}f{}l{}h{}c{}r{}z{}k{}",
            flag(self.times),
            flag(self.wrap),
            flag(self.fold),
            flag(self.labels),
            flag(self.highlight),
            flag(self.compact),
            flag(self.raw),
            self.size.min(2),
            flag(self.keys),
        )
    }
}

/// The cookie's name; online it starts with `__Host-` like the others.
pub fn cookie_name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::HomeNetworkOnly => "bs_lrview",
        Exposure::Online => "__Host-bs_lrview",
    }
}

/// The `Set-Cookie` text keeping `view` for a year in this browser. Scripts can't read it.
pub fn cookie(exposure: Exposure, view: LogsView) -> String {
    let secure = match exposure {
        Exposure::HomeNetworkOnly => "",
        Exposure::Online => "; Secure",
    };
    format!(
        "{}={}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax{secure}",
        cookie_name(exposure),
        view.to_cookie()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_survives_the_cookie_and_bad_parts_keep_their_defaults() {
        let view = LogsView {
            times: false,
            wrap: false,
            fold: true,
            labels: true,
            highlight: false,
            compact: true,
            raw: true,
            size: 2,
            keys: false,
        };
        assert_eq!(LogsView::from_cookie(&view.to_cookie()), view);
        assert_eq!(LogsView::from_cookie(""), LogsView::default());
        assert_eq!(LogsView::from_cookie("z9q1t"), LogsView::default());
        // Only the parts named change.
        let part = LogsView::from_cookie("t0");
        assert!(!part.times && part.wrap && part.fold && part.keys);
    }

    #[test]
    fn the_cookie_is_plain_and_online_secure() {
        let home = cookie(Exposure::HomeNetworkOnly, LogsView::default());
        assert!(home.starts_with("bs_lrview=t1w1f1l0h1c0r0z1k1;") && !home.contains("Secure"));
        let online = cookie(Exposure::Online, LogsView::default());
        assert!(online.starts_with("__Host-bs_lrview=") && online.contains("; Secure"));
    }
}
