//! The coloured letter squares for apps with no picture of their own (#323).
//!
//! 2026-11-26: Default should look like the website's picture, "with
//! different colored buttons", and the other themes, plain and fun, need
//! colours too. Before this, the colour was a hash of the name, so Jellyfin,
//! Home Assistant and Audiobookshelf all came out orange, and only Default
//! drew squares at all.
//!
//! Well-known apps get a fixed hue (the website picture's for the six it
//! shows); anything else gets one from a hash of its name, so it stays the
//! same from page to page. Each hue is a pair of CSS custom properties in
//! `static/bottleship.css`, `--app-<hue>` for the square and
//! `--app-<hue>-ink` for the letter, so any theme can restyle them; a test
//! checks the stylesheet matches this table and every pair (here and in any
//! theme that changes one) reads at 4.5:1 or more.
//!
//! Decided by Claude, 2026-11-26: the letter is white or near-black, which
//! ever reads better on its square. The picture's bright orange, sky and
//! amber with white letters were under 3:1 (dev-box's note of 2026-11-25);
//! with dark letters they keep the picture's colours and read at 6:1 or more.

/// One colour a square can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hue {
    /// Its name, used in the class (`tint-<key>`) and the custom properties.
    pub key: &'static str,
    /// The square, `#rrggbb`.
    pub square: &'static str,
    /// The letter on it, `#rrggbb`.
    pub letter: &'static str,
}

const WHITE: &str = "#ffffff";
const INK: &str = "#14110f";

/// Every hue, in the order the hash picks from.
pub const HUES: [Hue; 12] = [
    Hue {
        key: "violet",
        square: "#7c4dff",
        letter: WHITE,
    },
    Hue {
        key: "sky",
        square: "#1ea0e0",
        letter: INK,
    },
    Hue {
        key: "orange",
        square: "#f2851f",
        letter: INK,
    },
    Hue {
        key: "pink",
        square: "#cf2d66",
        letter: WHITE,
    },
    Hue {
        key: "amber",
        square: "#e0a030",
        letter: INK,
    },
    Hue {
        key: "green",
        square: "#24803c",
        letter: WHITE,
    },
    Hue {
        key: "blue",
        square: "#2f6fe0",
        letter: WHITE,
    },
    Hue {
        key: "red",
        square: "#cc3333",
        letter: WHITE,
    },
    Hue {
        key: "teal",
        square: "#14a39a",
        letter: INK,
    },
    Hue {
        key: "indigo",
        square: "#5b5fd6",
        letter: WHITE,
    },
    Hue {
        key: "lime",
        square: "#7cb342",
        letter: INK,
    },
    Hue {
        key: "slate",
        square: "#5f6b7a",
        letter: WHITE,
    },
];

/// Well-known apps and their hue, by name with everything but letters and
/// digits taken out, in lower case. A name matches the longest entry it
/// starts with, so "Jellyfin 4K" is Jellyfin and "Jellyseerr" is not.
const KNOWN: &[(&str, &str)] = &[
    // The six in the website's picture (as chosen).
    ("jellyfin", "violet"),
    ("homeassistant", "sky"),
    ("immich", "orange"),
    ("nextcloud", "pink"),
    ("audiobookshelf", "amber"),
    ("forgejo", "green"),
    // Others Bottleship knows or people often run, near their own colours.
    ("actual", "violet"),
    ("adguard", "green"),
    ("bazarr", "amber"),
    ("bookstack", "blue"),
    ("calibre", "amber"),
    ("changedetection", "amber"),
    ("codeserver", "blue"),
    ("dozzle", "teal"),
    ("emby", "green"),
    ("firefly", "red"),
    ("freshrss", "sky"),
    ("frigate", "sky"),
    ("gitea", "green"),
    ("gitlab", "orange"),
    ("grafana", "orange"),
    ("homarr", "red"),
    ("homepage", "slate"),
    ("jellyseerr", "indigo"),
    ("kavita", "indigo"),
    ("komga", "teal"),
    ("lidarr", "lime"),
    ("mastodon", "indigo"),
    ("mealie", "orange"),
    ("navidrome", "teal"),
    ("nginxproxymanager", "red"),
    ("nzbget", "lime"),
    ("ombi", "amber"),
    ("overseerr", "indigo"),
    ("paperless", "green"),
    ("photoprism", "violet"),
    ("pihole", "red"),
    ("plex", "amber"),
    ("portainer", "teal"),
    ("prometheus", "red"),
    ("prowlarr", "red"),
    ("qbittorrent", "blue"),
    ("radarr", "amber"),
    ("readarr", "red"),
    ("sabnzbd", "amber"),
    ("seerr", "indigo"),
    ("sonarr", "blue"),
    ("stirlingpdf", "red"),
    ("syncthing", "sky"),
    ("tandoor", "lime"),
    ("tautulli", "amber"),
    ("transmission", "red"),
    ("unifi", "sky"),
    ("uptimekuma", "lime"),
    ("vaultwarden", "indigo"),
    ("wallabag", "teal"),
    ("wikijs", "blue"),
];

/// Contrast a square needs against the page around it (a shape, not words).
pub const SQUARE_ON_GROUND: f64 = 3.0;

/// `hue` as it shows on Default's light grey (#478; 2026-12-05: light
/// grey, and every app colour checked against it): the square, darkened
/// toward black in 4% steps (as an accent gets its readable shade, see
/// [`crate::theme::look::nearest_readable`]) until it stands out at 3:1 on
/// every one of `grounds`, and a letter that reads on it at 4.5:1 (its own,
/// or else the other of white and near-black). A hue that already stands out
/// comes back as it is.
pub fn on_light(hue: &Hue, grounds: &[&str]) -> (String, &'static str) {
    let ratio = |a: &str, b: &str| crate::theme::contrast::contrast(a, b).unwrap_or(1.0);
    for step in 0..=25 {
        let square = crate::theme::look::mix(hue.square, (0, 0, 0), step * 4);
        if grounds
            .iter()
            .any(|ground| ratio(&square, ground) < SQUARE_ON_GROUND)
        {
            continue;
        }
        let other = if hue.letter == WHITE { INK } else { WHITE };
        for letter in [hue.letter, other] {
            if ratio(&square, letter) >= 4.5 {
                return (square, letter);
            }
        }
    }
    (hue.square.to_owned(), hue.letter)
}

/// A name as [`KNOWN`] spells it.
fn plain_name(label: &str) -> String {
    label
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn hue(key: &str) -> Option<&'static Hue> {
    HUES.iter().find(|hue| hue.key == key)
}

/// The hue for an app called `label`.
pub fn hue_for(label: &str) -> &'static Hue {
    let name = plain_name(label);
    let known = KNOWN
        .iter()
        .filter(|(start, _)| name.starts_with(start))
        .max_by_key(|(start, _)| start.len())
        .and_then(|(_, key)| hue(key));
    known.unwrap_or_else(|| {
        let at = label
            .bytes()
            .fold(0_usize, |sum, byte| sum * 31 % 997 + usize::from(byte))
            % HUES.len();
        &HUES[at]
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::theme::contrast::contrast;

    #[test]
    fn the_apps_in_the_website_picture_get_its_colours() {
        for (label, key) in [
            ("Jellyfin", "violet"),
            ("Home Assistant", "sky"),
            ("Immich", "orange"),
            ("Nextcloud", "pink"),
            ("Audiobookshelf", "amber"),
            ("Forgejo", "green"),
        ] {
            assert_eq!(hue_for(label).key, key, "{label}");
        }
    }

    #[test]
    fn a_name_matches_the_longest_known_start_and_ignores_case_and_marks() {
        assert_eq!(hue_for("jellyfin (4K)").key, "violet");
        assert_eq!(hue_for("Jellyseerr").key, "indigo");
        assert_eq!(hue_for("Pi-hole").key, "red");
        assert_eq!(hue_for("Uptime Kuma").key, "lime");
        assert_eq!(hue_for("Paperless-ngx").key, "green");
    }

    #[test]
    fn an_unknown_app_gets_a_steady_colour_from_its_name() {
        let first = hue_for("Basement printer");
        assert_eq!(first, hue_for("Basement printer"));
        assert!(HUES.contains(first));
    }

    #[test]
    fn every_known_app_names_a_real_hue() {
        for (name, key) in KNOWN {
            assert!(hue(key).is_some(), "{name} names {key}");
            assert_eq!(&plain_name(name), name, "{name} is not written plainly");
        }
    }

    #[test]
    fn every_letter_reads_on_its_square() {
        for hue in HUES {
            let ratio = contrast(hue.square, hue.letter).unwrap();
            assert!(ratio >= 4.5, "{}: {ratio:.2}", hue.key);
        }
    }

    /// `--app-<hue>` and `--app-<hue>-ink` declared in `css`, by hue.
    fn declared(css: &str) -> Vec<(String, String, bool)> {
        css.split("--app-")
            .skip(1)
            .filter_map(|part| {
                let (name, rest) = part.split_once(':')?;
                let value = rest.split([';', '}']).next()?.trim();
                if !value.starts_with('#') || name.contains(|c: char| c.is_whitespace()) {
                    return None;
                }
                let (key, ink) = match name.strip_suffix("-ink") {
                    Some(key) => (key, true),
                    None => (name, false),
                };
                Some((key.to_owned(), value.to_owned(), ink))
            })
            .collect()
    }

    #[test]
    fn the_stylesheet_has_exactly_these_colours() {
        let css = include_str!("../../static/bottleship.css");
        let found = declared(css);
        for hue in HUES {
            assert!(
                found.contains(&(hue.key.to_owned(), hue.square.to_owned(), false)),
                "--app-{}: {} is missing",
                hue.key,
                hue.square
            );
            assert!(
                found.contains(&(hue.key.to_owned(), hue.letter.to_owned(), true)),
                "--app-{}-ink: {} is missing",
                hue.key,
                hue.letter
            );
            assert!(
                css.contains(&format!(".tint-{}", hue.key)),
                ".tint-{} is missing",
                hue.key
            );
        }
    }

    /// #478: on Default's light grey every square stands out at 3:1 on the
    /// page and on boxes, and its letter still reads at 4.5:1.
    #[test]
    fn every_square_stands_out_on_defaults_light_grey() {
        let light = &crate::theme::builtin::standard().light;
        let grounds = [light.background.as_str(), light.surface.as_str()];
        let mut darkened = 0;
        for hue in &HUES {
            let (square, letter) = on_light(hue, &grounds);
            for ground in grounds {
                let ratio = contrast(&square, ground).unwrap();
                assert!(
                    ratio >= SQUARE_ON_GROUND,
                    "{} {square} on {ground}: {ratio:.2}",
                    hue.key
                );
            }
            let ratio = contrast(&square, letter).unwrap();
            assert!(ratio >= 4.5, "{} letter: {ratio:.2}", hue.key);
            if square != hue.square {
                darkened += 1;
            }
        }
        // The pale ones (sky, orange, amber, teal, lime) get darker; the rest stay.
        assert!(darkened >= 5, "{darkened}");
    }

    /// A theme may restyle a square or its letter; whatever pair it ends up
    /// with must still read.
    #[test]
    fn every_theme_that_restyles_a_square_keeps_its_letter_readable() {
        let mut themes: Vec<(&str, &str)> =
            vec![("standard", include_str!("../../themes/standard/look.css"))];
        themes.extend(
            crate::theme::scene::all()
                .iter()
                .flat_map(|scene| scene.sheets().map(move |css| (scene.theme, css))),
        );
        let mut checked = 0;
        for (theme, css) in themes {
            let found = declared(css);
            for hue in HUES {
                let square = found
                    .iter()
                    .find(|(key, _, ink)| key == hue.key && !ink)
                    .map_or(hue.square, |(_, value, _)| value.as_str());
                let letter = found
                    .iter()
                    .find(|(key, _, ink)| key == hue.key && *ink)
                    .map_or(hue.letter, |(_, value, _)| value.as_str());
                let ratio = contrast(square, letter).unwrap();
                assert!(ratio >= 4.5, "{theme} {}: {ratio:.2}", hue.key);
                checked += 1;
            }
        }
        assert!(checked > 0);
    }
}
