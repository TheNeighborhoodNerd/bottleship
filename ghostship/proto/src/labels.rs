//! The container labels Ghostship passes on (C6 Task 9, Dozzle's labels): only these few, never
//! all of a container's labels (they can hold secrets). Each can be set as `ghostship.<key>` or
//! as Dozzle's `dev.dozzle.<key>`, so a Dozzle user's setup carries over; ours wins when both are
//! there.
//!
//! - `name`: the name shown instead of the container's own.
//! - `url`: a link to the app's web page (http or https only).
//! - `group`: a group of its own, for containers in no pod or compose project.
//! - `icon`: an icon name or picture address, as Dozzle takes it (passed on, not fetched).
//! - `keep`: `true` means stopped on purpose: no warning when it stops.
//! - `update`: `auto` lets Ghostship update it; `off` never does, whatever other label says so.

use std::collections::HashMap;

/// The label keys passed on, after the prefix.
pub const KEYS: [&str; 6] = ["name", "url", "group", "icon", "keep", "update"];
/// The prefixes read, ours first (it wins).
pub const PREFIXES: [&str; 2] = ["ghostship.", "dev.dozzle."];
/// The longest value passed on (longer ones are left out, not cut).
pub const MAX_VALUE: usize = 200;

/// The labels to pass on, as (key without prefix, value), in [`KEYS`] order.
pub fn picked(labels: &HashMap<String, String>) -> Vec<(String, String)> {
    KEYS.iter()
        .filter_map(|key| {
            PREFIXES.iter().find_map(|prefix| {
                let value = labels.get(&[*prefix, *key].concat())?.trim();
                let fits = !value.is_empty()
                    && value.chars().count() <= MAX_VALUE
                    && !value.chars().any(char::is_control);
                fits.then(|| ((*key).to_owned(), value.to_owned()))
            })
        })
        .collect()
}

/// A picked label's value.
pub fn get<'a>(picked: &'a [(String, String)], key: &str) -> Option<&'a str> {
    picked
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

/// `keep=true`: stopped on purpose.
pub fn kept(picked: &[(String, String)]) -> bool {
    get(picked, "keep").is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

/// The `url` label when it is a plain http or https address (nothing else is ever linked).
pub fn url(picked: &[(String, String)]) -> Option<&str> {
    let url = get(picked, "url")?;
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let ok = !host.is_empty()
        && !host.contains('@')
        && !url
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\\'));
    ok.then_some(url)
}

/// What the labels say about updating: `Some(true)` for `update=auto`, `Some(false)` for
/// `update=off`, `None` when they say nothing.
pub fn update(labels: &HashMap<String, String>) -> Option<bool> {
    let picked = picked(labels);
    match get(&picked, "update")?.to_ascii_lowercase().as_str() {
        "auto" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn labels(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn only_known_keys_pass_and_ours_wins() {
        let long = "i".repeat(MAX_VALUE + 1);
        let picked = picked(&labels(&[
            ("dev.dozzle.name", "Shop"),
            ("ghostship.name", "The shop"),
            ("dev.dozzle.group", "web"),
            ("dev.dozzle.secret", "x"),
            ("com.example.password", "hunter2"),
            ("dev.dozzle.icon", long.as_str()),
        ]));
        assert_eq!(
            picked,
            vec![
                ("name".to_owned(), "The shop".to_owned()),
                ("group".to_owned(), "web".to_owned()),
            ]
        );
    }

    #[test]
    fn keep_url_and_update_read_plainly() {
        let picked = picked(&labels(&[
            ("dev.dozzle.keep", "TRUE"),
            ("dev.dozzle.url", "https://shop.example.com/admin"),
        ]));
        assert!(kept(&picked));
        assert_eq!(url(&picked), Some("https://shop.example.com/admin"));
        for bad in [
            "javascript:alert(1)",
            "https://",
            "https://user@evil.example",
            "ftp://x",
            "https://a b",
        ] {
            let picked = super::picked(&labels(&[("dev.dozzle.url", bad)]));
            assert_eq!(url(&picked), None, "{bad}");
        }
        assert_eq!(
            update(&labels(&[("dev.dozzle.update", "auto")])),
            Some(true)
        );
        assert_eq!(
            update(&labels(&[
                ("dev.dozzle.update", "auto"),
                ("ghostship.update", "off")
            ])),
            Some(false)
        );
        assert_eq!(update(&labels(&[])), None);
    }
}
