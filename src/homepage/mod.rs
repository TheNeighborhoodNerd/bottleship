//! Reading Homepage's `services.yaml` (step 42, `s42`, `f72`), for the
//! import: groups of services, each with a name, a link and an icon. Only
//! read in memory; nothing here saves anything. Homarr's and Organizr's
//! files (step 45f, `f141`) are read in [`homarr`] and [`organizr`] into the
//! same list; [`read_any`] tells the three apart.
//!
//! Before the YAML is turned into a tree, its events are scanned once:
//! aliases (which the library copies in full, so a small "billion laughs"
//! file could take all memory), deep nesting (whose tree would overflow the
//! stack when dropped) and very many events are refused (review,
//! 2026-11-18).

pub mod homarr;
pub mod homarr_db;
pub mod homarr_plan;
pub mod homarr_write;
pub mod organizr;

use yaml_rust2::parser::{Event, Parser};

use crate::dashboards::TileAccess;
use yaml_rust2::{Yaml, YamlLoader};

/// The biggest file read.
pub const MAX_BYTES: usize = 256 * 1024;
/// The most services listed.
pub const MAX_SERVICES: usize = 300;
/// How deep groups may nest.
const MAX_GROUP_DEPTH: usize = 4;
/// How deep the YAML may nest at all (a real file with widgets: about 15).
const MAX_YAML_DEPTH: usize = 32;
/// The most YAML events read.
const MAX_EVENTS: usize = 100_000;
/// Names and groups are cut to what a tile keeps.
const NAME_MAX: usize = 60;
/// Links and icon names are cut to these.
const HREF_MAX: usize = 500;
const ICON_MAX: usize = 200;

/// Which app's file was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Homepage,
    Homarr,
    Organizr,
}

/// One service found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its group, with nested groups joined by " / ".
    pub group: String,
    pub name: String,
    pub href: String,
    pub icon: String,
    /// Why it can't be imported, if it can't.
    pub skipped: Option<Skipped>,
    /// Who may see its tile: Organizr's tabs limited to some of its groups
    /// keep that limit; everything else is "whoever sees the dashboard".
    pub access: TileAccess,
    /// Its one-line description, as plain words ("" when it has none).
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skipped {
    /// No `href`, or not an `http://` / `https://` one.
    NoLink,
    /// A link Bottleship refuses for a tile (a password in it, a bad port,
    /// Bottleship's own back rooms…).
    LinkRefused,
    /// The link uses a Homepage variable (`{{HOMEPAGE_VAR_…}}`).
    Variable,
    /// The link holds a name or password (`http://user:pass@host`).
    Password,
    /// The link holds a key or token in its query (`?apikey=…`), which
    /// everyone who sees the tile could read.
    Key,
}

/// Why the file couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    TooBig,
    NotYaml,
    /// YAML or JSON, but not shaped like any of the files read.
    NotServices,
    /// It uses YAML anchors and aliases (`&name`, `*name`).
    Aliases,
    /// Nested deeper, or longer, than any services file.
    TooDeep,
}

/// Scans the events once, before any tree is built.
pub(crate) fn prescan(text: &str) -> Result<(), Refused> {
    let mut parser = Parser::new_from_str(text);
    let (mut depth, mut events) = (0usize, 0usize);
    loop {
        let (event, _) = parser.next_token().map_err(|_| Refused::NotYaml)?;
        events += 1;
        if events > MAX_EVENTS {
            return Err(Refused::TooDeep);
        }
        match event {
            Event::Alias(_) => return Err(Refused::Aliases),
            Event::SequenceStart(..) | Event::MappingStart(..) => {
                depth += 1;
                if depth > MAX_YAML_DEPTH {
                    return Err(Refused::TooDeep);
                }
            }
            Event::SequenceEnd | Event::MappingEnd => depth = depth.saturating_sub(1),
            Event::StreamEnd => return Ok(()),
            _ => {}
        }
    }
}

fn text(value: &Yaml, max: usize) -> String {
    let raw = match value {
        Yaml::String(text) | Yaml::Real(text) => text.clone(),
        Yaml::Integer(number) => number.to_string(),
        Yaml::Boolean(flag) => flag.to_string(),
        _ => String::new(),
    };
    tidy(&raw, max)
}

/// Trimmed, without control characters, cut to `max` characters.
fn tidy(raw: &str, max: usize) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

/// One app found in a JSON file, with its link judged.
fn found(group: &str, name: &str, href: &str, icon: &str) -> Found {
    let (href, skipped) = link(&tidy(href, HREF_MAX));
    Found {
        group: tidy(group, NAME_MAX),
        name: tidy(name, NAME_MAX),
        skipped,
        href,
        icon: tidy(icon, ICON_MAX),
        access: TileAccess::Same,
        description: String::new(),
    }
}

/// The characters HTML writes as codes, as themselves. One pass: `&amp;lt;`
/// is `&lt;`.
pub(crate) fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'all: while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        for (code, character) in [
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&#039;", "'"),
            ("&#39;", "'"),
            ("&apos;", "'"),
            ("&nbsp;", " "),
        ] {
            if let Some(after) = rest.strip_prefix(code) {
                out.push_str(character);
                rest = after;
                continue 'all;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

/// Whether a link starts with `http://` or `https://`.
fn is_web(href: &str) -> bool {
    let lower = href.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// A text field of a JSON object, or "" (a number as its digits).
fn json_text(value: &serde_json::Value, key: &str) -> String {
    match value.get(key) {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// Whether a link can be a tile's: the same check as a typed one, and
/// none holding a password or key. Returns the link as the table may show
/// it (any password or key replaced by "…": the table never shows one).
fn link(href: &str) -> (String, Option<Skipped>) {
    if href.contains("{{HOMEPAGE_") {
        return (href.to_string(), Some(Skipped::Variable));
    }
    if !is_web(href) {
        return (href.to_string(), Some(Skipped::NoLink));
    }
    let (shown, password, key) = hide_secrets(href);
    let skipped = if password {
        Some(Skipped::Password)
    } else if key {
        Some(Skipped::Key)
    } else {
        crate::dashboards::check_address(href)
            .err()
            .map(|_| Skipped::LinkRefused)
    };
    (shown, skipped)
}

/// Query names that hold a key or password, by what they contain.
const SECRET_NAMES: [&str; 6] = ["key", "token", "pass", "secret", "auth", "sig"];

/// A web link with its `user:password@` and the values of key-like query
/// (or `#…`) parameters replaced by "…", and whether each was there.
fn hide_secrets(href: &str) -> (String, bool, bool) {
    let after_scheme = href.find("://").map_or(0, |at| at + 3);
    let (scheme, rest) = href.split_at(after_scheme);
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    let mut shown = scheme.to_string();
    let password = match authority.rfind('@') {
        Some(at) => {
            shown.push('…');
            shown.push_str(authority.get(at..).unwrap_or(""));
            true
        }
        None => {
            shown.push_str(authority);
            false
        }
    };
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let (path, parameters) = tail.split_at(path_end);
    shown.push_str(path);
    let mut key = false;
    for piece in parameters.split_inclusive(['?', '&', ';', '#']) {
        let body = piece.trim_end_matches(['?', '&', ';', '#']);
        let separator = piece.get(body.len()..).unwrap_or("");
        match body.split_once('=') {
            Some((name, value))
                if !value.is_empty()
                    && SECRET_NAMES
                        .iter()
                        .any(|secret| name.to_ascii_lowercase().contains(secret)) =>
            {
                key = true;
                shown.push_str(name);
                shown.push_str("=…");
                shown.push_str(separator);
            }
            _ => shown.push_str(piece),
        }
    }
    (shown, password, key)
}

/// The single key and value of a one-entry map (`- Name: {...}`).
fn single(entry: &Yaml) -> Option<(String, &Yaml)> {
    let hash = entry.as_hash()?;
    if hash.len() != 1 {
        return None;
    }
    let (key, value) = hash.iter().next()?;
    Some((text(key, NAME_MAX), value))
}

/// Reads a group's list: its own services first, then the groups inside it
/// (so a heading isn't repeated).
fn read_group(group: &str, items: &[Yaml], depth: usize, found: &mut Vec<Found>) {
    let mut nested = Vec::new();
    for item in items {
        if found.len() >= MAX_SERVICES {
            return;
        }
        let Some((name, value)) = single(item) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        match value {
            Yaml::Array(inner) if depth < MAX_GROUP_DEPTH => nested.push((name, inner)),
            Yaml::Hash(fields) => {
                let field = |key: &str, max: usize| {
                    fields
                        .get(&Yaml::String(key.to_string()))
                        .map(|value| text(value, max))
                        .unwrap_or_default()
                };
                let (href, skipped) = link(&field("href", HREF_MAX));
                found.push(Found {
                    group: group.chars().take(NAME_MAX).collect(),
                    skipped,
                    name,
                    href,
                    icon: field("icon", ICON_MAX),
                    access: TileAccess::Same,
                    description: tidy(
                        &field("description", crate::dashboards::MAX_DESCRIPTION_CHARS * 2),
                        crate::dashboards::MAX_DESCRIPTION_CHARS,
                    ),
                });
            }
            _ => {}
        }
    }
    for (name, inner) in nested {
        let inside = [group, " / ", name.as_str()].concat();
        read_group(&inside, inner, depth + 1, found);
    }
}

/// Reads a `services.yaml`.
pub fn read(bytes: &[u8]) -> Result<Vec<Found>, Refused> {
    if bytes.len() > MAX_BYTES {
        return Err(Refused::TooBig);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Refused::NotYaml)?;
    prescan(text)?;
    let documents = YamlLoader::load_from_str(text).map_err(|_| Refused::NotYaml)?;
    let groups = documents
        .first()
        .and_then(Yaml::as_vec)
        .ok_or(Refused::NotServices)?;
    let mut found = Vec::new();
    for group in groups {
        let Some((name, value)) = single(group) else {
            continue;
        };
        if let Yaml::Array(items) = value {
            read_group(&name, items, 1, &mut found);
        }
    }
    if found.is_empty() {
        return Err(Refused::NotServices);
    }
    Ok(found)
}

/// Reads an upload from any of the three: Homarr's or Organizr's JSON when
/// it starts like JSON and is JSON, else Homepage's YAML.
pub fn read_any(bytes: &[u8]) -> Result<(Source, Vec<Found>), Refused> {
    if bytes.len() > MAX_BYTES {
        return Err(Refused::TooBig);
    }
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let starts_like_json = matches!(
        body.iter().find(|byte| !byte.is_ascii_whitespace()),
        Some(b'{' | b'[')
    );
    if starts_like_json {
        // serde_json refuses nesting past 128 levels, so a deep file can't
        // overflow the stack. That holds from serde_json 1.0.157 on
        // (RUSTSEC-2026-0650): keep Cargo.lock at or above it. Not JSON after
        // all: YAML's flow style, below.
        // JSON shaped like neither: a services.yaml written in JSON,
        // which is YAML too.
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(body)
            && let Some(read) = read_json(&value)
        {
            return read;
        }
    }
    read(bytes).map(|found| (Source::Homepage, found))
}

/// Tells Organizr's tabs from Homarr's files by their shape, or `None` if
/// it's neither.
fn read_json(value: &serde_json::Value) -> Option<Result<(Source, Vec<Found>), Refused>> {
    let (source, mut found) = organizr::read(value)
        .map(|found| (Source::Organizr, found))
        .or_else(|| homarr::read(value).map(|found| (Source::Homarr, found)))?;
    if found.is_empty() {
        return Some(Err(Refused::NotServices));
    }
    // Apps with no group first, above every heading, so none lands under
    // another group's heading. Stable: the file's order otherwise.
    found.sort_by_key(|item| !item.group.is_empty());
    Some(Ok((source, found)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn each_file_is_told_apart() {
        let yaml = read_any(b"- Media:\n    - Plex:\n        href: http://plex.lan\n").unwrap();
        assert_eq!(yaml.0, Source::Homepage);
        let flow = read_any(b"[{Media: [{Plex: {href: http://plex.lan}}]}]").unwrap();
        assert_eq!(flow.0, Source::Homepage, "YAML flow style isn't JSON");
        let homarr = read_any(br#"[{"name":"Plex","href":"http://plex.lan","iconUrl":""}]"#);
        assert_eq!(homarr.unwrap().0, Source::Homarr);
        let organizr = read_any(
            br#"{"response":{"data":{"tabs":[{"name":"Plex","url":"http://plex.lan","type":1}],"categories":[]}}}"#,
        );
        assert_eq!(organizr.unwrap().0, Source::Organizr);
        let strict = read_any(br#"[{"Media": [{"Plex": {"href": "http://plex.lan"}}]}]"#);
        assert_eq!(
            strict.unwrap().0,
            Source::Homepage,
            "a services.yaml in JSON"
        );
        assert_eq!(read_any(b"{}"), Err(Refused::NotServices));
        assert_eq!(read_any(br#"{"a": [1, 2]}"#), Err(Refused::NotServices));
        assert_eq!(read_any(b"[]"), Err(Refused::NotServices));
        assert_eq!(read_any(&vec![b' '; MAX_BYTES + 1]), Err(Refused::TooBig));
        let deep = "[".repeat(5000) + &"]".repeat(5000);
        assert!(read_any(deep.as_bytes()).is_err());
    }

    const SERVICES: &str = r#"
# A Homepage file as people write them.
- Media:
    - Jellyfin:
        icon: jellyfin.png
        href: http://jellyfin.lan:8096
        description: Films and shows
        widget:
          type: jellyfin
          url: http://jellyfin:8096
          key: secretkey
    - Films:
        - Radarr:
            href: http://radarr.lan:7878
            icon: si-radarr
    - Plex:
        icon: plex.png
        href: https://plex.example.com
- Infrastructure:
    - Router:
        href: javascript:alert(1)
    - Notes:
        description: no link at all
    - Secret:
        href: http://user:pw@nas.lan
    - Templated:
        href: "{{HOMEPAGE_VAR_GRAFANA}}"
    - true:
        href: http://booleans.lan
"#;

    /// #528: each service's description comes across as one line of words.
    #[test]
    fn a_homepage_file_keeps_each_services_description() {
        let found = read(SERVICES.as_bytes()).unwrap();
        let of = |name: &str| {
            found
                .iter()
                .find(|f| f.name == name)
                .map(|f| f.description.as_str())
        };
        assert_eq!(of("Jellyfin"), Some("Films and shows"));
        assert_eq!(of("Plex"), Some(""));
        assert_eq!(of("Notes"), Some("no link at all"));
    }

    #[test]
    fn a_homepage_file_is_read_with_its_groups() {
        let found = read(SERVICES.as_bytes()).unwrap();
        let names: Vec<(&str, &str)> = found
            .iter()
            .map(|f| (f.group.as_str(), f.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("Media", "Jellyfin"),
                ("Media", "Plex"),
                ("Media / Films", "Radarr"),
                ("Infrastructure", "Router"),
                ("Infrastructure", "Notes"),
                ("Infrastructure", "Secret"),
                ("Infrastructure", "Templated"),
                ("Infrastructure", "true"),
            ]
        );
        assert_eq!(found[0].href, "http://jellyfin.lan:8096");
        assert_eq!(found[0].icon, "jellyfin.png");
        assert_eq!(found[0].skipped, None);
        assert_eq!(found[3].skipped, Some(Skipped::NoLink));
        assert_eq!(found[4].skipped, Some(Skipped::NoLink));
        assert_eq!(found[5].skipped, Some(Skipped::Password));
        assert_eq!(
            found[5].href, "http://…@nas.lan",
            "the password isn't shown"
        );
        assert_eq!(found[6].skipped, Some(Skipped::Variable));
        assert_eq!(found[7].skipped, None);
    }

    #[test]
    fn passwords_and_keys_in_links_are_refused_and_hidden() {
        let check = |href: &str| link(href);
        assert_eq!(
            check("http://user:pass@nas.lan:5000/x"),
            (
                "http://…@nas.lan:5000/x".to_string(),
                Some(Skipped::Password)
            )
        );
        assert_eq!(
            check("https://a.lan/feed?ApiKey=abc&page=2#token=xyz"),
            (
                "https://a.lan/feed?ApiKey=…&page=2#token=…".to_string(),
                Some(Skipped::Key)
            )
        );
        assert_eq!(
            check("http://a.lan/?x-plex-token=abc"),
            (
                "http://a.lan/?x-plex-token=…".to_string(),
                Some(Skipped::Key)
            )
        );
        // Ordinary links are shown as they are and go in.
        for href in [
            "http://a.lan/web/?page=2&sort=name",
            "https://b.lan:8443/#/home",
            "http://c.lan?key=",
        ] {
            assert_eq!(check(href), (href.to_string(), None));
        }
        // An @ after the host is part of the path, not a password.
        assert_eq!(check("http://a.lan/@me").1, None);
        assert_eq!(
            check("http://a.lan@"),
            ("http://…@".to_string(), Some(Skipped::Password))
        );
    }

    #[test]
    fn other_files_are_refused() {
        assert_eq!(read(b"just: a map"), Err(Refused::NotServices));
        assert_eq!(read(b"- [unclosed"), Err(Refused::NotYaml));
        assert_eq!(read(&vec![b'#'; MAX_BYTES + 1]), Err(Refused::TooBig));
        assert_eq!(read(b"[]"), Err(Refused::NotServices));
    }

    #[test]
    fn a_billion_laughs_is_refused_before_it_grows() {
        // Nine levels of nine: hundreds of millions of nodes if expanded.
        let mut bomb = String::from("- a0: &a0 [x, x, x, x, x, x, x, x, x]\n");
        for level in 1..9 {
            let previous = format!("*a{}", level - 1);
            let list = vec![previous; 9].join(", ");
            bomb.push_str(&format!("- a{level}: &a{level} [{list}]\n"));
        }
        assert_eq!(read(bomb.as_bytes()), Err(Refused::Aliases));
    }

    #[test]
    fn deep_nesting_is_refused_before_a_tree_is_built() {
        let deep = "- ".repeat(100_000) + "x";
        assert_eq!(read(deep.as_bytes()), Err(Refused::TooDeep));
        let flow = "[".repeat(200) + &"]".repeat(200);
        assert!(read(flow.as_bytes()).is_err());
    }
}
