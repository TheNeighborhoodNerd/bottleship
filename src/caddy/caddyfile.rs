//! Reading the owner's Caddyfile, never writing it.
//!
//! Bottleship reads it for three things:
//!
//! - whether it has the one `import` line that brings in Bottleship's folder;
//! - imports written as relative paths, which break when Bottleship asks Caddy to
//!   reload (Caddy then reads them from its own working folder);
//! - the apps already in it, which the Caddy screen lists and leaves alone
//!   (2026-11-13: list them, change them only when asked).
//!
//! This is a small reader for the common shape of a Caddyfile, not Caddy's
//! own parser. When it can't make sense of something it lists less, never
//! more: the list is information only, and nothing is changed from it.

/// One word of a Caddyfile, and the line it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token {
    pub(super) text: String,
    pub(super) line: usize,
}

/// Splits a Caddyfile into words the way Caddy does: spaces separate words,
/// `"..."` and `` `...` `` hold spaces, `#` at the start of a word starts a
/// comment, and `{` / `}` are words of their own when they stand alone.
pub(super) fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut line = 1;
    let mut chars = text.chars().peekable();
    while let Some(&next) = chars.peek() {
        match next {
            '\n' => {
                line += 1;
                chars.next();
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            '#' => {
                while chars.peek().is_some_and(|&c| c != '\n') {
                    chars.next();
                }
            }
            quote @ ('"' | '`') => {
                chars.next();
                let start = line;
                let mut word = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' if quote == '"' => {
                            if let Some(escaped) = chars.next() {
                                word.push(escaped);
                            }
                        }
                        c if c == quote => break,
                        '\n' => {
                            line += 1;
                            word.push(c);
                        }
                        c => word.push(c),
                    }
                }
                out.push(Token {
                    text: word,
                    line: start,
                });
            }
            _ => {
                let mut word = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() {
                        break;
                    }
                    word.push(c);
                    chars.next();
                }
                out.push(Token { text: word, line });
            }
        }
    }
    out
}

/// An app already in the Caddyfile, as the Caddy screen lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingSite {
    /// The addresses on the block's first line: `jellyfin.example.com`.
    pub addresses: Vec<String>,
    /// Where `reverse_proxy` lines in it send visitors: `localhost:8096`.
    /// Empty for a block that serves files or redirects.
    pub sends_to: Vec<String>,
    /// The block has `import bottleship_gate`: Caddy asks Bottleship before every visit.
    pub gated: bool,
}

/// What Bottleship found in the Caddyfile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    /// Every `import` argument, in order.
    pub imports: Vec<String>,
    /// The site blocks, in order.
    pub sites: Vec<ExistingSite>,
}

impl Reading {
    /// The owner's block for this address, if their Caddyfile has one.
    pub fn site_at(&self, address: &str) -> Option<&ExistingSite> {
        self.sites.iter().find(|site| {
            site.addresses.iter().any(|written| {
                let written = written
                    .trim_start_matches("https://")
                    .trim_end_matches(":443")
                    .to_ascii_lowercase();
                written == address
            })
        })
    }
}

impl Reading {
    /// True if the Caddyfile imports exactly this (Bottleship's `folder/*.caddy`).
    pub fn imports_exactly(&self, wanted: &str) -> bool {
        self.imports.iter().any(|import| import == wanted)
    }

    /// File imports written as relative paths (`import sites/*`). Named
    /// snippets (`import common`) are not files and are left out.
    pub fn relative_file_imports(&self) -> Vec<&str> {
        self.imports
            .iter()
            .map(String::as_str)
            .filter(|import| {
                !import.starts_with('/')
                    && !import.starts_with('{')
                    && (import.contains('/') || import.contains('*') || import.contains('.'))
            })
            .collect()
    }
}

/// Reads a Caddyfile.
pub fn read(text: &str) -> Reading {
    let tokens = tokens(text);
    let mut reading = Reading::default();
    let mut depth = 0usize;
    // Words seen at the top level since the last block ended: a site's
    // addresses, or a snippet's `(name)`.
    let mut pending: Vec<&Token> = Vec::new();
    // The site whose block is open, if the open top-level block is a site.
    let mut current: Option<ExistingSite> = None;
    let mut index = 0;
    while let Some(token) = tokens.get(index) {
        index += 1;
        let word = token.text.as_str();
        match word {
            "{" => {
                if depth == 0 {
                    let is_site = !pending.is_empty()
                        && !pending
                            .iter()
                            .any(|t| t.text.starts_with('(') || t.text.starts_with("&("));
                    current = is_site.then(|| ExistingSite {
                        addresses: pending
                            .iter()
                            .flat_map(|t| t.text.split(','))
                            .map(str::trim)
                            .filter(|address| !address.is_empty())
                            .map(str::to_string)
                            .collect(),
                        sends_to: Vec::new(),
                        gated: false,
                    });
                    pending.clear();
                }
                depth += 1;
                continue;
            }
            "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(site) = current.take()
                {
                    reading.sites.push(site);
                }
                continue;
            }
            _ => {}
        }
        if word == "import" {
            if let Some(argument) = tokens.get(index).filter(|t| t.line == token.line) {
                if argument.text == "bottleship_gate"
                    && let Some(site) = current.as_mut()
                {
                    site.gated = true;
                }
                reading.imports.push(argument.text.clone());
                index += 1;
            }
            continue;
        }
        if depth == 0 {
            pending.push(token);
            continue;
        }
        if word == "reverse_proxy"
            && let Some(site) = current.as_mut()
        {
            // The rest of the line: an optional matcher, then upstreams.
            while let Some(next) = tokens.get(index).filter(|t| t.line == token.line) {
                if next.text == "{" {
                    break;
                }
                index += 1;
                let text = next.text.as_str();
                let is_matcher = text.starts_with('@') || text.starts_with('/') || text == "*";
                if !is_matcher && !site.sends_to.iter().any(|known| known == text) {
                    site.sends_to.push(text.to_string());
                }
            }
        }
    }
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# My Caddyfile
{
	email me@example.com
	order authenticate before respond
}

(common) {
	encode gzip
}

import /etc/caddy/bottleship/*.caddy
import sites/*.caddy

jellyfin.example.com, tv.example.com {
	import common
	import bottleship_gate
	reverse_proxy localhost:8096
}

photos.example.com {
	@api path /api/*
	reverse_proxy @api immich:3001 {
		header_up Host {upstream_hostport}
	}
	reverse_proxy immich-web:3000
}

files.example.com {
	root * /srv/files
	file_server browse   # a "comment" with { braces }
}

http://old.example.com {
	redir https://new.example.com{uri}
}
"#;

    #[test]
    fn existing_apps_are_listed_with_where_they_send_visitors() {
        let reading = read(SAMPLE);
        let sites: Vec<(Vec<&str>, Vec<&str>)> = reading
            .sites
            .iter()
            .map(|site| {
                (
                    site.addresses.iter().map(String::as_str).collect(),
                    site.sends_to.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            sites,
            vec![
                (
                    vec!["jellyfin.example.com", "tv.example.com"],
                    vec!["localhost:8096"]
                ),
                (
                    vec!["photos.example.com"],
                    vec!["immich:3001", "immich-web:3000"]
                ),
                (vec!["files.example.com"], vec![]),
                (vec!["http://old.example.com"], vec![]),
            ]
        );
    }

    #[test]
    fn a_gated_block_is_noticed_and_found_by_address() {
        let reading = read(SAMPLE);
        assert!(
            reading
                .site_at("tv.example.com")
                .is_some_and(|site| site.gated)
        );
        assert!(
            reading
                .site_at("photos.example.com")
                .is_some_and(|site| !site.gated)
        );
        assert!(reading.site_at("nope.example.com").is_none());
    }

    #[test]
    fn imports_are_found_and_relative_file_imports_are_flagged() {
        let reading = read(SAMPLE);
        assert!(reading.imports_exactly("/etc/caddy/bottleship/*.caddy"));
        assert!(!reading.imports_exactly("/etc/caddy/bottleship"));
        assert_eq!(reading.relative_file_imports(), vec!["sites/*.caddy"]);
    }

    #[test]
    fn a_commented_out_import_does_not_count() {
        let reading = read("# import /etc/caddy/bottleship/*.caddy\nexample.com {\n}\n");
        assert!(!reading.imports_exactly("/etc/caddy/bottleship/*.caddy"));
    }

    #[test]
    fn a_dns_challenge_in_the_global_options_is_not_a_site_and_its_token_name_is_not_a_block() {
        // Caddy built with the Cloudflare plugin: the token is only ever named, as an
        // environment placeholder, never written in the file.
        let reading = read(
            "{\n\temail me@example.com\n\tacme_dns cloudflare {env.CLOUDFLARE_API_TOKEN}\n\
             \tservers {\n\t\ttrusted_proxies static 172.16.0.0/12\n\t}\n}\n\
             import /etc/caddy/bottleship/*.caddy\n\
             *.example.com {\n\ttls {\n\t\tdns cloudflare {env.CLOUDFLARE_API_TOKEN}\n\t}\n\
             \treverse_proxy localhost:8096\n}\n\
             photos.example.com {\n\treverse_proxy immich:3001\n}\n",
        );
        assert!(reading.imports_exactly("/etc/caddy/bottleship/*.caddy"));
        let sites: Vec<(Vec<&str>, Vec<&str>)> = reading
            .sites
            .iter()
            .map(|site| {
                (
                    site.addresses.iter().map(String::as_str).collect(),
                    site.sends_to.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            sites,
            vec![
                (vec!["*.example.com"], vec!["localhost:8096"]),
                (vec!["photos.example.com"], vec!["immich:3001"]),
            ]
        );
    }

    #[test]
    fn quoted_words_and_broken_files_do_not_confuse_the_reader() {
        let reading = read("\"a b.example.com\" {\n respond \"}\" 200\n}\nbroken.example.com {\n");
        assert_eq!(reading.sites.len(), 1);
        assert_eq!(reading.sites[0].addresses, vec!["a b.example.com"]);
        // An empty file is an empty list.
        assert_eq!(read(""), Reading::default());
    }
}
