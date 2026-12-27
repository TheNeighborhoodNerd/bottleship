//! Screenshots of the built-in themes for the Look page (#469). Each is a
//! real picture of a dashboard with invented apps and data in that theme
//! (and colour set, light or dark), taken by `scripts/theme-previews.sh`
//! and kept in `themes/<key>/previews/`. The list itself is written by that script
//! (`previews_list.rs`); run it again after changing a theme.

/// One screenshot.
#[derive(Debug)]
pub struct Preview {
    /// The theme's key.
    pub theme: &'static str,
    /// `light`, `dark`, a colour set's key, or a set's key and `-dark`.
    pub name: &'static str,
    pub bytes: &'static [u8],
}

/// Every built-in preview, written by `scripts/theme-previews.sh`.
pub const ALL: &[Preview] = include!("previews_list.rs");

/// Most bytes one preview and all of them may take (#469: up to 48 KB each,
/// under 3 MB in all).
pub const MAX_ONE: usize = 48 * 1024;
pub const MAX_ALL: usize = 3 * 1024 * 1024;

/// The preview `name` of theme `theme`.
pub fn find(theme: &str, name: &str) -> Option<&'static Preview> {
    ALL.iter()
        .find(|preview| preview.theme == theme && preview.name == name)
}

/// Where the browser fetches it.
pub fn address(preview: &Preview) -> String {
    [
        "/static/previews/",
        preview.theme,
        "/",
        preview.name,
        ".webp",
    ]
    .concat()
}

/// The names a theme needs pictures for: one per colour set (two for a
/// set with a dark side), or `light` (and `dark`) for a theme without sets.
pub fn wanted(theme: &crate::theme::manifest::Manifest) -> Vec<String> {
    let sets = crate::theme::scene::sets(&theme.key);
    if sets.is_empty() {
        let mut names = vec!["light".to_string()];
        if theme.dark.is_some() {
            names.push("dark".to_string());
        }
        return names;
    }
    sets.iter()
        .flat_map(|set| {
            let mut names = vec![set.key.clone()];
            if set.dark.is_some() {
                names.push([set.key.as_str(), "-dark"].concat());
            }
            names
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The check CI runs (#469): every built-in theme and colour set has its
    /// picture, each is a WebP, and they keep to the size budget.
    #[test]
    fn every_built_in_theme_and_set_has_a_small_webp_preview() {
        let mut missing = Vec::new();
        for theme in crate::theme::builtin::all() {
            for name in wanted(theme) {
                if find(&theme.key, &name).is_none() {
                    missing.push(format!("{}/{name}", theme.key));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "run scripts/theme-previews.sh; no picture for: {}",
            missing.join(", ")
        );
        let mut total = 0;
        for preview in ALL {
            assert!(
                preview.bytes.starts_with(b"RIFF") && preview.bytes.get(8..12) == Some(b"WEBP"),
                "{}/{}",
                preview.theme,
                preview.name
            );
            assert!(
                preview.bytes.len() <= MAX_ONE,
                "{}/{}",
                preview.theme,
                preview.name
            );
            total += preview.bytes.len();
        }
        assert!(total <= MAX_ALL, "{total} bytes");
    }

    #[test]
    fn only_listed_names_are_found() {
        assert!(find("standard", "../theme").is_none());
        assert!(find("nothing", "light").is_none());
    }
}
