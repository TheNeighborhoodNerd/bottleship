//! "What's new in version …" after an update (#491).
//!
//! Each version's short notes live in `whats-new/<version>.md` and are built
//! into the program: nothing is fetched. A file has up to two parts, each a
//! Markdown list under its own heading:
//!
//! ```text
//! ## Everyone
//! - …
//! ## For admins
//! - …
//! ```
//!
//! Each account remembers the last version whose notes it saw (see
//! [`crate::auth::Auth::whats_new_for`]); this module only decides what to
//! show, from that version and the running one.

use std::sync::LazyLock;

use maud::{Markup, html};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use semver::Version;

/// Every version's notes, as written. Add a line here with each release
/// (the `the_running_version_has_notes` test fails without one).
const FILES: &[(&str, &str)] = &[
    ("0.0.7", include_str!("../whats-new/0.0.7.md")),
    ("0.0.6", include_str!("../whats-new/0.0.6.md")),
    ("0.0.5", include_str!("../whats-new/0.0.5.md")),
    ("0.0.4", include_str!("../whats-new/0.0.4.md")),
    ("0.0.3", include_str!("../whats-new/0.0.3.md")),
    ("0.0.2", include_str!("../whats-new/0.0.2.md")),
];

/// The most versions shown in one window; older ones are on the full page.
pub const MOST_IN_WINDOW: usize = 3;

/// One version's notes.
#[derive(Debug)]
pub struct Notes {
    pub version: Version,
    /// For everyone; `None` when the version has nothing for members.
    pub everyone: Option<Markup>,
    /// Only for admins and Co-Admins.
    pub admins: Option<Markup>,
}

impl Notes {
    /// Whether a person (an admin or not) has anything to read here.
    pub fn has_any_for(&self, is_admin: bool) -> bool {
        self.everyone.is_some() || (is_admin && self.admins.is_some())
    }
}

/// Every version's notes, newest first.
pub fn all() -> &'static [Notes] {
    static ALL: LazyLock<Vec<Notes>> = LazyLock::new(|| {
        let mut all: Vec<Notes> = FILES
            .iter()
            .filter_map(|(version, text)| parse(version, text))
            .collect();
        all.sort_by(|a, b| b.version.cmp(&a.version));
        all
    });
    &ALL
}

/// Every version's notes up to the running version, newest first: notes
/// written ahead for the next version wait for it.
pub fn up_to_running() -> impl Iterator<Item = &'static Notes> {
    let running = plain_version(crate::VERSION);
    all().iter().filter(move |note| {
        running
            .as_ref()
            .is_some_and(|running| note.version <= *running)
    })
}

/// A version as compared here: its number only, so `0.0.3-rc1` (a test
/// build) counts as 0.0.3 and shows 0.0.3's notes. `None` if unreadable.
pub fn plain_version(text: &str) -> Option<Version> {
    let mut version = Version::parse(text.trim()).ok()?;
    version.pre = semver::Prerelease::EMPTY;
    version.build = semver::BuildMetadata::EMPTY;
    Some(version)
}

/// What to show someone who last saw `seen`'s notes (`None`: none yet), on
/// version `running`: the newer notes up to the running version, newest
/// first, at most [`MOST_IN_WINDOW`], and only those with something for
/// them. Someone who has seen none yet gets the running version's notes
/// only. An unreadable stored version counts as 0.0.0; an unreadable running
/// version shows nothing.
pub fn to_show(seen: Option<&str>, running: &str, is_admin: bool) -> Vec<&'static Notes> {
    choose(all(), seen, running, is_admin)
}

fn choose<'a>(
    notes: &'a [Notes],
    seen: Option<&str>,
    running: &str,
    is_admin: bool,
) -> Vec<&'a Notes> {
    let Some(running) = plain_version(running) else {
        return Vec::new();
    };
    let newer_than = |note: &Notes| match seen {
        Some(seen) => note.version > plain_version(seen).unwrap_or(Version::new(0, 0, 0)),
        // Nothing seen yet: only this version's own notes.
        None => note.version == running,
    };
    notes
        .iter()
        .filter(|note| note.version <= running && newer_than(note) && note.has_any_for(is_admin))
        .take(MOST_IN_WINDOW)
        .collect()
}

/// Whether `running` is newer than what was stored, so "seen" may be moved
/// up to it. Never moves down (an older backup's image running for a
/// while doesn't bring old notes back later).
pub fn moves_up(stored: Option<&str>, running: &str) -> bool {
    let Some(running) = plain_version(running) else {
        return false;
    };
    stored
        .and_then(plain_version)
        .is_none_or(|stored| running > stored)
}

/// Reads one file: its "Everyone" and "For admins" parts. `None` if the
/// version can't be read.
fn parse(version: &str, text: &str) -> Option<Notes> {
    let version = plain_version(version)?;
    let mut everyone = String::new();
    let mut admins = String::new();
    let mut into: Option<&mut String> = None;
    for line in text.lines() {
        match line.trim().strip_prefix("## ").map(str::trim) {
            Some("Everyone") => into = Some(&mut everyone),
            Some("For admins") => into = Some(&mut admins),
            Some(_) => into = None,
            None => {
                if let Some(part) = into.as_deref_mut() {
                    part.push_str(line);
                    part.push('\n');
                }
            }
        }
    }
    let drawn = |part: &str| (!part.trim().is_empty()).then(|| render(part));
    Some(Notes {
        version,
        everyone: drawn(&everyone),
        admins: drawn(&admins),
    })
}

/// A small Markdown subset (paragraphs, lists, bold, italics, code, links
/// to this site or the web) as HTML. Any HTML in the text is shown as
/// words, never used.
pub fn render(markdown: &str) -> Markup {
    let mut out = String::new();
    for event in Parser::new_ext(markdown, Options::empty()) {
        match event {
            Event::Start(Tag::Paragraph) => out.push_str("<p>"),
            Event::End(TagEnd::Paragraph) => out.push_str("</p>"),
            Event::Start(Tag::List(None)) => out.push_str("<ul>"),
            Event::End(TagEnd::List(false)) => out.push_str("</ul>"),
            Event::Start(Tag::List(Some(_))) => out.push_str("<ol>"),
            Event::End(TagEnd::List(true)) => out.push_str("</ol>"),
            Event::Start(Tag::Item) => out.push_str("<li>"),
            Event::End(TagEnd::Item) => out.push_str("</li>"),
            Event::Start(Tag::Strong) => out.push_str("<strong>"),
            Event::End(TagEnd::Strong) => out.push_str("</strong>"),
            Event::Start(Tag::Emphasis) => out.push_str("<em>"),
            Event::End(TagEnd::Emphasis) => out.push_str("</em>"),
            Event::Start(Tag::Link { dest_url, .. }) => {
                let safe = dest_url.starts_with("https://")
                    || (dest_url.starts_with('/') && !dest_url.starts_with("//"));
                let href = if safe { dest_url.as_ref() } else { "#" };
                out.push_str(&html! { a href=(href) {} }.into_string().replace("</a>", ""));
            }
            Event::End(TagEnd::Link) => out.push_str("</a>"),
            Event::Code(code) => out.push_str(&html! { code { (code) } }.into_string()),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                out.push_str(&html! { (text) }.into_string());
            }
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    maud::PreEscaped(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn notes(version: &str, everyone: bool, admins: bool) -> Notes {
        Notes {
            version: Version::parse(version).unwrap(),
            everyone: everyone.then(|| html! { "e" }),
            admins: admins.then(|| html! { "a" }),
        }
    }

    fn versions(shown: &[&Notes]) -> Vec<String> {
        shown.iter().map(|note| note.version.to_string()).collect()
    }

    /// Newest first, as [`all`] gives them.
    fn sample() -> Vec<Notes> {
        vec![
            notes("0.0.6", true, true),
            notes("0.0.5", false, true),
            notes("0.0.4", true, false),
            notes("0.0.3", true, true),
            notes("0.0.2", true, true),
        ]
    }

    #[test]
    fn parses_both_parts() {
        let parsed = parse(
            "1.2.3",
            "## Everyone\n- one\n- two\n\n## For admins\n- three\n",
        )
        .unwrap();
        let everyone = parsed.everyone.unwrap().into_string();
        assert!(everyone.contains("<li>one</li>"), "{everyone}");
        assert!(parsed.admins.unwrap().into_string().contains("three"));
        let only_admins = parse("1.2.3", "## For admins\n- three\n").unwrap();
        assert!(only_admins.everyone.is_none());
        assert!(parse("not a version", "## Everyone\n- x\n").is_none());
    }

    #[test]
    fn raw_html_is_only_words() {
        let drawn = render("- <script>x</script> and <b>bold</b>\n").into_string();
        assert!(!drawn.contains("<script"), "{drawn}");
        assert!(!drawn.contains("<b>"), "{drawn}");
        assert!(drawn.contains("&lt;script&gt;"), "{drawn}");
        let link =
            render("[x](javascript:alert(1)) [y](/whats-new) [z](https://a.example)").into_string();
        assert!(!link.contains("javascript"), "{link}");
        assert!(link.contains("href=\"/whats-new\""), "{link}");
        assert!(link.contains("href=\"https://a.example\""), "{link}");
    }

    #[test]
    fn the_running_version_has_notes() {
        let running = plain_version(crate::VERSION).unwrap();
        assert!(
            all().iter().any(|note| note.version == running),
            "write whats-new/{running}.md and list it in FILES"
        );
        for note in all() {
            assert!(note.everyone.is_some() || note.admins.is_some());
        }
    }

    #[test]
    fn the_page_never_lists_a_version_ahead_of_the_running_one() {
        let running = plain_version(crate::VERSION).unwrap();
        assert!(up_to_running().all(|note| note.version <= running));
        assert!(up_to_running().any(|note| note.version == running));
    }

    #[test]
    fn every_file_is_read_and_newest_comes_first() {
        assert_eq!(all().len(), FILES.len());
        assert!(
            all()
                .windows(2)
                .all(|pair| pair[0].version > pair[1].version)
        );
    }

    #[test]
    fn an_upgraded_person_sees_what_is_new_since() {
        let all = sample();
        assert_eq!(
            versions(&choose(&all, Some("0.0.2"), "0.0.3", false)),
            ["0.0.3"]
        );
        assert!(choose(&all, Some("0.0.3"), "0.0.3", true).is_empty());
    }

    #[test]
    fn someone_who_has_seen_nothing_gets_the_running_version_only() {
        let all = sample();
        assert_eq!(versions(&choose(&all, None, "0.0.4", false)), ["0.0.4"]);
        // Nothing for members in 0.0.5: nothing at all.
        assert!(choose(&all, None, "0.0.5", false).is_empty());
    }

    #[test]
    fn skipped_versions_come_together_at_most_three() {
        let all = sample();
        assert_eq!(
            versions(&choose(&all, Some("0.0.1"), "0.0.6", true)),
            ["0.0.6", "0.0.5", "0.0.4"]
        );
    }

    #[test]
    fn members_never_get_a_version_with_only_admin_notes() {
        let all = sample();
        assert_eq!(
            versions(&choose(&all, Some("0.0.4"), "0.0.6", false)),
            ["0.0.6"]
        );
        assert!(choose(&all, Some("0.0.4"), "0.0.5", false).is_empty());
        assert_eq!(
            versions(&choose(&all, Some("0.0.4"), "0.0.5", true)),
            ["0.0.5"]
        );
    }

    #[test]
    fn notes_newer_than_the_running_version_wait() {
        let all = sample();
        assert_eq!(
            versions(&choose(&all, Some("0.0.2"), "0.0.4", true)),
            ["0.0.4", "0.0.3"]
        );
    }

    #[test]
    fn a_downgrade_shows_nothing_and_never_moves_seen_down() {
        let all = sample();
        assert!(choose(&all, Some("0.0.6"), "0.0.3", true).is_empty());
        assert!(!moves_up(Some("0.0.6"), "0.0.3"));
        assert!(!moves_up(Some("0.0.3"), "0.0.3"));
        assert!(moves_up(Some("0.0.2"), "0.0.3"));
        assert!(moves_up(None, "0.0.3"));
    }

    #[test]
    fn test_builds_and_unreadable_versions() {
        let all = sample();
        // A test build of 0.0.3 shows 0.0.3's notes.
        assert_eq!(
            versions(&choose(&all, Some("0.0.2"), "0.0.3-rc1", false)),
            ["0.0.3"]
        );
        assert!(!moves_up(Some("0.0.3"), "0.0.3-rc1"));
        // Unreadable running version: nothing, and nothing stored.
        assert!(choose(&all, Some("0.0.2"), "latest", true).is_empty());
        assert!(!moves_up(Some("0.0.2"), "latest"));
        // Unreadable stored version: as if 0.0.0.
        assert_eq!(
            versions(&choose(&all, Some("garbage"), "0.0.3", true)),
            ["0.0.3", "0.0.2"]
        );
        assert!(moves_up(Some("garbage"), "0.0.3"));
    }

    /// A closed window must be hidden: a rule for `.whats-new:not(:modal)`
    /// that sets `display` also fits the closed one, and "Got it" left it on
    /// the page (found in 0.0.3).
    #[test]
    fn the_closed_window_is_not_shown_by_the_stylesheet() {
        let css = include_str!("../static/bottleship.css");
        assert!(css.contains(".whats-new[open]:not(:modal) {"));
        assert!(!css.contains(".whats-new:not(:modal)"));
    }
}
