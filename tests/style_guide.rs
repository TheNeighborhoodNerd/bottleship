//! The Default theme's style guide carries the theme's own files, so its tables and examples
//! cannot say something the theme does not. Rebuild it with `python3 scripts/style-guide.py`.

const GUIDE: &str = include_str!("../themes/STYLE-GUIDE-default.html");

#[test]
fn the_style_guide_carries_the_default_theme_as_it_is() {
    for (name, file) in [
        ("theme.json", include_str!("../themes/standard/theme.json")),
        ("colour.css", include_str!("../themes/standard/colour.css")),
        ("light.css", include_str!("../themes/standard/light.css")),
    ] {
        assert!(
            GUIDE.contains(file.trim_end()),
            "themes/STYLE-GUIDE-default.html is behind themes/standard/{name}. Run: python3 scripts/style-guide.py"
        );
    }
}

/// Default has no indigo (2026-12-23: no blue-purple pastel): not by name, not by value. A tile or
/// tag stored as indigo is drawn blue.
#[test]
fn default_has_no_indigo() {
    let colour = include_str!("../themes/standard/colour.css");
    let one_colour = include_str!("../themes/standard/one-colour.css");
    for (name, file) in [
        ("theme.json", include_str!("../themes/standard/theme.json")),
        ("colour.css", colour),
        ("light.css", include_str!("../themes/standard/light.css")),
        ("look.css", include_str!("../themes/standard/look.css")),
        ("one-colour.css", one_colour),
    ] {
        let file = file.to_ascii_lowercase();
        for banned in [
            "lit-indigo",
            "ink-indigo",
            "var(--app-indigo",
            "#868bff",
            "#b4b7ff",
            "#5b5fd6",
        ] {
            assert!(
                !file.contains(banned),
                "themes/standard/{name} has {banned}: Default has no indigo"
            );
        }
    }
    for drawn_blue in [colour, one_colour] {
        assert!(drawn_blue.contains("--app-indigo: var(--app-blue)"));
    }
}

/// A dark logo has two copies, one over the other, and `--on-dark` says which shows (`.two-tone`
/// in bottleship.css). A theme rule that sets how see-through a tile's pictures are would show
/// both, so it leaves them out (#674).
#[test]
fn a_tile_rule_leaves_the_two_copies_of_a_dark_logo_alone() {
    for (name, sheet) in [
        ("colour.css", include_str!("../themes/standard/colour.css")),
        ("light.css", include_str!("../themes/standard/light.css")),
        ("look.css", include_str!("../themes/standard/look.css")),
        (
            "one-colour.css",
            include_str!("../themes/standard/one-colour.css"),
        ),
    ] {
        for rule in sheet.split('}') {
            let Some((selector, body)) = rule.rsplit_once('{') else {
                continue;
            };
            let every_picture = selector
                .split(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))
                .any(|word| word == "img");
            if every_picture && selector.contains("tile") && body.contains("opacity") {
                assert!(
                    selector.contains("img:not(:where(.two-tone > img))"),
                    "themes/standard/{name} would show both copies of a dark logo: {}",
                    selector.trim()
                );
            }
        }
    }
}
