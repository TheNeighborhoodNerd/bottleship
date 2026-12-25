//! Bringing the sites of a Caddyfile into Bottleship (2026-12-17): what
//! each one is called, where it goes and which sign-in stands before it.
//!
//! Unlike [`super::caddyfile::read`], which only lists blocks, this follows
//! the two shapes people really write: one `*.example.com` block with an app
//! in each `handle`, and shared snippets holding the sign-in lines. Nothing
//! of a line is kept but addresses and a sign-in's name, so a password or
//! key in the file can't end up on a page. What it can't place is listed
//! with its line ([`Left`]), never dropped.

use super::caddyfile::{Token, tokens};
use crate::access::Access;
use crate::auth::Rank;
use crate::sites::check_address;

/// The biggest Caddyfile read here.
pub const MAX_BYTES: usize = 1024 * 1024;
/// The most sites listed.
pub const MAX_SITES: usize = 300;
/// Blocks inside blocks: real files nest a handful deep.
const DEEPEST: usize = 24;
/// Snippets bringing in snippets.
const SNIPPETS_DEEP: usize = 4;
/// The most lines looked at for one file, snippets counted each time.
const MOST_LINES: usize = 50_000;

/// Which sign-in Caddy asks before it lets anyone through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    /// None that the file shows; the app may have its own.
    None,
    Bottleship,
    /// Organizr, with the group number its line asks for.
    Organizr(Option<i64>),
    Authelia,
    Authentik,
    /// A name and password in Caddy itself.
    Password,
    /// Some other service is asked.
    Other,
    /// It brings in lines from another file, so this can't be told.
    Unknown,
}

impl SignIn {
    /// Who may open the app, to start with: what Organizr asked for, else
    /// admins only, as with a site Bottleship finds by itself.
    pub fn first_access(self) -> Access {
        match self {
            Self::Organizr(Some(4..=998)) => Access::SignedIn,
            Self::Organizr(Some(3)) => Access::RankAndAbove(Rank::PowerUser),
            Self::Organizr(Some(2)) => Access::RankAndAbove(Rank::SuperUser),
            _ => Access::Admins,
        }
    }
}

/// A site that can be brought in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// Its address, as Bottleship keeps it: `sonarr.example.com`.
    pub address: String,
    /// Where Caddy sends visitors (`localhost:8989`); `None` for files.
    pub to: Option<String>,
    pub sign_in: SignIn,
    pub line: usize,
    /// How Bottleship can put its own sign-in there; `None`: by hand.
    switch: Option<Switch>,
}

impl Site {
    /// What it is called to start with: `sonarr.example.com` is Sonarr.
    pub fn name(&self) -> String {
        super::found::name_for(&self.address)
    }
    /// A site another proxy serves: Bottleship changes nothing there.
    pub fn listed(address: String, to: Option<String>, sign_in: SignIn) -> Self {
        Self {
            address,
            to,
            sign_in,
            line: 0,
            switch: None,
        }
    }
    pub fn can_switch(&self) -> bool {
        self.switch.is_some() && matches!(self.sign_in, SignIn::None | SignIn::Organizr(_))
    }
}

/// Where Bottleship's line goes, by line numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Switch {
    /// In place of these lines, which hold Organizr's and nothing else.
    Replace(usize, usize),
    /// Right after this line, which opens the block.
    After(usize),
}

/// Why a block isn't in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// `*.example.com` with no app of its own.
    Wildcard,
    /// Its address is a variable (`{$DOMAIN}`).
    Variable,
    /// Not a name: `:80`, or a number address.
    NotAName,
    /// It shows no app: it only redirects or answers.
    NoApp,
    /// Lines from another file, which an uploaded file doesn't hold.
    OtherFile,
    /// Past [`MAX_SITES`].
    TooMany,
    /// A pattern of names, not one name (Traefik, as all below).
    Pattern,
    /// A rule Bottleship can't read.
    Rule,
    /// Its rule names no address.
    NoAddress,
    /// Only a part of an address leads there, such as `/api`.
    OnlyAPart,
    /// Traefik says it is broken, or nothing is behind it.
    NotWorking,
    /// Not a web page at all (TCP or UDP).
    NotWeb,
}

/// Something in the file that isn't brought in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub line: usize,
    /// The address or file it names, cut short.
    pub what: String,
    pub why: Why,
}

impl Left {
    /// One known by a name and not by a line.
    pub fn named(what: &str, why: Why) -> Self {
        Self {
            line: 0,
            what: shortened(what),
            why,
        }
    }
}

/// What a Caddyfile holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct File {
    pub sites: Vec<Site>,
    pub left: Vec<Left>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    TooBig,
    /// Its brackets don't match, or it nests too deep.
    Broken,
    /// Nothing in it looks like a site.
    NotACaddyfile,
}

/// One line of the file, with the block it opens.
#[derive(Debug, Clone)]
struct Line<'a> {
    words: Vec<&'a str>,
    number: usize,
    /// The line it ends on: that of its `}`, if it opens a block.
    end: usize,
    /// The line its `{` is on.
    opens: usize,
    block: Option<Vec<Line<'a>>>,
}

impl Line<'_> {
    fn first(&self) -> &str {
        self.words.first().copied().unwrap_or_default()
    }
    fn inside(&self) -> &[Self] {
        self.block.as_deref().unwrap_or_default()
    }
}

/// Reads lines up to the `}` that ends this block.
fn lines<'a>(tokens: &'a [Token], at: &mut usize, depth: usize) -> Result<Vec<Line<'a>>, Refused> {
    if depth > DEEPEST {
        return Err(Refused::Broken);
    }
    let mut out: Vec<Line<'a>> = Vec::new();
    while let Some(token) = tokens.get(*at) {
        if token.text == "}" {
            if depth == 0 {
                return Err(Refused::Broken);
            }
            *at += 1;
            return Ok(out);
        }
        let mut line = Line {
            words: Vec::new(),
            number: token.line,
            end: token.line,
            opens: token.line,
            block: None,
        };
        let mut row = token.line;
        while let Some(next) = tokens.get(*at) {
            // Addresses go on over the next line after a comma.
            let goes_on = depth == 0 && line.words.last().is_some_and(|word| word.ends_with(','));
            if next.line != row && !goes_on {
                break;
            }
            row = next.line;
            if next.text == "}" {
                break;
            }
            *at += 1;
            line.end = next.line;
            if next.text == "{" {
                line.opens = next.line;
                line.block = Some(lines(tokens, at, depth + 1)?);
                // The `}` just passed.
                line.end = tokens.get(*at - 1).map_or(next.line, |last| last.line);
                break;
            }
            line.words.push(&next.text);
        }
        out.push(line);
    }
    if depth > 0 {
        return Err(Refused::Broken);
    }
    Ok(out)
}

/// What a site's lines say, gathered over its snippets.
#[derive(Debug, Default)]
struct Gathered {
    to: Option<String>,
    /// `to` is for some paths only, so a later one for all is better.
    partly: bool,
    files: bool,
    sign_in: Option<SignIn>,
    /// Brings in lines this file doesn't hold.
    elsewhere: bool,
}

struct Reader<'a> {
    top: &'a [Line<'a>],
    looked_at: usize,
}

fn is_matcher(word: &str) -> bool {
    word.starts_with('@') || word.starts_with('/') || word == "*"
}

/// The sign-in service a `forward_auth` (or its long form) asks.
fn asked(line: &Line<'_>) -> SignIn {
    let mut uri = "";
    let mut stack: Vec<&Line<'_>> = line.inside().iter().collect();
    while let Some(inner) = stack.pop() {
        if matches!(inner.first(), "uri" | "rewrite") {
            uri = inner.words.last().copied().unwrap_or_default();
        }
        stack.extend(inner.inside());
    }
    asked_at(uri)
}

/// The sign-in service that answers at this path, whichever proxy asks it.
pub fn asked_at(uri: &str) -> SignIn {
    let path = uri.split('?').next().unwrap_or_default();
    if path == "/.bottleship/gate" {
        SignIn::Bottleship
    } else if let Some((_, group)) = path.split_once("/api/v2/auth") {
        // `/api/v2/auth/1`, or `/api/v2/auth?group=1`.
        let number = group.trim_matches('/').parse().ok().or_else(|| {
            uri.split_once("group=")
                .and_then(|(_, rest)| rest.split('&').next()?.parse().ok())
        });
        SignIn::Organizr(number)
    } else if path.contains("outpost.goauthentik.io") {
        SignIn::Authentik
    } else if path.starts_with("/api/verify") || path.starts_with("/api/authz/") {
        SignIn::Authelia
    } else {
        SignIn::Other
    }
}

impl<'a> Reader<'a> {
    fn snippet(&self, name: &str) -> Option<&'a [Line<'a>]> {
        self.top.iter().find_map(|line| {
            let is_it = line
                .first()
                .strip_prefix('(')
                .and_then(|rest| rest.strip_suffix(')'))
                == Some(name);
            if is_it { line.block.as_deref() } else { None }
        })
    }

    fn gather(
        &mut self,
        lines: &'a [Line<'a>],
        partly: bool,
        snippets: usize,
        out: &mut Gathered,
    ) -> Result<(), Refused> {
        for line in lines {
            self.looked_at += 1;
            if self.looked_at > MOST_LINES {
                return Err(Refused::Broken);
            }
            let matched = line
                .words
                .get(1)
                .is_some_and(|word| is_matcher(word) && *word != "*");
            match line.first() {
                "import" => {
                    let name = line.words.get(1).copied().unwrap_or_default();
                    if name == "bottleship_gate" {
                        out.sign_in = Some(SignIn::Bottleship);
                    } else if name.starts_with("bottleship_") {
                        // Bottleship's own lines: no sign-in in them.
                    } else if let Some(inner) =
                        self.snippet(name).filter(|_| snippets < SNIPPETS_DEEP)
                    {
                        self.gather(inner, partly, snippets + 1, out)?;
                    } else {
                        out.elsewhere = true;
                    }
                }
                "forward_auth" => {
                    out.sign_in.get_or_insert_with(|| asked(line));
                }
                "basic_auth" | "basicauth" => {
                    out.sign_in.get_or_insert(SignIn::Password);
                }
                "authenticate" | "authorize" => {
                    out.sign_in.get_or_insert(SignIn::Other);
                }
                "reverse_proxy" => {
                    if line
                        .inside()
                        .iter()
                        .any(|inner| inner.first() == "handle_response")
                    {
                        out.sign_in.get_or_insert_with(|| asked(line));
                        continue;
                    }
                    let to = line
                        .words
                        .iter()
                        .skip(1)
                        .find(|word| !is_matcher(word))
                        .or_else(|| {
                            let to = line.inside().iter().find(|inner| inner.first() == "to")?;
                            to.words.get(1)
                        });
                    let some_paths = partly || matched;
                    if let Some(to) = to.filter(|to| !to.contains('@'))
                        && (out.to.is_none() || (out.partly && !some_paths))
                    {
                        out.to = Some(shortened(to));
                        out.partly = some_paths;
                    }
                }
                "file_server" => out.files = true,
                "handle" | "handle_path" | "route" => {
                    self.gather(line.inside(), partly || matched, snippets, out)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl<'a> Reader<'a> {
    /// How Bottleship's line could go into `body`, the app's own block.
    /// `shared`: a sign-in outside it stands before other apps too.
    fn switch(
        &self,
        body: &[Line<'a>],
        opens: usize,
        sign_in: SignIn,
        shared: bool,
    ) -> Option<Switch> {
        match sign_in {
            SignIn::None => Some(Switch::After(opens)),
            SignIn::Organizr(_) if !shared => {
                let is_organizr = |line: &Line<'_>| matches!(asked(line), SignIn::Organizr(_));
                let mut found = body.iter().filter(|line| match line.first() {
                    "forward_auth" | "reverse_proxy" => is_organizr(line),
                    // A snippet with more in it than the sign-in must stay.
                    "import" => line
                        .words
                        .get(1)
                        .and_then(|name| self.snippet(name))
                        .is_some_and(|inner| matches!(inner, [only] if is_organizr(only))),
                    _ => false,
                });
                match (found.next(), found.next()) {
                    (Some(line), None) => Some(Switch::Replace(line.number, line.end)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// The Caddyfile with Bottleship's sign-in before each of `addresses`, in
/// place of Organizr's. `None` if any of them can't be done surely: the new
/// file is read again, and must differ in nothing but their sign-in.
pub fn switched(text: &str, own: &str, addresses: &[String]) -> Option<String> {
    if addresses.is_empty() {
        return None;
    }
    let before = read(text, own).ok()?;
    let mut edits: Vec<Switch> = Vec::new();
    for address in addresses {
        let site = before.sites.iter().find(|site| site.address == *address)?;
        if !site.can_switch() {
            return None;
        }
        edits.push(site.switch?);
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    // From the bottom up, so the numbers above stay right.
    edits.sort_by_key(|edit| match edit {
        Switch::Replace(from, _) => std::cmp::Reverse(*from),
        Switch::After(line) => std::cmp::Reverse(*line),
    });
    let indent = |line: &str| -> String {
        line.chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    };
    for edit in edits {
        let (from, to, space) = match edit {
            Switch::Replace(from, to) => (from - 1, to, indent(lines.get(from - 1)?)),
            Switch::After(line) => (line, line, [&indent(lines.get(line - 1)?), "\t"].concat()),
        };
        let end = if lines.get(from.max(1) - 1)?.ends_with('\r') {
            "\r"
        } else {
            ""
        };
        let new = [&space, "import bottleship_gate", end].concat();
        if to > lines.len() || from > to {
            return None;
        }
        lines.splice(from..to, [new]);
    }
    let after = lines.join("\n");
    let now = read(&after, own).ok()?;
    let same = now.sites.len() == before.sites.len()
        && now.left.len() == before.left.len()
        && now.sites.iter().zip(&before.sites).all(|(now, before)| {
            let switched = addresses.contains(&before.address);
            now.address == before.address
                && now.to == before.to
                && now.sign_in
                    == if switched {
                        SignIn::Bottleship
                    } else {
                        before.sign_in
                    }
        });
    same.then_some(after)
}

impl Gathered {
    fn sign_in(&self) -> SignIn {
        match self.sign_in {
            Some(sign_in) => sign_in,
            None if self.elsewhere => SignIn::Unknown,
            None => SignIn::None,
        }
    }
    fn shows_something(&self) -> bool {
        self.to.is_some() || self.files
    }
}

/// Enough of a word to find it by, without control characters.
fn shortened(word: &str) -> String {
    word.chars().filter(|c| !c.is_control()).take(120).collect()
}

/// `https://sonarr.example.com:443` as a name, or why it can't be one.
fn name_of(written: &str) -> Result<String, Why> {
    if written.contains('{') {
        return Err(Why::Variable);
    }
    if written.contains('*') {
        return Err(Why::Wildcard);
    }
    let bare = written
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let bare = bare.split('/').next().unwrap_or_default();
    let bare = bare.trim_end_matches(":443").trim_end_matches(":80");
    check_address(bare, None).map_err(|_| Why::NotAName)
}

/// The names a block's `@name host ...` lines match.
fn matchers<'a>(inside: &'a [Line<'a>]) -> Vec<(&'a str, Vec<&'a str>)> {
    inside
        .iter()
        .filter(|line| line.first().starts_with('@'))
        .filter_map(|line| {
            let hosts: Vec<&str> = if line.words.get(1) == Some(&"host") {
                line.words.iter().skip(2).copied().collect()
            } else {
                line.inside()
                    .iter()
                    .filter(|inner| inner.first() == "host")
                    .flat_map(|inner| inner.words.iter().skip(1).copied())
                    .collect()
            };
            (!hosts.is_empty()).then(|| (line.first(), hosts))
        })
        .collect()
}

impl File {
    fn add(&mut self, address: String, found: &Gathered, line: usize, switch: Option<Switch>) {
        if self.sites.iter().any(|site| site.address == address) {
            return;
        }
        if self.sites.len() >= MAX_SITES {
            self.leave(line, &address, Why::TooMany);
            return;
        }
        self.sites.push(Site {
            address,
            to: found.to.clone(),
            sign_in: found.sign_in(),
            line,
            switch,
        });
    }
    fn leave(&mut self, line: usize, what: &str, why: Why) {
        if self.left.len() < MAX_SITES {
            self.left.push(Left {
                line,
                what: shortened(what),
                why,
            });
        }
    }
}

/// Reads a Caddyfile's sites. `own`: where Bottleship itself answers, as
/// Caddy reaches it; a site going there is Bottleship, not an app.
pub fn read(text: &str, own: &str) -> Result<File, Refused> {
    if text.len() > MAX_BYTES {
        return Err(Refused::TooBig);
    }
    let tokens = tokens(text.trim_start_matches('\u{feff}'));
    let mut top = lines(&tokens, &mut 0, 0)?;
    let mut bare = false;
    // One site may be written without brackets: its address, then its lines.
    if top.first().is_some_and(|line| {
        line.block.is_none() && line.first() != "import" && !line.words.is_empty()
    }) && top.len() > 1
        && top
            .iter()
            .skip(1)
            .any(|line| line.first() == "reverse_proxy" || line.first() == "file_server")
    {
        let body = top.split_off(1);
        if let Some(first) = top.first_mut() {
            first.block = Some(body);
            bare = true;
        }
    }
    let mut reader = Reader {
        top: &top,
        looked_at: 0,
    };
    let mut file = File::default();
    for line in &top {
        if line.first() == "import" {
            let name = line.words.get(1).copied().unwrap_or_default();
            if !name.contains("/bottleship/") {
                file.leave(line.number, name, Why::OtherFile);
            }
            continue;
        }
        // The options at the top, and snippets.
        if line.words.is_empty()
            || line.first().starts_with('(')
            || line.first().starts_with("&(")
            || line.block.is_none()
        {
            continue;
        }
        let written: Vec<&str> = line
            .words
            .iter()
            .flat_map(|word| word.split(','))
            .filter(|word| !word.is_empty())
            .collect();
        let inside = line.inside();
        let mut whole = Gathered::default();
        // What stands before every app of the block: all but the handles.
        let shared: Vec<&Line<'_>> = inside.iter().collect();
        for shared in shared {
            if !matches!(
                shared.first(),
                "handle" | "handle_path" | "route" | "reverse_proxy"
            ) {
                reader.gather(std::slice::from_ref(shared), false, 0, &mut whole)?;
            }
        }
        // An app in each `handle @name`, as in one wildcard block.
        let named = matchers(inside);
        let mut apps = 0;
        for (matcher, hosts) in &named {
            let mut found = Gathered {
                sign_in: whole.sign_in,
                elsewhere: whole.elsewhere,
                ..Gathered::default()
            };
            let mut at = line.number;
            let mut blocks: Vec<&Line<'_>> = Vec::new();
            for inner in inside
                .iter()
                .filter(|inner| inner.words.get(1) == Some(matcher))
            {
                at = inner.number;
                let body = if matches!(inner.first(), "handle" | "handle_path" | "route") {
                    blocks.push(inner);
                    inner.inside()
                } else {
                    std::slice::from_ref(inner)
                };
                reader.gather(body, false, 0, &mut found)?;
            }
            if !found.shows_something() {
                continue;
            }
            apps += 1;
            if found.to.as_deref() == Some(own) {
                continue;
            }
            match hosts.iter().map(|host| name_of(host)).find_map(Result::ok) {
                Some(address) => {
                    let shared = whole.sign_in.is_some() || whole.elsewhere;
                    let switch = match blocks[..] {
                        [only] if !found.elsewhere => {
                            reader.switch(only.inside(), only.opens, found.sign_in(), shared)
                        }
                        _ => None,
                    };
                    file.add(address, &found, at, switch);
                }
                None => {
                    let host = hosts.first().copied().unwrap_or_default();
                    file.leave(at, host, name_of(host).err().unwrap_or(Why::NotAName));
                }
            }
        }
        let mut found = Gathered::default();
        for inner in inside {
            let for_a_name = inner
                .words
                .get(1)
                .is_some_and(|word| named.iter().any(|(matcher, _)| matcher == word));
            if !for_a_name {
                reader.gather(std::slice::from_ref(inner), false, 0, &mut found)?;
            }
        }
        if found.to.as_deref() == Some(own) {
            continue;
        }
        let first = written.first().copied().unwrap_or_default();
        // The first usable address: the rest are the same site again.
        match written
            .iter()
            .map(|word| name_of(word))
            .find_map(Result::ok)
        {
            Some(address) if found.shows_something() => {
                // A block without brackets, or one that holds other apps too,
                // is the owner's to change.
                let switch = if bare || apps > 0 || found.elsewhere {
                    None
                } else {
                    reader.switch(inside, line.opens, found.sign_in(), false)
                };
                file.add(address, &found, line.number, switch);
            }
            Some(_) if apps > 0 => {}
            Some(address) if found.elsewhere => file.leave(line.number, &address, Why::OtherFile),
            Some(address) => file.leave(line.number, &address, Why::NoApp),
            None if apps > 0 && !found.shows_something() => {}
            None => file.leave(
                line.number,
                first,
                name_of(first).err().unwrap_or(Why::NotAName),
            ),
        }
    }
    if file.sites.is_empty() && file.left.is_empty() {
        return Err(Refused::NotACaddyfile);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const OWN: &str = "localhost:8585";

    fn site(file: &File, address: &str) -> Site {
        let found = file.sites.iter().find(|site| site.address == address);
        assert!(found.is_some(), "{address} in {file:?}");
        found.unwrap().clone()
    }

    const PLAIN: &str = r#"
{
	email me@example.com
}
(organizr) {
	forward_auth organizr:80 {
		uri /api/v2/auth/{args[0]}
	}
}
(admin_only) {
	forward_auth organizr:80 {
		uri /api/v2/auth/1
	}
}
import /etc/caddy/bottleship/*.caddy
import sites/*.caddy

https://sonarr.example.com:443, tv.example.com {
	import admin_only
	reverse_proxy 192.0.2.10:8989 {
		header_up X-Api-Key "very-secret-key"
	}
}
requests.example.com {
	forward_auth organizr:80 {
		uri /api/v2/auth?group=4
	}
	reverse_proxy /api/* seerr:5055
	reverse_proxy seerr-web:3000
}
watch.example.com {
	import bottleship_gate
	reverse_proxy jellyfin:8096
}
photos.example.com {
	basic_auth {
		me $2a$14$averysecrethash
	}
	reverse_proxy {
		to immich:2283
	}
}
files.example.com {
	root * /srv/files
	file_server browse
}
far.example.com {
	import from_elsewhere
	reverse_proxy far:80
}
old.example.com {
	redir https://new.example.com{uri}
}
me.example.com {
	reverse_proxy localhost:8585
}
{$DOMAIN} {
	reverse_proxy x:1
}
:8080 {
	respond "hello"
}
"#;

    #[test]
    fn each_site_comes_with_where_it_goes_and_its_sign_in() {
        let file = read(PLAIN, OWN).unwrap();
        let sonarr = site(&file, "sonarr.example.com");
        assert_eq!(sonarr.to.as_deref(), Some("192.0.2.10:8989"));
        assert_eq!(sonarr.sign_in, SignIn::Organizr(Some(1)));
        // The second address is the same site.
        assert!(
            !file
                .sites
                .iter()
                .any(|site| site.address == "tv.example.com")
        );
        let requests = site(&file, "requests.example.com");
        assert_eq!(requests.to.as_deref(), Some("seerr-web:3000"));
        assert_eq!(requests.sign_in, SignIn::Organizr(Some(4)));
        assert_eq!(site(&file, "watch.example.com").sign_in, SignIn::Bottleship);
        let photos = site(&file, "photos.example.com");
        assert_eq!(photos.sign_in, SignIn::Password);
        assert_eq!(photos.to.as_deref(), Some("immich:2283"));
        let files = site(&file, "files.example.com");
        assert_eq!((files.to, files.sign_in), (None, SignIn::None));
        // Lines from a file it doesn't have: it says it can't tell.
        assert_eq!(site(&file, "far.example.com").sign_in, SignIn::Unknown);
        // Bottleship itself is no app.
        assert!(!format!("{file:?}").contains("me.example.com"));
    }

    #[test]
    fn what_is_left_out_is_said_and_no_secret_is_kept() {
        let file = read(PLAIN, OWN).unwrap();
        let why = |what: &str| file.left.iter().find(|left| left.what == what).unwrap().why;
        assert_eq!(why("old.example.com"), Why::NoApp);
        assert_eq!(why("{$DOMAIN}"), Why::Variable);
        assert_eq!(why(":8080"), Why::NotAName);
        assert_eq!(why("sites/*.caddy"), Why::OtherFile);
        assert_eq!(file.left.len(), 4);
        let all = format!("{file:?}");
        assert!(!all.contains("secret") && !all.contains("email"), "{all}");
    }

    #[test]
    fn one_wildcard_block_gives_each_of_its_apps() {
        let file = read(
            r#"*.example.com {
	tls { dns cloudflare {env.TOKEN} }
	@sonarr host sonarr.example.com
	handle @sonarr {
		forward_auth authelia:9091 {
			uri /api/authz/forward-auth
		}
		reverse_proxy sonarr:8989
	}
	@radarr {
		host radarr.example.com
	}
	reverse_proxy @radarr radarr:7878
	handle {
		abort
	}
}
*.other.example {
	respond 404
}"#,
            OWN,
        )
        .unwrap();
        assert_eq!(file.sites.len(), 2);
        assert_eq!(site(&file, "sonarr.example.com").sign_in, SignIn::Authelia);
        assert_eq!(site(&file, "sonarr.example.com").line, 4);
        let radarr = site(&file, "radarr.example.com");
        assert_eq!(radarr.to.as_deref(), Some("radarr:7878"));
        assert_eq!(radarr.sign_in, SignIn::None);
        assert_eq!(file.left.len(), 1);
        assert_eq!(file.left[0].why, Why::Wildcard);
    }

    #[test]
    fn a_sign_in_before_the_whole_block_is_before_each_app() {
        let file = read(
            "*.example.com {\n\tforward_auth organizr {\n\t\turi /api/v2/auth/2\n\t}\n\t@a host a.example.com\n\thandle @a {\n\t\treverse_proxy a:1\n\t}\n}",
            OWN,
        )
        .unwrap();
        let a = site(&file, "a.example.com");
        assert_eq!(a.sign_in, SignIn::Organizr(Some(2)));
        assert_eq!(
            a.sign_in.first_access(),
            Access::RankAndAbove(Rank::SuperUser)
        );
    }

    #[test]
    fn switching_changes_only_the_sign_in_lines() {
        let all = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_string())
                .collect::<Vec<_>>()
        };
        let after = switched(
            PLAIN,
            OWN,
            &all(&[
                "sonarr.example.com",
                "requests.example.com",
                "files.example.com",
            ]),
        )
        .unwrap();
        assert!(after.contains(
            "tv.example.com {\n\timport bottleship_gate\n\treverse_proxy 192.0.2.10:8989 {"
        ));
        assert!(
            after.contains(
                "requests.example.com {\n\timport bottleship_gate\n\treverse_proxy /api/*"
            )
        );
        assert!(after.contains("files.example.com {\n\timport bottleship_gate\n\troot"));
        // Everything else is there as it was.
        assert!(after.contains("(admin_only) {") && after.contains("very-secret-key"));
        assert_eq!(after.lines().count(), PLAIN.lines().count() - 1);
        // Another service's sign-in, and one it can't see, are left alone.
        for name in [
            "photos.example.com",
            "far.example.com",
            "watch.example.com",
            "gone.example.com",
        ] {
            assert_eq!(switched(PLAIN, OWN, &all(&[name])), None, "{name}");
        }
    }

    #[test]
    fn switching_keeps_out_of_what_is_shared() {
        let own_handle = "*.example.com {\r\n\t@a host a.example.com\r\n\thandle @a {\r\n\t\tforward_auth o {\r\n\t\t\turi /api/v2/auth/1\r\n\t\t}\r\n\t\treverse_proxy a:1\r\n\t}\r\n}\r\n";
        let a = ["a.example.com".to_string()];
        let after = switched(own_handle, OWN, &a).unwrap();
        assert!(
            after.contains("handle @a {\r\n\t\timport bottleship_gate\r\n\t\treverse_proxy"),
            "{after:?}"
        );
        // One sign-in before the whole block, a snippet that does more, and a
        // block on one line: by hand.
        for text in [
            "*.example.com {\n\tforward_auth o {\n\t\turi /api/v2/auth/1\n\t}\n\t@a host a.example.com\n\thandle @a {\n\t\treverse_proxy a:1\n\t}\n}",
            "(s) {\n\tencode gzip\n\tforward_auth o {\n\t\turi /api/v2/auth/1\n\t}\n}\na.example.com {\n\timport s\n\treverse_proxy a:1\n}",
            "a.example.com\nreverse_proxy a:1",
        ] {
            assert_eq!(switched(text, OWN, &a), None, "{text}");
        }
    }

    #[test]
    fn a_single_site_needs_no_brackets() {
        let file = read("notes.example.com\n\nreverse_proxy notes:80\n", OWN).unwrap();
        assert_eq!(
            site(&file, "notes.example.com").to.as_deref(),
            Some("notes:80")
        );
    }

    #[test]
    fn who_may_open_it_starts_careful() {
        for (sign_in, access) in [
            (SignIn::None, Access::Admins),
            (SignIn::Unknown, Access::Admins),
            (SignIn::Organizr(None), Access::Admins),
            (SignIn::Organizr(Some(0)), Access::Admins),
            (SignIn::Organizr(Some(1)), Access::Admins),
            (SignIn::Organizr(Some(4)), Access::SignedIn),
            (SignIn::Organizr(Some(998)), Access::SignedIn),
            // A guest is anyone: never opened to the world by itself.
            (SignIn::Organizr(Some(999)), Access::Admins),
        ] {
            assert_eq!(sign_in.first_access(), access, "{sign_in:?}");
        }
    }

    #[test]
    fn broken_and_hostile_files_are_refused() {
        assert_eq!(read("a.example.com {", OWN), Err(Refused::Broken));
        assert_eq!(read("}", OWN), Err(Refused::Broken));
        assert_eq!(read("", OWN), Err(Refused::NotACaddyfile));
        assert_eq!(read("hello there", OWN), Err(Refused::NotACaddyfile));
        assert_eq!(read(&"a {\n".repeat(200), OWN), Err(Refused::Broken));
        assert_eq!(read(&" ".repeat(MAX_BYTES + 1), OWN), Err(Refused::TooBig));
        // A snippet that brings in itself ends, and many that double are cut.
        assert!(
            read(
                "(a) {\n\timport a\n}\nx.example.com {\n\timport a\n\treverse_proxy x:1\n}",
                OWN
            )
            .is_ok()
        );
        let twice = "\timport a\n".repeat(200);
        let bomb = format!("(a) {{\n{twice}}}\nx.example.com {{\n{twice}}}");
        assert_eq!(read(&bomb, OWN), Err(Refused::Broken));
    }
}
