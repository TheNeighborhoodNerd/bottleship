//! The text of a page, and the few simple marks it understands.
//!
//! A page is plain text. Bottleship turns it into blocks, and the web layer draws
//! each block with every character escaped, so nothing typed here can ever
//! run as code. Links only go to `http://`, `https://` or `mailto:`
//! addresses, or to another of Bottleship's own pages (`/p/rules`); anything else
//! stays as plain text.
//!
//! - A blank line starts a new block.
//! - A line starting with `# ` is a heading, and `## ` a smaller one.
//! - Lines starting with `- ` make a bulleted list.
//! - `[words](https://example.com)` is a link, anywhere in a line.
//! - A line that is only `![what it shows](picture.jpg)` is a picture
//!   uploaded to the page. The words describe it for people who can't see it.
//! - Anything else is a paragraph. Line breaks inside it are kept.

/// The marks, as typed, for the editing page's reminder.
pub const HEADING_MARK: &str = "# ";
pub const SMALL_HEADING_MARK: &str = "## ";
pub const LIST_MARK: &str = "- ";

/// A piece of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Link { text: String, address: String },
}

/// One line of a paragraph or list item.
pub type Line = Vec<Inline>;

/// One block of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// `level` is 1 or 2. The page's own title is the top heading, so these
    /// are drawn one step smaller.
    Heading {
        level: u8,
        text: String,
    },
    /// Each entry is one line; lines are drawn with a break between them.
    Paragraph(Vec<Line>),
    List(Vec<Line>),
    /// A picture uploaded to the page, by its name, with its description.
    Picture {
        name: String,
        description: String,
    },
    /// `{{block donations}}` alone on a line: a collection, drawn by the
    /// plugin that brought its shape (step 27b). Nothing is drawn for someone
    /// who may not see it.
    Collection(String),
    /// `{{block events calendar from=start}}` alone on a line (#523): a table
    /// as a list, cards, a calendar or a chart. Holds the table and the words
    /// after its name.
    TableView {
        slug: String,
        words: String,
    },
    /// `{{contact form}}` alone on a line (step 33): a form that sends the
    /// site's admins a message.
    ContactForm,
    /// `{{plugin <plugin>/<block>}}` alone on a line (step 36): a block a code
    /// plugin draws, as page text. Holds `<plugin>/<block>`.
    PluginBlock(String),
    /// `{{status <name>}}` alone on a line: one status check, drawn only on
    /// real pages (never in a message or by a plugin). Holds the name as typed.
    Status(String),
    /// `{{outside services}}` alone on a line (#464): the other sites this
    /// site allows files from, filled in when the page is drawn. For the
    /// Privacy page.
    OutsideServices,
}

/// How a status line starts, and the reminder the editing page shows.
pub const STATUS_MARK: &str = "{{status ";
pub const STATUS_MARK_EXAMPLE: &str = "{{status <name>}}";

/// The longest check name a status line may hold.
pub const STATUS_NAME_MAX: usize = 100;

/// The line that draws a contact form.
pub const CONTACT_FORM_MARK: &str = "{{contact form}}";

/// The line that lists the other sites this site allows files from (#464).
pub const OUTSIDE_SERVICES_MARK: &str = "{{outside services}}";

/// Splits a page's text into blocks.
pub fn parse(body: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<Line> = Vec::new();
    let mut list: Vec<Line> = Vec::new();
    // Only the first contact form line draws a form (one per page).
    let mut has_form = false;

    fn flush(blocks: &mut Vec<Block>, paragraph: &mut Vec<Line>, list: &mut Vec<Line>) {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(std::mem::take(paragraph)));
        }
        if !list.is_empty() {
            blocks.push(Block::List(std::mem::take(list)));
        }
    }

    for line in body.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            flush(&mut blocks, &mut paragraph, &mut list);
        } else if let Some(text) = line.strip_prefix("## ") {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::Heading {
                level: 2,
                text: text.trim().to_string(),
            });
        } else if let Some(text) = line.strip_prefix("# ") {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::Heading {
                level: 1,
                text: text.trim().to_string(),
            });
        } else if line.trim() == OUTSIDE_SERVICES_MARK {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::OutsideServices);
        } else if line.trim() == CONTACT_FORM_MARK {
            flush(&mut blocks, &mut paragraph, &mut list);
            if !has_form {
                blocks.push(Block::ContactForm);
                has_form = true;
            }
        } else if let Some(slug) = collection(line.trim()) {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::Collection(slug));
        } else if let Some((slug, words)) = table_view(line.trim()) {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::TableView { slug, words });
        } else if let Some(name) = plugin_block(line.trim()) {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::PluginBlock(name));
        } else if let Some(name) = status(line.trim()) {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::Status(name));
        } else if let Some((description, name)) = picture(line.trim()) {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::Picture { name, description });
        } else if let Some(text) = line.strip_prefix("- ") {
            // A list item after paragraph text starts the list.
            if !paragraph.is_empty() {
                blocks.push(Block::Paragraph(std::mem::take(&mut paragraph)));
            }
            list.push(inline(text.trim()));
        } else {
            // Text after list items ends the list.
            if !list.is_empty() {
                blocks.push(Block::List(std::mem::take(&mut list)));
            }
            paragraph.push(inline(line.trim_start()));
        }
    }
    flush(&mut blocks, &mut paragraph, &mut list);
    blocks
}

/// `{{block <slug>}}` alone on a line, the slug as page addresses have them.
fn collection(line: &str) -> Option<String> {
    let slug = line.strip_prefix("{{block ")?.strip_suffix("}}")?.trim();
    let ok = !slug.is_empty()
        && slug.len() <= 60
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then(|| slug.to_string())
}

/// `{{block <slug> <words>}}` alone on a line: the table, and what follows
/// its name (`calendar from=start`). Plain `{{block <slug>}}` is [`collection`].
fn table_view(line: &str) -> Option<(String, String)> {
    let inside = line.strip_prefix("{{block ")?.strip_suffix("}}")?.trim();
    let (slug, words) = inside.split_once(char::is_whitespace)?;
    let ok = !slug.is_empty()
        && slug.len() <= 60
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && words.len() <= 200;
    ok.then(|| (slug.to_string(), words.trim().to_string()))
}

/// `{{plugin <plugin>/<block>}}` alone on a line: both parts plugin keys.
fn plugin_block(line: &str) -> Option<String> {
    let name = line.strip_prefix("{{plugin ")?.strip_suffix("}}")?.trim();
    let (plugin, block) = name.split_once('/')?;
    let key = |part: &str| {
        !part.is_empty()
            && part.len() <= 32
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    (key(plugin) && key(block)).then(|| name.to_string())
}

/// `{{status <name>}}` alone on a line: a name of 1 to [`STATUS_NAME_MAX`]
/// characters, as typed (trimmed).
fn status(line: &str) -> Option<String> {
    let name = line.strip_prefix(STATUS_MARK)?.strip_suffix("}}")?.trim();
    let ok = !name.is_empty()
        && name.chars().count() <= STATUS_NAME_MAX
        && !name.chars().any(char::is_control);
    ok.then(|| name.to_string())
}

/// How a status line's name is matched with a check's name: trimmed, with
/// Unicode lower case.
pub fn status_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The status checks a page's text shows (as [`status_key`]s), each once.
pub fn status_names(body: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for block in parse(body) {
        if let Block::Status(name) = block {
            let key = status_key(&name);
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

/// The name as first typed for a status mark, given its [`status_key`].
pub fn status_typed(body: &str, key: &str) -> String {
    parse(body)
        .into_iter()
        .find_map(|block| match block {
            Block::Status(name) if status_key(&name) == key => Some(name),
            _ => None,
        })
        .unwrap_or_else(|| key.to_string())
}

/// The status marks `after` has that `before` didn't, and the ones it lost.
pub fn status_changes(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let (was, now) = (status_names(before), status_names(after));
    let added = now
        .iter()
        .filter(|key| !was.contains(key))
        .cloned()
        .collect();
    let removed = was
        .iter()
        .filter(|key| !now.contains(key))
        .cloned()
        .collect();
    (added, removed)
}

/// `body` without its status lines (a plugin's template never places uptime).
pub fn without_status_lines(body: &str) -> String {
    let kept: Vec<&str> = body
        .lines()
        .filter(|line| status(line.trim()).is_none())
        .collect();
    let mut text = kept.join("\n");
    if body.ends_with('\n') && !text.is_empty() {
        text.push('\n');
    }
    text
}

/// The plugin blocks a page's text shows (`<plugin>/<block>`), each once.
pub fn plugin_blocks(body: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for block in parse(body) {
        if let Block::PluginBlock(name) = block
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    names
}

/// The collections a page's text shows, in order, each once.
pub fn collections(body: &str) -> Vec<String> {
    let mut slugs: Vec<String> = Vec::new();
    for block in parse(body) {
        if let Block::Collection(slug) = block
            && !slugs.contains(&slug)
        {
            slugs.push(slug);
        }
    }
    slugs
}

/// The table views a page's text shows (`slug`, `words`), in order, each
/// once, at most [`crate::collections::embed::MOST_TAGS`].
pub fn table_views(body: &str) -> Vec<(String, String)> {
    let mut views: Vec<(String, String)> = Vec::new();
    for block in parse(body) {
        if let Block::TableView { slug, words } = block
            && !views.iter().any(|(s, w)| *s == slug && *w == words)
            && views.len() < crate::collections::embed::MOST_TAGS
        {
            views.push((slug, words));
        }
    }
    views
}

/// Whether a page's text has a contact form.
pub fn has_contact_form(body: &str) -> bool {
    parse(body).contains(&Block::ContactForm)
}

/// Whether the page lists the other sites this site allows files from.
pub fn has_outside_services(body: &str) -> bool {
    parse(body).contains(&Block::OutsideServices)
}

/// `![description](name)` alone on a line.
fn picture(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("![")?;
    let (description, rest) = rest.split_once("](")?;
    let name = rest.strip_suffix(')')?;
    if name.is_empty() || name.contains(['(', ')', ' ']) {
        return None;
    }
    Some((description.trim().to_string(), name.to_string()))
}

/// Pictures a page's text asks for, with their descriptions.
pub fn pictures(body: &str) -> Vec<(String, String)> {
    parse(body)
        .into_iter()
        .filter_map(|block| match block {
            Block::Picture { name, description } => Some((name, description)),
            _ => None,
        })
        .collect()
}

/// Whether a link may go to this address: the web, email, or one of Bottleship's
/// own pages. Never `javascript:` or anything else that could run code.
pub fn safe_link(address: &str) -> bool {
    // Only the start is compared, so only the start is lowercased (a long
    // address would otherwise be copied on every try).
    let lower: String = address
        .chars()
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    let fine_start = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || (lower.starts_with('/') && !lower.starts_with("//") && !lower.starts_with("/\\"));
    fine_start && address.len() > 1 && !address.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Finds `[words](address)` links in a line. A link to an address that
/// isn't allowed is left as the plain text it was typed as.
fn inline(line: &str) -> Line {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut rest = line;
    // Where the next `)`, space or control character is in `line`, once
    // looked for (`usize::MAX`: none).
    let mut next_stop: Option<usize> = None;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        // The words can't hold a bracket, so only the first bracket after
        // `[` can end them. The address runs to the first `)`, and can't
        // hold a space or control character (see `safe_link`), so the
        // search stops at whichever comes first, and where it stopped is
        // remembered between tries. Searching the whole rest of the line
        // again for each `[` took time growing with the square of the
        // line's length; this way no part of the line is searched twice.
        let link = after
            .find(['[', ']'])
            .filter(|&end| after[end..].starts_with("]("))
            .and_then(|end| {
                let words = &after[..end];
                let tail = &after[end + 2..];
                let tail_at = line.len() - tail.len();
                let stop_at = match next_stop {
                    Some(stop_at) if stop_at >= tail_at => stop_at,
                    _ => {
                        let found = tail
                            .find(|c: char| c == ')' || c.is_whitespace() || c.is_control())
                            .map_or(usize::MAX, |i| tail_at + i);
                        next_stop = Some(found);
                        found
                    }
                };
                if stop_at == usize::MAX || !line[stop_at..].starts_with(')') {
                    return None;
                }
                let close = stop_at - tail_at;
                let address = &tail[..close];
                (!words.is_empty() && safe_link(address))
                    .then(|| (words.to_string(), address.to_string(), &tail[close + 1..]))
            });
        match link {
            Some((words, address, tail)) => {
                text.push_str(&rest[..open]);
                if !text.is_empty() {
                    pieces.push(Inline::Text(std::mem::take(&mut text)));
                }
                pieces.push(Inline::Link {
                    text: words,
                    address,
                });
                rest = tail;
            }
            None => {
                text.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    text.push_str(rest);
    if !text.is_empty() {
        pieces.push(Inline::Text(text));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_line_is_a_line_of_its_own_and_lookalikes_stay_text() {
        assert_eq!(
            parse("Now:\n{{status  Web Site }}\nDone"),
            vec![
                Block::Paragraph(plain(&["Now:"])),
                Block::Status("Web Site".into()),
                Block::Paragraph(plain(&["Done"])),
            ]
        );
        let long = format!("{{{{status {}}}}}", "x".repeat(101));
        for line in [
            "{{status }}",
            "{{status   }}",
            "{{status x",
            "say {{status x}}",
            &long,
        ] {
            assert_eq!(
                parse(line),
                vec![Block::Paragraph(plain(&[line]))],
                "{line}"
            );
        }
        let longest = format!("{{{{status {}}}}}", "x".repeat(100));
        assert!(matches!(parse(&longest).as_slice(), [Block::Status(_)]));
    }

    #[test]
    fn status_names_match_with_case_ignored_and_changes_are_found() {
        assert_eq!(
            status_names("{{status Web}}\n\n{{status web }}\n{{status ÄÖ}}"),
            vec!["web", "äö"]
        );
        assert_eq!(
            status_changes("{{status A}}\n{{status b}}", "{{status B}}\n{{status c}}"),
            (vec!["c".to_string()], vec!["a".to_string()])
        );
        assert_eq!(
            without_status_lines("Hi\n{{status A}}\nthere\n"),
            "Hi\nthere\n"
        );
    }

    fn plain(text: &[&str]) -> Vec<Line> {
        text.iter()
            .map(|line| vec![Inline::Text(line.to_string())])
            .collect()
    }

    #[test]
    fn empty_and_blank_text_has_no_blocks() {
        assert!(parse("").is_empty());
        assert!(parse("\n  \n\n").is_empty());
    }

    #[test]
    fn blank_lines_separate_paragraphs_and_line_breaks_stay() {
        assert_eq!(
            parse("first line\nsecond line\n\nnext paragraph"),
            vec![
                Block::Paragraph(plain(&["first line", "second line"])),
                Block::Paragraph(plain(&["next paragraph"])),
            ]
        );
    }

    #[test]
    fn headings_come_in_two_sizes_and_need_a_space() {
        assert_eq!(
            parse("# Big\n## Smaller\n#hashtag"),
            vec![
                Block::Heading {
                    level: 1,
                    text: "Big".into()
                },
                Block::Heading {
                    level: 2,
                    text: "Smaller".into()
                },
                Block::Paragraph(plain(&["#hashtag"])),
            ]
        );
    }

    #[test]
    fn dashes_make_lists_which_text_ends() {
        assert_eq!(
            parse("Shopping:\n- milk\n- eggs\nthat is all"),
            vec![
                Block::Paragraph(plain(&["Shopping:"])),
                Block::List(plain(&["milk", "eggs"])),
                Block::Paragraph(plain(&["that is all"])),
            ]
        );
    }

    #[test]
    fn links_are_found_inside_lines() {
        assert_eq!(
            parse("Ask [Sam](mailto:sam@example.com) or see [the rules](/p/rules)."),
            vec![Block::Paragraph(vec![vec![
                Inline::Text("Ask ".into()),
                Inline::Link {
                    text: "Sam".into(),
                    address: "mailto:sam@example.com".into()
                },
                Inline::Text(" or see ".into()),
                Inline::Link {
                    text: "the rules".into(),
                    address: "/p/rules".into()
                },
                Inline::Text(".".into()),
            ]])]
        );
    }

    #[test]
    fn links_that_could_run_code_stay_plain_text() {
        for line in [
            "[x](javascript:alert(1))",
            "[x](JavaScript:alert(1))",
            "[x](data:text/html,hi)",
            "[x](//evil.example)",
            "[x](/\\evil.example)",
            "[](https://example.com)",
            "[x](https://a b)",
        ] {
            assert_eq!(
                parse(line),
                vec![Block::Paragraph(plain(&[line]))],
                "{line}"
            );
        }
    }

    #[test]
    fn a_collection_is_a_line_of_its_own_and_lookalikes_stay_text() {
        assert_eq!(
            parse("Our goal:\n{{block donations}}\nThanks!"),
            vec![
                Block::Paragraph(plain(&["Our goal:"])),
                Block::Collection("donations".into()),
                Block::Paragraph(plain(&["Thanks!"])),
            ]
        );
        for line in [
            "{{block Donations}}",
            "{{block a/b}}",
            "see {{block x}}",
            "{{ block x }}",
            "{{goal x}}",
        ] {
            assert_eq!(
                parse(line),
                vec![Block::Paragraph(plain(&[line]))],
                "{line}"
            );
        }
        assert_eq!(
            collections("{{block a}}\n\n{{block b}}\n{{block a}}"),
            ["a", "b"]
        );
    }

    #[test]
    fn a_picture_is_a_line_of_its_own() {
        assert_eq!(
            parse("![Our cat asleep](cat.jpg)\n\nSee ![x](y) here"),
            vec![
                Block::Picture {
                    name: "cat.jpg".into(),
                    description: "Our cat asleep".into()
                },
                Block::Paragraph(plain(&["See ![x](y) here"])),
            ]
        );
        assert_eq!(
            pictures("![Our cat](cat.jpg)\n![](dog.png)"),
            vec![
                ("cat.jpg".to_string(), "Our cat".to_string()),
                ("dog.png".to_string(), String::new())
            ]
        );
    }

    #[test]
    fn markup_is_left_as_text_for_the_page_to_escape() {
        assert_eq!(
            parse("<script>alert(1)</script>"),
            vec![Block::Paragraph(plain(&["<script>alert(1)</script>"]))]
        );
    }

    #[test]
    fn stray_brackets_next_to_links_are_read_the_same_way() {
        let link = |text: &str| Inline::Link {
            text: text.into(),
            address: "/x".into(),
        };
        assert_eq!(
            parse("[a] [b](/x)"),
            vec![Block::Paragraph(vec![vec![
                Inline::Text("[a] ".into()),
                link("b")
            ]])]
        );
        assert_eq!(
            parse("[a [b](/x)"),
            vec![Block::Paragraph(vec![vec![
                Inline::Text("[a ".into()),
                link("b")
            ]])]
        );
        assert_eq!(
            parse("[a]b](/x)"),
            vec![Block::Paragraph(plain(&["[a]b](/x)"]))]
        );
        assert_eq!(parse("[a](/x"), vec![Block::Paragraph(plain(&["[a](/x"]))]);
    }

    /// A page is read on every visit, so a line full of `[` (or of links
    /// that never close) must not take time growing with the square of its
    /// length.
    #[test]
    fn a_long_line_of_brackets_is_read_quickly() {
        let started = std::time::Instant::now();
        for line in [
            "[".repeat(300_000),
            "[a](".repeat(75_000),
            format!("{})", "[a](".repeat(75_000)),
            format!("{} )", "[a](/".repeat(60_000)),
        ] {
            let blocks = parse(&line);
            assert_eq!(blocks.len(), 1);
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn windows_line_endings_read_the_same() {
        assert_eq!(parse("a\r\n\r\n- b\r\n- c"), parse("a\n\n- b\n- c"));
    }
}
