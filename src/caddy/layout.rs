//! Changing the owner's Caddyfile without losing any of it (#515).
//!
//! [`super::caddyfile`] reads a Caddyfile for information and skips what it
//! doesn't need. This keeps everything: comments, quoted text over several
//! lines, heredocs. A file it isn't sure about is [`NotUnderstood`] and left
//! alone; nothing is ever guessed. The rules are Caddy's own (its
//! `caddyconfig/caddyfile/lexer.go`): `#` starts a comment only at the start
//! of a word, `{` ends its line, `}` has a line to itself.

use super::caddyfile;

pub mod connect;

/// This part of the file isn't in a shape Bottleship can change safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotUnderstood {
    /// Counted from 1.
    pub line: usize,
}

/// What comes at the end of a line that isn't finished.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Open {
    Nothing,
    Quote,
    Backtick,
    Heredoc(String),
    /// A `\` at the end: the next line belongs to this one.
    Joined,
}

#[derive(Debug, Clone)]
struct Line {
    /// As written, without its line ending.
    raw: String,
    /// It starts inside quoted text or joined to the line before: its
    /// spaces may matter, so it is never touched.
    inside: bool,
    /// The next line is [`Line::inside`].
    unfinished: Open,
    words: Vec<String>,
    comment: Option<String>,
    /// How many blocks it is in.
    depth: usize,
}

impl Line {
    fn opens(&self) -> bool {
        self.words.last().is_some_and(|word| word == "{")
    }

    fn closes(&self) -> bool {
        self.words.first().is_some_and(|word| word == "}")
    }

    fn is_blank(&self) -> bool {
        !self.inside && self.words.is_empty() && self.comment.is_none()
    }

    fn is_comment(&self) -> bool {
        !self.inside && self.words.is_empty() && self.comment.is_some()
    }

    fn is_code(&self) -> bool {
        self.inside || !self.words.is_empty()
    }

    fn first(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    /// The line as Bottleship writes it, without its indent.
    fn tidy(&self) -> String {
        if self.unfinished == Open::Joined {
            return self.raw.trim().to_string();
        }
        let mut text = self.words.join(" ");
        if let Some(comment) = &self.comment {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(comment.trim_end());
        }
        text
    }
}

/// The lines of a Caddyfile.
fn lines(text: &str) -> Result<Vec<Line>, NotUnderstood> {
    let mut out: Vec<Line> = Vec::new();
    let mut open = Open::Nothing;
    let mut depth = 0usize;
    for (index, (raw, windows)) in text
        .split_terminator('\n')
        .map(|raw| match raw.strip_suffix('\r') {
            Some(raw) => (raw, true),
            None => (raw, false),
        })
        .enumerate()
    {
        let refused = NotUnderstood { line: index + 1 };
        let mut line = Line {
            raw: raw.to_string(),
            inside: open != Open::Nothing,
            unfinished: Open::Nothing,
            words: Vec::new(),
            comment: None,
            depth,
        };
        match words(raw, open, &mut line) {
            Some(next) => open = next,
            None => return Err(refused),
        }
        line.unfinished = open.clone();
        // In quotes Caddy keeps a Windows line ending; saving would lose it.
        if windows && matches!(open, Open::Quote | Open::Backtick) {
            return Err(refused);
        }
        let braces = |brace: &str| line.words.iter().filter(|word| *word == brace).count();
        let (opening, closing) = (braces("{"), braces("}"));
        let odd = opening > 1
            || (opening == 1 && !line.opens())
            || (closing > 0 && (line.words.len() != 1 || line.inside))
            // A `{` with nothing in front is the global options, at the top.
            || (line.words.len() == 1 && opening == 1 && depth > 0)
            || (opening + closing > 0 && open == Open::Joined);
        if odd || (closing > 0 && depth == 0) {
            return Err(refused);
        }
        depth = depth + opening - closing;
        out.push(line);
    }
    if depth != 0 || open != Open::Nothing {
        return Err(NotUnderstood {
            line: out.len().max(1),
        });
    }
    Ok(out)
}

/// Splits one line into words, given what the line before left open. `None`
/// when it can't.
fn words(raw: &str, open: Open, line: &mut Line) -> Option<Open> {
    let mut rest = raw;
    match open {
        Open::Nothing | Open::Joined => {}
        Open::Quote | Open::Backtick => {
            let end = if open == Open::Quote {
                quote_end(rest)
            } else {
                rest.find('`')
            };
            match end {
                None => {
                    return Some(open);
                }
                Some(end) => rest = &rest[end + 1..],
            }
        }
        // To Caddy the marker ends it anywhere, even inside a word.
        Open::Heredoc(marker) => match rest.split_once(marker.as_str()) {
            None => return Some(Open::Heredoc(marker)),
            Some((before, after)) => {
                if !before.trim().is_empty() || after.starts_with(|c: char| !c.is_whitespace()) {
                    return None;
                }
                rest = after;
            }
        },
    }
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            return Some(Open::Nothing);
        };
        match first {
            '#' => {
                line.comment = Some(rest.to_string());
                return Some(Open::Nothing);
            }
            '"' | '`' => {
                let inner = &rest[1..];
                let end = if first == '"' {
                    quote_end(inner)
                } else {
                    inner.find('`')
                };
                let Some(end) = end else {
                    line.words.push(rest.to_string());
                    return Some(if first == '"' {
                        Open::Quote
                    } else {
                        Open::Backtick
                    });
                };
                line.words.push(rest[..end + 2].to_string());
                rest = &rest[end + 2..];
                // `"a"b` is two words to Caddy; rewriting it would add a
                // space.
                if rest
                    .chars()
                    .next()
                    .is_some_and(|next| !next.is_whitespace())
                {
                    return None;
                }
            }
            _ => {
                if let Some(marker) = rest.strip_prefix("<<") {
                    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
                    if marker.is_empty() || !marker.chars().all(plain) {
                        return None;
                    }
                    line.words.push(rest.to_string());
                    return Some(Open::Heredoc(marker.to_string()));
                }
                let mut end = rest.len();
                let mut skip = false;
                for (at, c) in rest.char_indices() {
                    if skip {
                        // Caddy still ends the word here.
                        if c.is_whitespace() {
                            return None;
                        }
                        skip = false;
                    } else if c == '\\' {
                        skip = true;
                    } else if c.is_whitespace() {
                        end = at;
                        break;
                    }
                }
                line.words.push(rest[..end].to_string());
                rest = &rest[end..];
                if skip && rest.is_empty() {
                    return Some(Open::Joined);
                }
            }
        }
    }
}

/// Where a `"` text ends: the first `"` without a `\` in front.
fn quote_end(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Some(at),
            _ => {}
        }
    }
    None
}

/// `\n` line endings and one at the end, as Bottleship saves it.
pub fn plain_endings(text: &str) -> String {
    let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

// ----- reformat -------------------------------------------------------------

/// The same file with tidy spacing: tabs for indents, one space between
/// words, no runs of blank lines, one between blocks.
pub fn reformat(text: &str) -> Result<String, NotUnderstood> {
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    let (mut after_opening, mut after_block) = (true, false);
    for line in &lines(text)? {
        if line.is_blank() {
            blank = true;
            continue;
        }
        if !out.is_empty()
            && !line.inside
            && (after_block || (blank && !after_opening && !line.closes()))
        {
            out.push('\n');
        }
        if line.inside {
            out.push_str(&line.raw);
        } else {
            let depth = line.depth.saturating_sub(usize::from(line.closes()));
            out.extend(std::iter::repeat_n('\t', depth));
            out.push_str(&line.tidy());
        }
        out.push('\n');
        blank = false;
        after_opening = line.opens();
        after_block = line.closes() && line.depth == 1;
    }
    Ok(out)
}

/// Whether two files hold the same lines, whatever their order, spacing and
/// [headings](heading). The last check before a tidied file is shown.
pub fn same_lines(one: &str, other: &str) -> bool {
    let all = |text: &str| -> Option<Vec<String>> {
        let mut all: Vec<String> = lines(text)
            .ok()?
            .iter()
            .filter(|line| !line.is_blank() && !is_heading(line))
            .map(|line| {
                if line.inside {
                    line.raw.clone()
                } else {
                    line.tidy()
                }
            })
            .collect();
        all.sort_unstable();
        Some(all)
    };
    matches!((all(one), all(other)), (Some(one), Some(other)) if one == other)
}

// ----- the parts of a file --------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Global,
    /// A snippet, a named route or an import: things sites use.
    Shared,
    /// Its addresses.
    Site(Vec<String>),
}

/// One top-level part of a file, by line number (from 0).
#[derive(Debug, Clone)]
struct Part {
    kind: Kind,
    /// The first of the comments before it.
    comments: usize,
    start: usize,
    /// One past its last line.
    end: usize,
}

struct Parts {
    /// The lines before this are about the whole file.
    header: usize,
    parts: Vec<Part>,
    /// Comments after the last part start here.
    tail: usize,
}

fn parts(lines: &[Line]) -> Result<Parts, NotUnderstood> {
    let mut parts: Vec<Part> = Vec::new();
    let mut comments = 0;
    let mut at = 0;
    while at < lines.len() {
        if !lines[at].is_code() {
            at += 1;
            continue;
        }
        let start = at;
        let refused = NotUnderstood { line: start + 1 };
        // A site's addresses may go over several lines, with commas.
        let mut words: Vec<&str> = Vec::new();
        while let Some(line) = lines.get(at) {
            words.extend(line.words.iter().map(String::as_str));
            let more = line.words.last().is_some_and(|word| word.ends_with(','));
            if !more {
                break;
            }
            at += 1;
        }
        let Some(line) = lines.get(at) else {
            return Err(refused);
        };
        let first = words.first().copied().unwrap_or_default();
        let kind = if line.opens() {
            at += 1;
            while lines.get(at).is_some_and(|line| line.depth > 0) {
                at += 1;
            }
            if first == "{" {
                if !parts.is_empty() {
                    return Err(refused);
                }
                Kind::Global
            } else if first.starts_with('(') || first.starts_with("&(") {
                Kind::Shared
            } else {
                let addresses = words[..words.len() - 1]
                    .iter()
                    .flat_map(|word| word.split(','))
                    .filter(|word| !word.is_empty())
                    .map(str::to_string)
                    .collect();
                Kind::Site(addresses)
            }
        } else if first == "import" && line.unfinished == Open::Nothing {
            at += 1;
            Kind::Shared
        } else {
            // One site with no braces: the whole file is that site.
            return Err(refused);
        };
        parts.push(Part {
            kind,
            comments,
            start,
            end: at,
        });
        comments = at;
    }
    // Comments at the very top, with a blank line after them, are about the
    // whole file rather than the first part.
    let mut header = 0;
    if let Some(first) = parts.first_mut() {
        header = (0..first.start)
            .rev()
            .find(|at| lines[*at].is_blank())
            .unwrap_or(0);
        first.comments = header;
    }
    Ok(Parts {
        header,
        parts,
        tail: comments,
    })
}

// ----- organize -------------------------------------------------------------

fn heading(text: &str) -> String {
    format!("# ~~~ {text} ~~~")
}

fn is_heading(line: &Line) -> bool {
    line.is_comment()
        && line.comment.as_deref().is_some_and(|comment| {
            comment.starts_with("# ~~~ ") && comment.trim_end().ends_with(" ~~~")
        })
}

/// The words of the headings [`organize`] adds.
pub struct Headings<'a> {
    pub shared: &'a str,
    pub sites: &'a str,
    pub other_sites: &'a str,
}

/// The same file in order: settings, then what sites share, then the sites.
/// `sorted`: the sites by domain and name, else in the order they were.
pub fn organize(
    text: &str,
    headings: &Headings<'_>,
    sorted: bool,
) -> Result<String, NotUnderstood> {
    let lines: Vec<Line> = lines(text)?
        .into_iter()
        .filter(|line| !is_heading(line))
        .collect();
    let found = parts(&lines)?;
    let mut out = String::new();
    let mut put = |range: std::ops::Range<usize>| {
        out.push('\n');
        for line in &lines[range] {
            out.push_str(&line.raw);
            out.push('\n');
        }
    };
    put(0..found.header);
    let whole = |part: &Part| part.comments..part.end;
    for part in found.parts.iter().filter(|part| part.kind == Kind::Global) {
        put(whole(part));
    }
    let mut title = String::new();
    let mut sites: Vec<(Option<String>, String, &Part)> = Vec::new();
    for part in &found.parts {
        match &part.kind {
            Kind::Global => {}
            Kind::Shared => {
                if title.is_empty() {
                    title = heading(headings.shared);
                    out.push_str(&format!("\n{title}\n"));
                }
                out.push('\n');
                for line in &lines[whole(part)] {
                    out.push_str(&line.raw);
                    out.push('\n');
                }
            }
            Kind::Site(addresses) => {
                let host = addresses.first().map_or("", |address| host(address));
                let domain = if sorted { domain(host) } else { None };
                sites.push((domain, host.to_ascii_lowercase(), part));
            }
        }
    }
    if sorted {
        // Stable, so sites with the same name keep their order.
        sites.sort_by(|a, b| (a.0.is_none(), &a.0, &a.1).cmp(&(b.0.is_none(), &b.0, &b.1)));
    }
    for (domain, _, part) in sites {
        let wanted = heading(match &domain {
            Some(domain) => domain,
            None if sorted => headings.other_sites,
            None => headings.sites,
        });
        if wanted != title {
            out.push_str(&format!("\n{wanted}\n"));
            title = wanted;
        }
        out.push('\n');
        for line in &lines[whole(part)] {
            out.push_str(&line.raw);
            out.push('\n');
        }
    }
    out.push('\n');
    for line in &lines[found.tail..] {
        out.push_str(&line.raw);
        out.push('\n');
    }
    reformat(&out)
}

/// `https://tv.example.com:443/x` is at `tv.example.com`.
fn host(address: &str) -> &str {
    let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
    bare.split(['/', ':']).next().unwrap_or_default()
}

/// The last two parts of a host's name: what its sites are grouped by.
fn domain(host: &str) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let plain = |c: char| c.is_ascii_alphanumeric() || "-.*".contains(c);
    if !host.chars().all(plain) || !host.chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut labels = host.rsplit('.');
    let (last, second) = (labels.next()?, labels.next()?);
    Some(format!("{second}.{last}"))
}

// ----- one site -------------------------------------------------------------

/// A site the page can change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditableSite {
    /// Its first address: what the forms call it.
    pub address: String,
    pub addresses: Vec<String>,
    /// Where it sends visitors, when that is one plain line to change.
    pub upstream: Option<String>,
    /// It has `import bottleship_gate`.
    pub gated: bool,
}

/// Why a change to one site couldn't be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditRefused {
    NotUnderstood(NotUnderstood),
    /// No site, or more than one, has this first address; or (adding) one
    /// already has it.
    NoSuchSite,
    AlreadyThere,
    /// Where it sends visitors isn't one plain line.
    NotOnePlace,
}

impl From<NotUnderstood> for EditRefused {
    fn from(refused: NotUnderstood) -> Self {
        Self::NotUnderstood(refused)
    }
}

/// The sites in the file, in order.
pub fn sites(text: &str) -> Result<Vec<EditableSite>, NotUnderstood> {
    let lines = lines(text)?;
    Ok(parts(&lines)?
        .parts
        .iter()
        .filter_map(|part| {
            let Kind::Site(addresses) = &part.kind else {
                return None;
            };
            let body = &lines[part.start..part.end];
            Some(EditableSite {
                address: addresses.first()?.clone(),
                addresses: addresses.clone(),
                upstream: upstream_line(body).map(|at| body[at].words[1].clone()),
                gated: body.iter().any(is_gate),
            })
        })
        .collect())
}

fn is_gate(line: &Line) -> bool {
    line.words == ["import", "bottleship_gate"]
}

/// The one `reverse_proxy` line of a site, if it has just one and that says
/// one place and nothing else.
fn upstream_line(body: &[Line]) -> Option<usize> {
    let mut proxies = body
        .iter()
        .enumerate()
        .filter(|(_, line)| line.first() == "reverse_proxy");
    let (at, line) = proxies.next()?;
    let place = line.words.get(1)?;
    let simple = match line.words.len() {
        2 => true,
        3 => line.opens(),
        _ => false,
    };
    (proxies.next().is_none()
        && simple
        && !line.inside
        && line.unfinished == Open::Nothing
        && super::is_plain_upstream(place))
    .then_some(at)
}

fn find(lines: &[Line], address: &str) -> Result<Part, EditRefused> {
    let mut found = parts(lines)?.parts.into_iter().filter(
        |part| matches!(&part.kind, Kind::Site(all) if all.first().is_some_and(|a| a == address)),
    );
    match (found.next(), found.next()) {
        (Some(part), None) => Ok(part),
        _ => Err(EditRefused::NoSuchSite),
    }
}

fn joined(lines: &[Line]) -> String {
    let mut out = String::new();
    for line in lines {
        out.push_str(&line.raw);
        out.push('\n');
    }
    out
}

fn new_line(raw: &str) -> Line {
    Line {
        raw: raw.to_string(),
        inside: false,
        unfinished: Open::Nothing,
        words: Vec::new(),
        comment: None,
        depth: 0,
    }
}

/// Sends the site's visitors somewhere else. The caller has checked `to`.
pub fn set_upstream(text: &str, address: &str, to: &str) -> Result<String, EditRefused> {
    let mut lines = lines(text)?;
    let part = find(&lines, address)?;
    let at =
        part.start + upstream_line(&lines[part.start..part.end]).ok_or(EditRefused::NotOnePlace)?;
    let line = &mut lines[at];
    let old = line.words[1].clone();
    // The first one after "reverse_proxy": the only other words are "{" and
    // a comment.
    let from = line
        .raw
        .find("reverse_proxy")
        .map_or(0, |at| at + "reverse_proxy".len());
    line.raw = format!(
        "{}{}",
        &line.raw[..from],
        line.raw[from..].replacen(&old, to, 1)
    );
    Ok(joined(&lines))
}

/// An address without what Caddy fills in by itself, to compare two.
fn plain_address(address: &str) -> String {
    let address = address.to_ascii_lowercase();
    let address = address.strip_prefix("https://").unwrap_or(&address);
    address.strip_suffix(":443").unwrap_or(address).to_string()
}

/// Gives the site these addresses in place of its own. The caller has checked
/// `to`. Only the line (or lines) with the addresses changes; comments stay.
pub fn set_addresses(text: &str, address: &str, to: &[String]) -> Result<String, EditRefused> {
    let mut lines = lines(text)?;
    let part = find(&lines, address)?;
    if matches!(&part.kind, Kind::Site(now) if now == to) {
        return Ok(text.to_string());
    }
    let wanted: Vec<String> = to.iter().map(|address| plain_address(address)).collect();
    let taken = parts(&lines)?.parts.iter().any(|other| {
        other.start != part.start
            && matches!(&other.kind, Kind::Site(all)
                if all.iter().any(|address| wanted.contains(&plain_address(address))))
    });
    if taken {
        return Err(EditRefused::AlreadyThere);
    }
    let refused = NotUnderstood {
        line: part.start + 1,
    };
    let open = (part.start..part.end)
        .find(|at| lines[*at].opens())
        .ok_or(refused)?;
    let head = &lines[part.start..=open];
    if to.is_empty() || head.iter().any(|line| line.unfinished != Open::Nothing) {
        return Err(refused.into());
    }
    // Comments between addresses on lines of their own go above the site.
    let mut new: Vec<Line> = head[..head.len() - 1]
        .iter()
        .filter_map(|line| line.comment.as_deref())
        .map(new_line)
        .collect();
    let mut first = format!("{} {{", to.join(", "));
    if let Some(comment) = &lines[open].comment {
        first.push(' ');
        first.push_str(comment);
    }
    new.push(new_line(&first));
    lines.splice(part.start..=open, new);
    Ok(joined(&lines))
}

/// Puts the site behind Bottleship's sign-in, or takes it out.
pub fn set_gate(text: &str, address: &str, on: bool) -> Result<String, EditRefused> {
    let mut lines = lines(text)?;
    let part = find(&lines, address)?;
    let mut body: Vec<Line> = lines[part.start..part.end].to_vec();
    if on && !body.iter().any(is_gate) {
        let opening = body.iter().position(Line::opens).unwrap_or(0);
        body.insert(opening + 1, new_line("\timport bottleship_gate"));
    } else if !on {
        body.retain(|line| !is_gate(line));
    }
    lines.splice(part.start..part.end, body);
    Ok(joined(&lines))
}

/// Takes the site out, with the comments right above it.
pub fn remove(text: &str, address: &str) -> Result<String, EditRefused> {
    let mut lines = lines(text)?;
    let part = find(&lines, address)?;
    let mut from = part.start;
    while from > part.comments && lines[from - 1].is_comment() && !is_heading(&lines[from - 1]) {
        from -= 1;
    }
    lines.drain(from..part.end);
    if from > 0 && lines[from - 1].is_blank() && lines.get(from).is_none_or(Line::is_blank) {
        lines.remove(from - 1);
    }
    Ok(joined(&lines))
}

/// Adds a site at the end. The caller has checked both.
pub fn add(text: &str, address: &str, to: &str, gated: bool) -> Result<String, EditRefused> {
    if caddyfile::read(text).site_at(address).is_some() {
        return Err(EditRefused::AlreadyThere);
    }
    parts(&lines(text)?)?;
    let gate = if gated {
        "\timport bottleship_gate\n"
    } else {
        ""
    };
    let before = plain_endings(text.trim_end());
    let gap = if before.is_empty() { "" } else { "\n" };
    Ok(format!(
        "{before}{gap}{address} {{\n{gate}\treverse_proxy {to}\n}}\n"
    ))
}

/// Adds Bottleship's import line: after the global options, or at the top.
pub fn add_import(text: &str, import: &str) -> Result<String, EditRefused> {
    let mut lines = lines(text)?;
    let found = parts(&lines)?;
    let after = found
        .parts
        .first()
        .filter(|part| part.kind == Kind::Global)
        .map_or(0, |part| part.end);
    let gap = if after > 0 {
        vec![new_line(""), new_line(import)]
    } else {
        vec![new_line(import), new_line("")]
    };
    lines.splice(after..after, gap);
    Ok(joined(&lines))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const HEADINGS: Headings<'_> = Headings {
        shared: "Shared",
        sites: "Sites",
        other_sites: "Other",
    };

    const MESSY: &str = r#"# My server
# since 2020

{
  email   me@example.com
      admin unix//run/caddy/admin.sock
}
# The TV
tv.example.com   {
reverse_proxy    localhost:8096   # Jellyfin


}
(common) {
    header X-A "two  spaces   # not a comment"
    respond <<HTML
      <b> { </b>
        HTML 200
}
import /etc/caddy/bottleship/*.caddy
zoo.example.org, www.zoo.example.org {
    # inside
    handle /api/* {
        reverse_proxy 10.0.0.2:80 {
            header_up Host {host}
        }
    }
}
audio.example.com {
	import common
	reverse_proxy localhost:4533
}
:8080 {
	respond "a
  b }  c"
}
# The end
"#;

    #[test]
    fn reformatting_changes_only_spaces() {
        let tidy = reformat(MESSY).unwrap();
        assert!(tidy.starts_with(
            "# My server\n# since 2020\n\n{\n\temail me@example.com\n\tadmin unix//run/caddy/admin.sock\n}\n\n# The TV\ntv.example.com {\n\treverse_proxy localhost:8096 # Jellyfin\n}\n\n(common) {\n\theader X-A \"two  spaces   # not a comment\"\n"
        ), "{tidy}");
        // Inside quotes and heredocs nothing moves.
        assert!(
            tidy.contains("\trespond <<HTML\n      <b> { </b>\n        HTML 200\n}\n"),
            "{tidy}"
        );
        assert!(
            tidy.contains("\trespond \"a\n  b }  c\"\n}\n\n# The end\n"),
            "{tidy}"
        );
        assert!(tidy.contains("\thandle /api/* {\n\t\treverse_proxy 10.0.0.2:80 {\n\t\t\theader_up Host {host}\n\t\t}\n\t}\n}\n"));
        assert_eq!(reformat(&tidy).unwrap(), tidy, "again changes nothing");
        assert!(same_lines(MESSY, &tidy));
    }

    #[test]
    fn organizing_sorts_and_keeps_comments_with_their_site() {
        let neat = organize(MESSY, &HEADINGS, true).unwrap();
        let order: Vec<usize> = [
            "# My server",
            "email me@example.com",
            "# ~~~ Shared ~~~",
            "(common) {",
            "import /etc/caddy/bottleship/*.caddy",
            "# ~~~ example.com ~~~",
            "audio.example.com {",
            "# The TV\ntv.example.com {",
            "# ~~~ example.org ~~~",
            "zoo.example.org, www.zoo.example.org {",
            "# ~~~ Other ~~~",
            ":8080 {",
            "# The end",
        ]
        .iter()
        .map(|part| {
            neat.find(part)
                .unwrap_or_else(|| panic!("no {part} in {neat}"))
        })
        .collect();
        assert!(order.is_sorted(), "{neat}");
        assert_eq!(organize(&neat, &HEADINGS, true).unwrap(), neat);
        assert!(same_lines(MESSY, &neat));
        let kept = organize(MESSY, &HEADINGS, false).unwrap();
        assert!(kept.find("tv.example.com") < kept.find("audio.example.com"));
        assert!(same_lines(MESSY, &kept));
    }

    #[test]
    fn a_file_it_is_not_sure_about_is_left_alone() {
        for (odd, line) in [
            ("a.com {\n", 1),
            ("a.com {\n}\n}\n", 3),
            ("a.com { respond hi }\n", 1),
            ("a.com {\n\trespond \"open\n}\n", 3),
            ("a.com {\n\trespond <<X\nhi\n}\n", 4),
            ("a.com {\n\trespond \"a\"b\n}\n", 2),
            ("a.com {\n\trespond << X\n}\n", 2),
            ("a.com {\n\t{\n\t}\n}\n", 2),
            ("a.com {\n\trespond <<X\nan X {\nX\n}\n", 3),
            ("a.com {\n\trespond <<X\nXs\nX\n}\n", 3),
            ("a.com {\n\trespond a\\ b\n}\n", 2),
            ("a.com {\r\n\trespond \"a\r\nb\"\r\n}\r\n", 2),
        ] {
            assert_eq!(reformat(odd), Err(NotUnderstood { line }), "{odd}");
        }
        // One site with no braces can be reformatted, not taken apart.
        assert_eq!(
            reformat("a.com\n  respond hi\n").unwrap(),
            "a.com\nrespond hi\n"
        );
        assert!(organize("a.com\nrespond hi\n", &HEADINGS, true).is_err());
        assert!(sites("a.com\nrespond hi\n").is_err());
        // Not at the top.
        assert!(organize("a.com {\n}\n{\n}\n", &HEADINGS, true).is_err());
    }

    #[test]
    fn sites_can_be_listed_and_changed() {
        let all = sites(MESSY).unwrap();
        let seen: Vec<(&str, Option<&str>)> = all
            .iter()
            .map(|site| (site.address.as_str(), site.upstream.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                ("tv.example.com", Some("localhost:8096")),
                ("zoo.example.org", Some("10.0.0.2:80")),
                ("audio.example.com", Some("localhost:4533")),
                (":8080", None),
            ]
        );
        let moved = set_upstream(MESSY, "tv.example.com", "localhost:9000").unwrap();
        assert_eq!(moved, MESSY.replace("localhost:8096", "localhost:9000"));
        assert_eq!(
            set_upstream(MESSY, ":8080", "a:1"),
            Err(EditRefused::NotOnePlace)
        );
        assert_eq!(remove(MESSY, "nobody.com"), Err(EditRefused::NoSuchSite));
        let list = |all: &[&str]| all.iter().map(|a| (*a).to_string()).collect::<Vec<_>>();
        let named = |to: &[&str]| set_addresses(MESSY, "zoo.example.org", &list(to));
        assert_eq!(
            named(&["zoo.example.org"]).unwrap(),
            MESSY.replace(", www.zoo.example.org {", " {")
        );
        assert_eq!(
            named(&["zoo.example.org", "www.zoo.example.org"]).unwrap(),
            MESSY
        );
        assert_eq!(
            named(&["https://TV.example.com:443"]),
            Err(EditRefused::AlreadyThere)
        );
        assert_eq!(
            set_addresses(
                "a.com, # first\n\tb.com { # both\n\trespond hi\n}\n",
                "a.com",
                &list(&["b.com", "c.com"])
            )
            .unwrap(),
            "# first\nb.com, c.com { # both\n\trespond hi\n}\n"
        );

        let gated = set_gate(MESSY, "audio.example.com", true).unwrap();
        assert!(gated.contains("audio.example.com {\n\timport bottleship_gate\n\timport common\n"));
        assert_eq!(set_gate(&gated, "audio.example.com", true).unwrap(), gated);
        assert_eq!(set_gate(&gated, "audio.example.com", false).unwrap(), MESSY);

        let gone = remove(MESSY, "tv.example.com").unwrap();
        assert!(!gone.contains("The TV") && !gone.contains("8096"));
        assert!(gone.contains("admin.sock\n}\n(common) {"), "{gone}");

        let more = add(MESSY, "new.example.com", "localhost:1", true).unwrap();
        assert!(more.ends_with(
            "# The end\n\nnew.example.com {\n\timport bottleship_gate\n\treverse_proxy localhost:1\n}\n"
        ));
        assert_eq!(
            add(MESSY, "tv.example.com", "localhost:1", false),
            Err(EditRefused::AlreadyThere)
        );
        assert_eq!(
            add("", "a.com", "b:1", false).unwrap(),
            "a.com {\n\treverse_proxy b:1\n}\n"
        );

        let imported = add_import(MESSY, "import x/*").unwrap();
        assert!(imported.contains("admin.sock\n}\n\nimport x/*\n# The TV"));
        assert_eq!(
            add_import("a.com {\n}\n", "import x/*").unwrap(),
            "import x/*\n\na.com {\n}\n"
        );
    }
}
