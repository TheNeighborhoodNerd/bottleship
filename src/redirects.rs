//! Redirects: old addresses that now lead somewhere else (roadmap step 21,
//! f29).
//!
//! An admin keeps a list of "old path -> new path or whole address", either
//! on Bottleship's own address or on one of the hosted websites. A redirect
//! **only fills gaps**: it is looked at after everything else has said "not
//! found", so it can never cover a real page, a website's file, or one of
//! Bottleship's own routes such as `/login` and `/admin`.
//!
//! Matching is exact, after percent-decoding (the same as for hosted files),
//! with one trailing `/` ignored. There are no patterns and no wildcards, and
//! the visitor's query string is not carried over.
//!
//! Everything an admin types is checked when it is saved, and the answer's
//! `Location` is built with the `http` crate's `HeaderValue`, so no new line
//! or control character can ever reach a header.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use crate::auth::{AdminSession, AuthError, Event, record_admin_change};
use crate::db::Db;
use crate::hub_site::HubSiteId;

/// Most redirects an admin may keep.
pub const MAX_REDIRECTS: usize = 500;
/// Longest "from" path, in characters.
pub const MAX_FROM_CHARS: usize = 200;
/// Longest "to", in characters.
pub const MAX_TO_CHARS: usize = 500;
/// How many redirects a chain is followed through when checking for a loop.
const CHAIN_LIMIT: usize = 10;

/// Where a redirect applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Bottleship's own address.
    Bottleship,
    /// One hosted website, by its number.
    Site(i64),
}

impl Place {
    fn column(self) -> Option<i64> {
        match self {
            Self::Bottleship => None,
            Self::Site(id) => Some(id),
        }
    }
}

/// A redirect an admin typed, before it is checked.
#[derive(Debug, Clone, Copy)]
pub struct NewRedirect<'a> {
    pub place: Place,
    pub from: &'a str,
    pub to: &'a str,
    pub permanent: bool,
}

/// One redirect, as the admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedirectInfo {
    pub id: i64,
    /// `None` for Bottleship's own address, otherwise the website's address.
    pub site_address: Option<String>,
    pub from: String,
    pub to: String,
    pub permanent: bool,
}

/// Where a visitor is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub to: String,
    pub permanent: bool,
}

/// Why a redirect was not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectRefused {
    /// Doesn't start with `/`, or holds `?`, `#`, a control character, an
    /// empty or `.`/`..` part, or is too long.
    FromBad,
    /// Not a path on the same address, or a whole `http://` or `https://`
    /// address.
    ToBad,
    /// That place already redirects this path.
    Duplicate,
    /// The same path on both sides.
    Itself,
    /// Following the "to" leads back to the "from".
    Loop,
    TooMany,
    /// The website was deleted meanwhile.
    PlaceGone,
}

/// The "from" tidied for storing, or `None` if it is not allowed. Percent
/// codes are decoded first (as visitors' paths are), a trailing `/` is
/// dropped, and then the same rules apply to what remains.
pub fn check_from(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.chars().count() > MAX_FROM_CHARS || !typed.starts_with('/') {
        return None;
    }
    let broken_code = typed.split('%').skip(1).any(|after| {
        !after
            .as_bytes()
            .get(..2)
            .is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit))
    });
    if broken_code {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(typed)
        .decode_utf8()
        .ok()?
        .into_owned();
    // Checked after decoding too: `%E2%80%AE` is a right-to-left override.
    if typed
        .chars()
        .chain(decoded.chars())
        .any(crate::content::is_invisible_format)
    {
        return None;
    }
    normal_path(&decoded)
}

/// A path as stored and compared: starts with `/`, no trailing `/` (but `/`
/// itself stays), no `?`, `#`, `\`, control character, empty part (`//`)
/// or `.`/`..` part. `None` for anything else.
fn normal_path(path: &str) -> Option<String> {
    if !path.starts_with('/')
        || path.chars().any(|c| {
            c.is_control() || (c.is_whitespace() && c != ' ') || matches!(c, '?' | '#' | '\\')
        })
    {
        return None;
    }
    let trimmed = if path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    };
    if trimmed != "/"
        && trimmed
            .split('/')
            .skip(1)
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// What the visitor's path is matched as: decoded, trailing `/` ignored.
/// `None` for a path that can't match anything.
pub fn visitor_path(raw: &str) -> Option<String> {
    let broken_code = raw.split('%').skip(1).any(|after| {
        !after
            .as_bytes()
            .get(..2)
            .is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit))
    });
    if broken_code {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?
        .into_owned();
    normal_path(&decoded)
}

/// The "to" tidied for storing: a path on the same address, or a whole
/// `http://` or `https://` address. Anything else (`javascript:`, `//host`,
/// a new line, a space) is refused. Non-ASCII letters are percent-encoded so
/// the header is plain.
pub fn check_to(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty()
        || typed.chars().count() > MAX_TO_CHARS
        || typed.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || c == '\\'
                || crate::content::is_invisible_format(c)
        })
    {
        return None;
    }
    // A code for one (`%E2%80%AE`) is refused as well.
    let decoded_to = percent_encoding::percent_decode_str(typed).decode_utf8_lossy();
    if decoded_to.chars().any(crate::content::is_invisible_format) {
        return None;
    }
    let encoded =
        percent_encoding::utf8_percent_encode(typed, percent_encoding::CONTROLS).to_string();
    if encoded.starts_with('/') {
        // `//host` would leave this address; `/\` is read as `//` by some
        // browsers (already refused above).
        if encoded.starts_with("//") {
            return None;
        }
        // A fragment-only or query-only path is still a path on this address.
        return axum::http::HeaderValue::from_str(&encoded)
            .ok()
            .map(|_| encoded);
    }
    let uri: axum::http::Uri = encoded.parse().ok()?;
    let scheme_ok = matches!(uri.scheme_str(), Some("http" | "https"));
    let has_host = uri.authority().is_some_and(|a| !a.host().is_empty());
    (scheme_ok && has_host && axum::http::HeaderValue::from_str(&encoded).is_ok())
        .then_some(encoded)
}

/// The path part of a "to" that is a path on the same address, normalised
/// for following a chain; `None` for a whole address.
fn local_path(to: &str, own_hosts: &[String]) -> Option<String> {
    if !to.starts_with('/') {
        // A whole address on this very host is followed as its path: it
        // would come straight back here.
        let uri: axum::http::Uri = to.parse().ok()?;
        // The port is ignored: wrongly calling another port "here" only
        // refuses a redirect, which is the safe mistake.
        let authority = uri.host()?.to_ascii_lowercase();
        if !own_hosts.contains(&authority) {
            return None;
        }
        let path = uri.path();
        return visitor_path(path);
    }
    let path = to.split(['?', '#']).next().unwrap_or(to);
    visitor_path(path)
}

/// The addresses that are "here" for redirects in a place: the website's own
/// address, or Bottleship's own (as set, or as it is reached online).
fn own_hosts(db: &Connection, site: Option<i64>) -> rusqlite::Result<Vec<String>> {
    let mut hosts: Vec<String> = Vec::new();
    match site {
        Some(id) => {
            hosts.extend(
                db.prepare("SELECT address FROM sites WHERE id = ?1")?
                    .query_row([id], |row| row.get::<_, String>(0))
                    .optional()?,
            );
        }
        None => {
            let mut statement = db.prepare(
                "SELECT value FROM settings WHERE key IN ('bottleship_address', 'caddy_domain')",
            )?;
            let found = statement.query_map([], |row| row.get::<_, String>(0))?;
            for value in found {
                hosts.push(value?);
            }
        }
    }
    Ok(hosts
        .into_iter()
        // Without a port, as `local_path` compares only the name.
        .map(|host| {
            let name = host
                .rsplit_once(':')
                .map_or(host.as_str(), |(name, _)| name);
            name.to_ascii_lowercase()
        })
        .filter(|host| !host.is_empty())
        .collect())
}

/// Bottleship's redirects, kept in its database.
#[derive(Clone)]
pub struct Redirects {
    db: Db,
    /// The site being shown or edited: the main site unless [`Self::in_site`].
    site: HubSiteId,
}

impl Redirects {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            site: HubSiteId::MAIN,
        }
    }

    /// The same, for one site of the hub (the by-id rule: an admin only
    /// reaches the redirects of the site being edited).
    pub fn in_site(mut self, site: HubSiteId) -> Self {
        self.site = site;
        self
    }

    async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction)?;
                transaction.commit()?;
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Where `path` (as the visitor asked, still percent-encoded) is sent,
    /// in `place`, if a redirect says so. Anyone may ask: it is only used
    /// after the real answer was "not found", and, for a website that needs
    /// sign-in, after the website's own access check.
    pub async fn find(&self, place: Place, raw_path: &str) -> Result<Option<Target>, AuthError> {
        let Some(path) = visitor_path(raw_path) else {
            return Ok(None);
        };
        let site = self.site;
        self.db
            .read(move |db| lookup(db, site, place.column(), &path))
            .await
            .map_err(AuthError::Db)
    }

    /// Every redirect, Bottleship's own first, then by website.
    pub async fn list(&self, _who: &AdminSession) -> Result<Vec<RedirectInfo>, AuthError> {
        let site = self.site;
        self.db
            .read(move |db| {
                db.prepare(
                    "SELECT r.id, s.address, r.from_path, r.to_target, r.permanent
                     FROM redirects r LEFT JOIN sites s ON s.id = r.site_id
                     WHERE r.hub_site_id = ?1
                     ORDER BY r.site_id IS NOT NULL, s.address, r.from_path",
                )?
                .query_map([site], |row| {
                    Ok(RedirectInfo {
                        id: row.get(0)?,
                        site_address: row.get(1)?,
                        from: row.get(2)?,
                        to: row.get(3)?,
                        permanent: row.get(4)?,
                    })
                })?
                .collect()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Adds a redirect, after every rule above.
    pub async fn add(
        &self,
        who: &AdminSession,
        new: NewRedirect<'_>,
        address: IpAddr,
        now: i64,
    ) -> Result<Result<(), RedirectRefused>, AuthError> {
        let NewRedirect {
            place, permanent, ..
        } = new;
        let Some(from) = check_from(new.from) else {
            return Ok(Err(RedirectRefused::FromBad));
        };
        let Some(to) = check_to(new.to) else {
            return Ok(Err(RedirectRefused::ToBad));
        };
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let column = place.column();
            let place_name = match column {
                None => String::new(),
                Some(id) => {
                    let address: Option<String> = db
                        .prepare("SELECT address FROM sites WHERE id = ?1 AND hub_site_id = ?2")?
                        .query_row((id, site), |row| row.get(0))
                        .optional()?;
                    match address {
                        Some(address) => address,
                        None => return Ok(Err(RedirectRefused::PlaceGone)),
                    }
                }
            };
            let count: i64 =
                db.query_row(
                "SELECT COUNT(*) FROM redirects WHERE hub_site_id = ?1",
                [site],
                |row| row.get(0),
            )?;
            if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_REDIRECTS {
                return Ok(Err(RedirectRefused::TooMany));
            }
            if lookup(db, site, column, &from)?.is_some() {
                return Ok(Err(RedirectRefused::Duplicate));
            }
            let here = own_hosts(db, column)?;
            if local_path(&to, &here).as_deref() == Some(from.as_str()) {
                return Ok(Err(RedirectRefused::Itself));
            }
            if leads_back(db, site, column, &from, &to, &here)? {
                return Ok(Err(RedirectRefused::Loop));
            }
            db.prepare(
                "INSERT INTO redirects (site_id, from_path, to_target, permanent, made_at, hub_site_id)
                 VALUES (?1, ?2, ?3, ?4, ?5,
                         COALESCE((SELECT hub_site_id FROM sites WHERE id = ?1), ?6))",
            )?
            .execute((column, &from, &to, permanent, now, site))?;
            let subject = if place_name.is_empty() {
                "Bottleship".to_string()
            } else {
                place_name
            };
            let change = format!("{from} to {to}");
            record_admin_change(
                db,
                now,
                &who,
                Event::RedirectAdded,
                &subject,
                Some(("", &change)),
                address,
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Removes a redirect. Returns false if it was already gone.
    pub async fn remove(
        &self,
        who: &AdminSession,
        id: i64,
        address: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let found: Option<(Option<String>, String, String)> = db
                .prepare(
                    "SELECT s.address, r.from_path, r.to_target
                     FROM redirects r LEFT JOIN sites s ON s.id = r.site_id
                     WHERE r.id = ?1 AND r.hub_site_id = ?2",
                )?
                .query_row((id, site), |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            let Some((site, from, to)) = found else {
                return Ok(false);
            };
            db.execute("DELETE FROM redirects WHERE id = ?1", [id])?;
            let subject = site.unwrap_or_else(|| "Bottleship".to_string());
            let change = format!("{from} to {to}");
            record_admin_change(
                db,
                now,
                &who,
                Event::RedirectRemoved,
                &subject,
                Some((&change, "")),
                address,
            )?;
            Ok(true)
        })
        .await
    }
}

/// The redirect for `from` (already in stored form) in a place. A
/// website's id is unique across every site, so its redirects are found
/// whichever site is asking (a website answers before a site is chosen,
/// #180); Bottleship's own pages use the site's.
fn lookup(
    db: &Connection,
    hub_site: HubSiteId,
    site: Option<i64>,
    from: &str,
) -> rusqlite::Result<Option<Target>> {
    db.prepare(
        "SELECT to_target, permanent FROM redirects
         WHERE COALESCE(site_id, 0) = COALESCE(?1, 0) AND from_path = ?2
               AND (?1 IS NOT NULL OR hub_site_id = ?3)",
    )?
    .query_row((site, from, hub_site), |row| {
        Ok(Target {
            to: row.get(0)?,
            permanent: row.get(1)?,
        })
    })
    .optional()
}

/// Does following `to` (up to [`CHAIN_LIMIT`] steps) come back to `from`, or
/// never end? Only paths on the same address can be followed.
fn leads_back(
    db: &Connection,
    hub_site: HubSiteId,
    site: Option<i64>,
    from: &str,
    to: &str,
    here: &[String],
) -> rusqlite::Result<bool> {
    let mut at = local_path(to, here);
    for _ in 0..CHAIN_LIMIT {
        let Some(path) = at else {
            return Ok(false);
        };
        if path == from {
            return Ok(true);
        }
        at = lookup(db, hub_site, site, &path)?.and_then(|next| local_path(&next.to, here));
    }
    // Still going after the limit: too long to be sensible.
    Ok(at.is_some())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[tokio::test]
    async fn a_website_on_another_site_finds_its_redirects() {
        // #180: a website answers before the site is chosen, so it asks as
        // the main site; its own redirects (saved with its site) are found.
        let folder = tempfile::tempdir().unwrap();
        let db = crate::db::open(&crate::config::Config::with_data_dir(folder.path()))
            .await
            .unwrap();
        let found = db
            .call(|db| {
                db.execute(
                    "INSERT INTO hub_sites (name, domain, position, created) VALUES ('Two', 'two.org', 2, 1)",
                    [],
                )?;
                let two: i64 = db.last_insert_rowid();
                db.execute(
                    "INSERT INTO sites (address, created_at, hub_site_id) VALUES ('blog.two.org', 1, ?1)",
                    [two],
                )?;
                let website = db.last_insert_rowid();
                db.execute(
                    "INSERT INTO redirects (site_id, from_path, to_target, permanent, made_at, hub_site_id)
                     VALUES (?1, '/old', '/new', 1, 1, ?2)",
                    (website, two),
                )?;
                db.execute(
                    "INSERT INTO redirects (site_id, from_path, to_target, permanent, made_at, hub_site_id)
                     VALUES (NULL, '/mine', '/elsewhere', 1, 1, ?1)",
                    [two],
                )?;
                Ok((
                    lookup(db, HubSiteId::MAIN, Some(website), "/old")?,
                    lookup(db, HubSiteId::MAIN, None, "/mine")?,
                ))
            })
            .await
            .unwrap();
        assert_eq!(found.0.map(|target| target.to), Some("/new".to_string()));
        // Bottleship's own pages still keep to their site.
        assert!(found.1.is_none());
    }

    #[test]
    fn from_paths_are_tidied_or_refused() {
        assert_eq!(check_from("/old"), Some("/old".into()));
        assert_eq!(check_from("/old/"), Some("/old".into()));
        assert_eq!(check_from("/"), Some("/".into()));
        assert_eq!(check_from("/my%20page"), Some("/my page".into()));
        for bad in [
            "old", "", "/a?b=1", "/a#b", "/a/../b", "/a/./b", "/a//b", "/a%0ab", "/a%zz", "/a\\b",
            "/a\tb", "//a",
        ] {
            assert_eq!(check_from(bad), None, "{bad:?}");
        }
        assert_eq!(
            check_from(&format!("/{}", "a".repeat(MAX_FROM_CHARS))),
            None
        );
    }

    #[test]
    fn to_is_a_path_or_a_whole_web_address() {
        assert_eq!(check_to("/new"), Some("/new".into()));
        assert_eq!(check_to("/new?x=1#top"), Some("/new?x=1#top".into()));
        assert_eq!(
            check_to("https://example.com/a"),
            Some("https://example.com/a".into())
        );
        assert_eq!(check_to("/caf\u{e9}"), Some("/caf%C3%A9".into()));
        for bad in [
            "javascript:alert(1)",
            "//evil.example",
            "/\\evil.example",
            "ftp://example.com/",
            "https://",
            "new",
            "",
            "/a\nSet-Cookie: x=1",
            "/a b",
            "https://example.com/a\r\nX: y",
            "data:text/html,hi",
        ] {
            assert_eq!(check_to(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn visitor_paths_match_the_way_stored_ones_do() {
        assert_eq!(visitor_path("/old/"), Some("/old".into()));
        assert_eq!(visitor_path("/my%20page"), Some("/my page".into()));
        assert_eq!(visitor_path("/a/%2e%2e/b"), None);
        assert_eq!(visitor_path("/%zz"), None);
    }
}
