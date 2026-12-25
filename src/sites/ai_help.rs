//! Help for making a page with AI (#464, 2026-12-03). Bottleship never
//! calls an AI itself: the admin uses whichever they like, a local model
//! included. One set of rules ([`RULES`], `ai_rules.md`), published three
//! ways: the guide `docs/AI-PAGES.md` (which a test keeps word for word the
//! same), the prompts the editor's "Make this with AI" and "Fix this with
//! AI" show, and `AGENTS.md` in a downloaded page zip, so a coding agent
//! editing the folder follows them by itself.
//!
//! The prompts are in English, like the rules: the last rule asks the AI to
//! write the page in the owner's own language.

use super::outside::{Kind, OutsideSite};

/// The rules, as `AGENTS.md` and in every prompt.
pub const RULES: &str = include_str!("ai_rules.md");

/// What the rules are served as when downloaded by themselves.
pub const RULES_TYPE: &str = "text/markdown; charset=utf-8";

/// The download header for the rules by themselves.
pub fn rules_disposition() -> String {
    format!("attachment; filename=\"{RULES_FILE}\"")
}

/// The name the rules have in a downloaded zip.
pub const RULES_FILE: &str = "AGENTS.md";

/// How [`RULES`] starts: an `AGENTS.md` that starts so is ours, and is left
/// out when the zip is uploaded again.
const RULES_HEADING: &str = "# Rules for this Bottleship page";

/// Whether `bytes`, a file at the top of an upload named [`RULES_FILE`], is
/// a copy of the rules (of this version of Bottleship or another).
pub fn is_rules_copy(bytes: &[u8]) -> bool {
    bytes.starts_with(RULES_HEADING.as_bytes())
}

/// What "Make this with AI" knows about the page.
pub struct MakeDetails<'a> {
    pub title: &'a str,
    /// What the page is for, as its description says; may be empty.
    pub description: &'a str,
    /// The page's address, like `/p/menu`.
    pub address: &'a str,
    /// `/theme.css` as it is now.
    pub theme_css: &'a str,
}

/// The "Make this with AI" prompt.
pub fn make_prompt(details: &MakeDetails<'_>) -> String {
    let mut prompt = format!(
        "Make a web page for my website. It runs on Bottleship, and the page will be at {address}.\n\n\
         The page is called \"{title}\".\n",
        address = details.address,
        title = details.title.trim(),
    );
    match details.description.trim() {
        "" => prompt
            .push_str("Ask me what the page is for and what it should say before you start.\n"),
        what => prompt.push_str(&format!("What it is for: {what}\n")),
    }
    prompt.push_str(
        "\nThe site's look, as /theme.css gives it right now (link /theme.css rather than copying \
         these values, so the page follows when the look changes):\n\n```css\n",
    );
    prompt.push_str(details.theme_css.trim());
    prompt.push_str("\n```\n\nFollow these rules exactly.\n\n");
    prompt.push_str(RULES);
    prompt
}

/// The "Fix this with AI" prompt, naming what Bottleship blocked.
pub fn fix_prompt<'a>(blocked: impl IntoIterator<Item = &'a OutsideSite>) -> String {
    let mut prompt = String::from(
        "My web page runs on Bottleship, which blocks every file a page loads from another \
         website. My page loads these, so it looks or works wrong:\n\n",
    );
    for site in blocked {
        let kinds: Vec<&str> = site.kinds.iter().map(|kind| kind_word(*kind)).collect();
        prompt.push_str(&format!("- {} ({})\n", site.host, kinds.join(", ")));
    }
    prompt.push_str(
        "\nChange the page so it needs none of them, and keep everything else as it is: put the \
         CSS, JavaScript and fonts in the page or in files beside it, use the system's fonts, or \
         leave out what isn't needed. Give me back the whole page (or the folder's changed files). \
         Follow these rules exactly.\n\n",
    );
    prompt.push_str(RULES);
    prompt
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Font => "fonts",
        Kind::Style => "styles",
        Kind::Script => "scripts",
        Kind::Picture => "pictures",
        Kind::Media => "video or sound",
        Kind::Frame => "an embedded page",
        Kind::Other => "other files",
    }
}

/// The `Content-Disposition` of version `number` of the page `slug` as a
/// zip. A slug is letters, digits and dashes only, so it is safe in the
/// header as it is.
pub fn download_disposition(slug: &str, number: i64) -> String {
    format!("attachment; filename=\"{slug}-version-{number}.zip\"")
}

/// A version's files with the rules added at the top as [`RULES_FILE`]
/// (replacing one there already).
pub fn with_rules(mut files: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    files.retain(|(path, _)| path != RULES_FILE);
    files.push((RULES_FILE.to_string(), RULES.as_bytes().to_vec()));
    files
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_guide_holds_the_rules_word_for_word() {
        let guide = include_str!("../../docs/AI-PAGES.md");
        assert!(
            guide.contains(RULES),
            "docs/AI-PAGES.md must quote src/sites/ai_rules.md exactly"
        );
        assert!(RULES.starts_with(RULES_HEADING));
        assert!(is_rules_copy(RULES.as_bytes()));
        assert!(!is_rules_copy(b"# My own notes"));
    }

    #[test]
    fn the_prompts_carry_the_details_and_the_rules() {
        let made = make_prompt(&MakeDetails {
            title: " Menu ",
            description: "",
            address: "/p/menu",
            theme_css: ":root { --text: #111111; }\n",
        });
        assert!(made.contains("called \"Menu\""));
        assert!(made.contains("at /p/menu."));
        assert!(made.contains("Ask me what the page is for"));
        assert!(made.contains("--text: #111111;"));
        assert!(made.ends_with(RULES));

        let fixed = fix_prompt(&vec![OutsideSite {
            host: "cdn.example.net".to_string(),
            kinds: vec![Kind::Style, Kind::Font],
        }]);
        assert!(
            fixed.contains("- cdn.example.net (styles, fonts)\n"),
            "{fixed}"
        );
        assert!(fixed.ends_with(RULES));
    }

    #[test]
    fn a_download_has_one_copy_of_the_rules() {
        let files = with_rules(vec![
            ("index.html".to_string(), b"<h1>Hi</h1>".to_vec()),
            (RULES_FILE.to_string(), b"old".to_vec()),
        ]);
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].1, RULES.as_bytes());
    }
}
