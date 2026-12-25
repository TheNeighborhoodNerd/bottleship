//! Help for making a look with AI (0.0.5), like the page rules in
//! `sites/ai_help.rs`: Bottleship never calls an AI itself, the admin copies
//! a text into whichever they use. The rules are quoted word for word in
//! `docs/THEMES.md`, which a test checks.

/// What a `theme.json` must be.
pub const THEME_RULES: &str = include_str!("ai_theme.md");
/// What custom CSS must and must not do.
pub const CSS_RULES: &str = include_str!("ai_css.md");

/// "Make a theme with AI".
#[must_use]
pub fn theme_prompt() -> String {
    format!(
        "Make a theme for my website, which runs on Bottleship. Ask me first what mood or colours \
         I like, unless I already said so.\n\nFollow these rules exactly.\n\n{THEME_RULES}"
    )
}

/// "Make custom CSS with AI". `theme_css` is the site's look right now.
#[must_use]
pub fn css_prompt(theme_css: &str) -> String {
    format!(
        "Write custom CSS for my website, which runs on Bottleship. Ask me first what I want to \
         change, unless I already said so.\n\nThe site's look right now, for reference only (don't \
         copy these values, use their names):\n\n```css\n{}\n```\n\nFollow these rules \
         exactly.\n\n{CSS_RULES}",
        theme_css.trim()
    )
}

/// The JSON object in an AI's answer, without the words or the ``` around it.
#[must_use]
pub fn json_in(answer: &str) -> &str {
    match (answer.find('{'), answer.rfind('}')) {
        (Some(first), Some(last)) if first < last => &answer[first..=last],
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::theme::contrast::{self, WORDS_AA};
    use crate::theme::manifest::{FontChoice, Manifest};

    #[test]
    fn the_guide_holds_both_rules_word_for_word() {
        let guide = include_str!("../../docs/THEMES.md");
        assert!(guide.contains(THEME_RULES), "ai_theme.md");
        assert!(guide.contains(CSS_RULES), "ai_css.md");
    }

    #[test]
    fn the_example_in_the_theme_rules_is_a_theme_bottleship_takes() {
        let example = THEME_RULES.split("```").nth(1).unwrap();
        let theme = Manifest::parse(json_in(example).as_bytes()).unwrap();
        for palette in [&theme.light, theme.dark.as_ref().unwrap()] {
            assert!(contrast::check(palette, WORDS_AA).is_empty());
            for (name, _) in palette.entries() {
                assert!(THEME_RULES.contains(&format!("`{name}`")), "{name}");
                assert!(CSS_RULES.contains(&format!("`--{name}`")), "{name}");
            }
        }
        for font in FontChoice::ALL
            .iter()
            .filter(|font| **font != FontChoice::Own)
        {
            assert!(THEME_RULES.contains(&format!("`{}`", font.key())));
        }
    }

    #[test]
    fn every_part_named_in_the_css_rules_exists() {
        let css = include_str!("../../static/bottleship.css");
        let parts: Vec<&str> = CSS_RULES
            .split('`')
            .filter(|word| word.starts_with('.') && !word.contains(' '))
            .collect();
        assert!(parts.len() > 8);
        for part in parts {
            assert!(css.contains(&format!("{part} ")), "{part}");
        }
    }

    #[test]
    fn an_answer_is_read_with_or_without_words_around_it() {
        assert_eq!(
            json_in("Here you go:\n```json\n{\"a\": {}}\n```\nEnjoy!"),
            "{\"a\": {}}"
        );
        assert_eq!(json_in("no theme"), "");
        assert_eq!(json_in("} {"), "");
    }
}
