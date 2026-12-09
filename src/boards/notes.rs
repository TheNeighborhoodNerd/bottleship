//! The notebook item (step 48, 64e): a Markdown subset, drawn by the server.
//!
//! Nothing an admin types reaches a page as HTML (decision 11 of the s64
//! plan): the parser only says what each piece is, and every word is escaped
//! here. HTML typed in a note is shown as the characters it is. Pictures
//! show their words, and only `http(s)` addresses and addresses on this site
//! become links.

use maud::{Markup, html};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use sha2::Digest;

use crate::web::ui::NEW_TAB_REL;

/// The option a notebook's words are in. They are stored in the tile's body.
pub const CONTENT: &str = "content";

/// What ticking a note's boxes needs. Drawn for admins only.
#[derive(Debug, Clone)]
pub struct Ticking<'a> {
    /// The id of the form the boxes send.
    pub form: &'a str,
}

/// Words for screen readers.
#[derive(Debug, Clone, Copy)]
pub struct Words<'a> {
    pub new_tab: &'a str,
    /// A box with no words after it.
    pub task: &'a str,
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH
}

/// Where a link may go: `Some(true)` in a new tab, `Some(false)` on this
/// site, `None`: not drawn as a link.
fn link_opens(address: &str) -> Option<bool> {
    if let Some(rest) = address.strip_prefix('/') {
        // `//host` and `/\host` leave the site.
        let outside = rest.starts_with(['/', '\\']);
        let plain = !address
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\');
        return (!outside && plain).then_some(false);
    }
    crate::dashboards::check_address(address)
        .is_ok()
        .then_some(true)
}

/// The words of the task that starts at `events`, up to the end of its line.
fn task_words(events: &[Event<'_>]) -> String {
    let mut words = String::new();
    for event in events {
        match event {
            Event::Text(text) | Event::Code(text) => words.push_str(text),
            Event::SoftBreak | Event::HardBreak => words.push(' '),
            Event::End(TagEnd::Item | TagEnd::Paragraph) | Event::Start(Tag::List(_)) => break,
            _ => {}
        }
    }
    words.trim().to_string()
}

/// One piece of a note.
enum Node {
    Words(String),
    Code(String),
    Break,
    Rule,
    Task {
        number: usize,
        done: bool,
        name: String,
    },
    Part(Part, Vec<Node>),
}

/// What a piece with others inside it is.
#[derive(Clone)]
enum Part {
    Paragraph,
    Heading(HeadingLevel),
    Quote,
    Pre,
    List(Option<u64>),
    Item,
    Table,
    Head,
    Row,
    Cell,
    Emphasis,
    Strong,
    Strike,
    /// Where it goes, and whether in a new tab.
    Link(String, bool),
    /// Only what is inside it: a picture's words, a link that isn't one.
    Plain,
}

/// Deepest pieces inside pieces; what is inside deeper ones is words only.
/// Lists, quotes and tables stop sooner, so their own parts still fit.
const MAX_DEPTH: usize = 24;
const MAX_CONTAINER_DEPTH: usize = 16;

fn part(tag: &Tag<'_>) -> Part {
    match tag {
        Tag::Paragraph => Part::Paragraph,
        Tag::Heading { level, .. } => Part::Heading(*level),
        Tag::BlockQuote(_) => Part::Quote,
        Tag::CodeBlock(_) => Part::Pre,
        Tag::List(first) => Part::List(*first),
        Tag::Item => Part::Item,
        Tag::Table(_) => Part::Table,
        Tag::TableHead => Part::Head,
        Tag::TableRow => Part::Row,
        Tag::TableCell => Part::Cell,
        Tag::Emphasis => Part::Emphasis,
        Tag::Strong => Part::Strong,
        Tag::Strikethrough => Part::Strike,
        Tag::Link { dest_url, .. } => match link_opens(dest_url) {
            Some(new_tab) => Part::Link(dest_url.trim().to_string(), new_tab),
            None => Part::Plain,
        },
        // A picture shows its words; what isn't switched on never comes.
        _ => Part::Plain,
    }
}

/// The note as pieces.
fn pieces(text: &str, no_name: &str) -> Vec<Node> {
    let events: Vec<Event<'_>> = Parser::new_ext(text, options()).collect();
    let mut top: Vec<Node> = Vec::new();
    let mut open: Vec<(Part, Vec<Node>)> = Vec::new();
    // How many pieces that are too deep are open.
    let mut skipping = 0usize;
    let mut number = 0usize;
    for (index, event) in events.iter().enumerate() {
        let node = match event {
            Event::Start(tag) => {
                let container = matches!(tag, Tag::BlockQuote(_) | Tag::List(_) | Tag::Table(_));
                let deep =
                    open.len() >= MAX_DEPTH || (container && open.len() >= MAX_CONTAINER_DEPTH);
                if skipping > 0 || deep {
                    skipping += 1;
                } else {
                    open.push((part(tag), Vec::new()));
                }
                continue;
            }
            Event::End(_) if skipping > 0 => {
                skipping -= 1;
                // What would have been apart stays apart.
                Node::Words(" ".to_string())
            }
            Event::End(_) => match open.pop() {
                Some((part, inside)) => Node::Part(part, inside),
                None => continue,
            },
            Event::Text(words) | Event::Html(words) | Event::InlineHtml(words) => {
                Node::Words(words.to_string())
            }
            Event::Code(words) => Node::Code(words.to_string()),
            // A line typed is a line shown, as notes always were.
            Event::SoftBreak | Event::HardBreak => Node::Break,
            Event::Rule => Node::Rule,
            Event::TaskListMarker(done) => {
                let named = task_words(events.get(index + 1..).unwrap_or(&[]));
                number += 1;
                Node::Task {
                    number: number - 1,
                    done: *done,
                    name: if named.is_empty() {
                        no_name.to_string()
                    } else {
                        named
                    },
                }
            }
            _ => continue,
        };
        match open.last_mut() {
            Some((_, inside)) => inside.push(node),
            None => top.push(node),
        }
    }
    top
}

/// A note, drawn. `ticking` makes its boxes buttons of that form.
pub fn draw(text: &str, words: Words<'_>, ticking: Option<&Ticking<'_>>) -> Markup {
    nodes(&pieces(text, words.task), words, ticking)
}

fn nodes(all: &[Node], words: Words<'_>, ticking: Option<&Ticking<'_>>) -> Markup {
    html! {
        @for node in all {
            @match node {
                Node::Words(text) => (text),
                Node::Code(text) => code { (text) },
                Node::Break => br;,
                Node::Rule => hr;,
                Node::Task { number, done, name } => {
                    @let state = if *done { "true" } else { "false" };
                    @match ticking {
                        Some(ticking) => {
                            button.task-box type="submit" form=(ticking.form) name="task" value=(number)
                                role="checkbox" aria-checked=(state) aria-label=(name) {}
                        }
                        None => {
                            span.task-box role="checkbox" aria-checked=(state)
                                aria-disabled="true" aria-label=(name) {}
                        }
                    }
                    " "
                },
                Node::Part(part, inside) => (piece(part, inside, words, ticking)),
            }
        }
    }
}

fn piece(part: &Part, inside: &[Node], words: Words<'_>, ticking: Option<&Ticking<'_>>) -> Markup {
    if matches!(part, Part::Table) {
        return table(inside, words, ticking);
    }
    let inner = nodes(inside, words, ticking);
    html! {
        @match part {
            Part::Paragraph => p { (inner) },
            // The item's own title is an h2, so a note's headings start below.
            Part::Heading(HeadingLevel::H1) => h3 { (inner) },
            Part::Heading(HeadingLevel::H2) => h4 { (inner) },
            Part::Heading(HeadingLevel::H3) => h5 { (inner) },
            Part::Heading(_) => h6 { (inner) },
            Part::Quote => blockquote { (inner) },
            Part::Pre => pre tabindex="0" { code { (inner) } },
            Part::List(None) => ul { (inner) },
            Part::List(Some(first)) => ol start=(first) { (inner) },
            Part::Item => li { (inner) },
            Part::Row | Part::Head => tr { (inner) },
            Part::Cell => td { (inner) },
            Part::Emphasis => em { (inner) },
            Part::Strong => strong { (inner) },
            Part::Strike => s { (inner) },
            Part::Link(address, true) => a href=(address) target="_blank" rel=(NEW_TAB_REL) {
                (inner)
                span.visually-hidden { " " (words.new_tab) }
            },
            Part::Link(address, false) => a href=(address) { (inner) },
            Part::Plain | Part::Table => (inner),
        }
    }
}

/// A table: its first row is its headings.
fn table(inside: &[Node], words: Words<'_>, ticking: Option<&Ticking<'_>>) -> Markup {
    let mut head: &[Node] = &[];
    let mut rows: Vec<&[Node]> = Vec::new();
    for node in inside {
        match node {
            Node::Part(Part::Head, cells) => head = cells,
            Node::Part(Part::Row, cells) => rows.push(cells),
            _ => {}
        }
    }
    let cell = |node: &Node| match node {
        Node::Part(_, inside) => nodes(inside, words, ticking),
        _ => html! {},
    };
    html! {
        table {
            thead { tr { @for node in head { th scope="col" { (cell(node)) } } } }
            tbody {
                @for row in &rows { tr { @for node in *row { td { (cell(node)) } } } }
            }
        }
    }
}

/// Says which words a box was drawn from, so a tick for words that changed
/// since is refused instead of landing on another task.
pub fn seen(text: &str) -> String {
    let digest = sha2::Sha256::digest(text.as_bytes());
    crate::auth::hex(digest.get(..8).unwrap_or(&[]))
}

/// The same note with task number `task` (from 0) ticked, or unticked if it
/// was. `None` when there is no such task.
pub fn tick(text: &str, task: usize) -> Option<String> {
    let (done, range) = Parser::new_ext(text, options())
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::TaskListMarker(done) => Some((done, range)),
            _ => None,
        })
        .nth(task)?;
    let before = text.get(..range.start)?;
    let marker = text.get(range.clone())?;
    let after = text.get(range.end..)?;
    // Only ever a box's three characters are changed.
    if marker.len() != 3 || !marker.starts_with('[') || !marker.ends_with(']') {
        return None;
    }
    let changed = if done { "[ ]" } else { "[x]" };
    Some(format!("{before}{changed}{after}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: Words<'static> = Words {
        new_tab: "(new tab)",
        task: "Task",
    };

    fn drawn(text: &str) -> String {
        draw(text, WORDS, None).into_string()
    }

    #[test]
    fn plain_notes_look_as_they_did() {
        assert_eq!(
            drawn("Be kind.\nAlways.\n\nSecond."),
            "<p>Be kind.<br>Always.</p><p>Second.</p>"
        );
        assert_eq!(drawn(""), "");
    }

    #[test]
    fn the_subset_is_drawn() {
        let out = drawn("# Top\n\n**bold** *slanted* ~~gone~~ `code`\n\n1. one\n2. two\n\n---\n");
        assert!(out.contains("<h3>Top</h3>"), "{out}");
        assert!(
            out.contains("<strong>bold</strong> <em>slanted</em> <s>gone</s> <code>code</code>"),
            "{out}"
        );
        assert!(
            out.contains("<ol start=\"1\"><li>one</li><li>two</li></ol><hr>"),
            "{out}"
        );
        let table = drawn("| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert_eq!(
            table,
            "<table><thead><tr><th scope=\"col\">a</th><th scope=\"col\">b</th></tr></thead>\
             <tbody><tr><td>1</td><td>2</td></tr></tbody></table>"
        );
    }

    #[test]
    fn html_is_only_ever_words() {
        for text in [
            "<script>alert(1)</script>",
            "a <img src=x onerror=alert(1)> b",
            "<div onclick=\"x\">\n\nhi",
            "```\n<script>\n```",
            "`<b>`",
            "# <b>x</b>",
            "| <b> |\n|---|\n| <i> |",
            "- [ ] <b>task</b>",
            "&lt;script&gt;",
            "![<b>x</b>](https://x.org/a.png)",
        ] {
            let out = drawn(text);
            for bad in ["<script", "<img", "<div", "<b>", "<i>"] {
                assert!(!out.contains(bad), "{text}: {out}");
            }
        }
    }

    #[test]
    fn only_web_and_site_addresses_are_links() {
        let out = drawn("[docs](https://docs.example.org/x?a=1&b=2) and [home](/dashboards)");
        assert!(
            out.contains(
                "<a href=\"https://docs.example.org/x?a=1&amp;b=2\" target=\"_blank\" \
                 rel=\"noopener noreferrer\">docs<span class=\"visually-hidden\"> (new tab)</span></a>"
            ),
            "{out}"
        );
        assert!(out.contains("<a href=\"/dashboards\">home</a>"), "{out}");
        for bad in [
            "[x](javascript:alert(1))",
            "[x](JaVaScRiPt:alert(1))",
            "[x](data:text/html,hi)",
            "[x](//evil.example/)",
            "[x](/\\evil.example/)",
            "[x](/a\\b)",
            "[x](https://a@evil.example)",
            "[x](vbscript:x)",
            "<javascript:alert(1)>",
        ] {
            let out = drawn(bad);
            assert!(!out.contains("<a"), "{bad}: {out}");
        }
        // A quote can't end the attribute.
        let out = drawn("[x](</a\"onclick=\"b>)");
        assert!(!out.contains("\"onclick"), "{out}");
    }

    #[test]
    fn boxes_are_named_and_only_admins_get_buttons() {
        let text = "- [ ] Milk\n- [x] `Eggs` *now*\n- [ ]  \n";
        let out = drawn(text);
        assert!(!out.contains("<button"), "{out}");
        assert!(
            out.contains("aria-checked=\"false\" aria-disabled=\"true\" aria-label=\"Milk\""),
            "{out}"
        );
        assert!(
            out.contains("aria-checked=\"true\" aria-disabled=\"true\" aria-label=\"Eggs now\""),
            "{out}"
        );
        let ticking = Ticking { form: "tasks-4" };
        let out = draw(text, WORDS, Some(&ticking)).into_string();
        assert!(
            out.contains(
                "form=\"tasks-4\" name=\"task\" value=\"1\" role=\"checkbox\" aria-checked=\"true\""
            ),
            "{out}"
        );
    }

    #[test]
    fn what_is_too_deep_is_still_there_as_words() {
        let out = drawn(&format!("{}deep words", "> ".repeat(900)));
        assert!(out.contains("deep words"), "{out}");
        assert_eq!(out.matches("<blockquote>").count(), MAX_CONTAINER_DEPTH);
        let out = drawn("[x](< https://a.example>)");
        assert!(!out.contains("href=\" "), "{out}");
    }

    /// The number on each box is the one a tick changes, whatever is around
    /// it: code, a table, and a list too deep to be drawn as one.
    #[test]
    fn the_boxes_drawn_are_the_boxes_ticked() {
        let deep: String = (0..20)
            .map(|level| format!("{}- [ ] t{level}\n", "  ".repeat(level)))
            .collect();
        let text = format!(
            "- [ ] first\n\n```\n- [ ] code\n```\n\n| a |\n|---|\n| - [ ] b |\n\n{deep}\n\nend\n\n- [x] last\n"
        );
        let ticking = Ticking { form: "f" };
        let out = draw(&text, WORDS, Some(&ticking)).into_string();
        let boxes = out.matches("class=\"task-box\"").count();
        assert!(boxes > 18, "{boxes}: {out}");
        for number in 0..boxes {
            let at = out
                .find(&format!("value=\"{number}\""))
                .map(|at| &out[at..]);
            let name = at
                .and_then(|rest| rest.split("aria-label=\"").nth(1))
                .and_then(|rest| rest.split('"').next());
            let changed = tick(&text, number).unwrap_or_default();
            // The one line that changed is the one the box is named after.
            let line = text
                .lines()
                .zip(changed.lines())
                .find(|(before, after)| before != after)
                .map(|(before, _)| before.to_string());
            let words = line.as_deref().and_then(|line| line.split("] ").nth(1));
            assert_eq!(words, name, "box {number}");
        }
        assert_eq!(tick(&text, boxes), None);
    }

    #[test]
    fn a_tick_changes_one_box_and_nothing_else() {
        let text =
            "Intro é [ ] not a task\n\n- [ ] a\n  - [X] b\n\n```\n- [ ] code\n```\n\n- [ ] ü\n";
        let one = tick(text, 0);
        assert_eq!(
            one.as_deref(),
            Some(text.replacen("- [ ] a", "- [x] a", 1).as_str())
        );
        assert_eq!(tick(text, 1), Some(text.replacen("[X] b", "[ ] b", 1)));
        assert_eq!(tick(text, 2), Some(text.replacen("- [ ] ü", "- [x] ü", 1)));
        assert_eq!(tick(text, 3), None);
        assert_eq!(tick("", 0), None);
        assert_ne!(seen("a"), seen("b"));
        assert_eq!(seen("a").len(), 16);
    }

    #[test]
    fn deep_or_odd_notes_still_balance() {
        for text in [
            ">".repeat(2_000),
            "- ".repeat(1_000),
            "*".repeat(2_000),
            "[".repeat(2_000),
            "![a](b".repeat(300),
            format!("{}deep", "> ".repeat(900)),
            "**_".repeat(600),
        ] {
            let out = drawn(&text);
            assert!(
                out.matches("<blockquote>").count() <= MAX_CONTAINER_DEPTH,
                "{text}"
            );
            for (open, close) in [
                ("<ul>", "</ul>"),
                ("<blockquote>", "</blockquote>"),
                ("<li>", "</li>"),
            ] {
                assert_eq!(
                    out.matches(open).count(),
                    out.matches(close).count(),
                    "{text}"
                );
            }
        }
    }
}
