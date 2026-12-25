//! One check for whether an address is already in use (step 48-0).
//!
//! Uploaded websites are answered by their exact address before anything
//! else (`web::hosted`), so a website at Bottleship's own address, or at an
//! app's, would hide it. Websites, apps and Bottleship's domain each used to
//! check only some of the others; they all ask here now.

use rusqlite::{Connection, OptionalExtension};

/// What already has an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InUse {
    /// An uploaded website.
    Website,
    /// An app behind the gate.
    App,
    /// Bottleship itself: its domain for going online, or the name an admin
    /// last opened it at (`bottleship.lan`).
    Bottleship,
}

/// The thing being saved, so it doesn't clash with itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saving {
    Website,
    App(Option<i64>),
    /// Bottleship's own domain (only websites, apps and other sites can clash
    /// with it).
    BottleshipDomain,
    /// The domain of a hub site (number given), so one site's domain can't be
    /// another's, a website's or an app's.
    HubSite(i64),
}

/// Who already has `address` (a tidied, lower-case host name), if anyone.
pub fn in_use(db: &Connection, address: &str, saving: Saving) -> rusqlite::Result<Option<InUse>> {
    let website: bool = db
        .prepare("SELECT EXISTS (SELECT 1 FROM sites WHERE address = ?1)")?
        .query_row([address], |row| row.get(0))?;
    if website {
        return Ok(Some(InUse::Website));
    }
    let except = match saving {
        Saving::App(Some(id)) => id,
        _ => -1,
    };
    let app: bool = db
        .prepare("SELECT EXISTS (SELECT 1 FROM apps WHERE address = ?1 AND id != ?2)")?
        .query_row((address, except), |row| row.get(0))?;
    if app {
        return Ok(Some(InUse::App));
    }
    // A site's domain is Bottleship's too (the main site's is the Caddy
    // domain, which is only checked below for the others).
    let own_site = match saving {
        Saving::BottleshipDomain => 1,
        Saving::HubSite(id) => id,
        _ => -1,
    };
    let site_domain: bool = db
        .prepare("SELECT EXISTS (SELECT 1 FROM hub_sites WHERE domain = ?1 AND id != ?2)")?
        .query_row((address, own_site), |row| row.get(0))?;
    if site_domain {
        return Ok(Some(InUse::Bottleship));
    }
    if saving == Saving::BottleshipDomain {
        return Ok(None);
    }
    let setting = |key: &str| -> rusqlite::Result<Option<String>> {
        db.prepare("SELECT value FROM settings WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()
    };
    let domain = setting("caddy_domain")?;
    // Remembered with its port, if any (`bottleship.lan:8585`).
    let remembered = setting("bottleship_address")?
        .as_deref()
        .and_then(crate::sites::host_name);
    if domain.as_deref() == Some(address) || remembered.as_deref() == Some(address) {
        return Ok(Some(InUse::Bottleship));
    }
    Ok(None)
}

/// What an address that something wants to add as an app looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Looks {
    /// Nothing against it.
    Fine,
    /// Exactly the main address of a site (the Caddy domain, or a site's own
    /// domain); the site's name is given. Never added as an app by itself.
    Main(String),
    /// Other addresses sit under it, as in the same import or already as
    /// entries, so it is most likely the main address of a site that does not
    /// exist yet (an import can come before the site). Not added by itself.
    LooksMain,
}

/// The name of the site whose main address this is, if it is one: the main
/// site for the Caddy domain, another site for its own domain.
pub fn main_address_of(db: &Connection, address: &str) -> rusqlite::Result<Option<String>> {
    let other: Option<String> = db
        .prepare("SELECT name FROM hub_sites WHERE domain = ?1 ORDER BY id LIMIT 1")?
        .query_row([address], |row| row.get(0))
        .optional()?;
    if other.is_some() {
        return Ok(other);
    }
    let domain: Option<String> = db
        .prepare("SELECT value FROM settings WHERE key = 'caddy_domain'")?
        .query_row([], |row| row.get(0))
        .optional()?;
    if domain.as_deref() != Some(address) {
        return Ok(None);
    }
    let main: Option<String> = db
        .prepare("SELECT name FROM hub_sites WHERE id = 1")?
        .query_row([], |row| row.get(0))
        .optional()?;
    Ok(Some(main.unwrap_or_default()))
}

/// Whether other addresses sit under `address` (`tv.example.org` is under
/// `example.org`): an app, a website or a site's domain that exists, or one
/// of `others`, the addresses of the same import.
pub fn has_addresses_under(
    db: &Connection,
    address: &str,
    others: &[String],
) -> rusqlite::Result<bool> {
    let under = [".", address].concat();
    if others.iter().any(|other| other.ends_with(&under)) {
        return Ok(true);
    }
    let length = i64::try_from(under.chars().count()).unwrap_or(i64::MAX);
    for table in ["apps", "sites"] {
        let found: bool = db
            .prepare(&format!(
                "SELECT EXISTS (SELECT 1 FROM {table} WHERE length(address) > ?2 AND substr(address, -?2) = ?1)"
            ))?
            .query_row((&under, length), |row| row.get(0))?;
        if found {
            return Ok(true);
        }
    }
    db.prepare(
        "SELECT EXISTS (SELECT 1 FROM hub_sites WHERE length(domain) > ?2 AND substr(domain, -?2) = ?1)",
    )?
    .query_row((&under, length), |row| row.get(0))
}

/// What `address` looks like, for something adding apps by itself: the
/// Caddyfile import page, the sites found in Caddy, and the like. `others` are
/// the addresses of the same import.
pub fn looks(db: &Connection, address: &str, others: &[String]) -> rusqlite::Result<Looks> {
    if let Some(site) = main_address_of(db, address)? {
        return Ok(Looks::Main(site));
    }
    if has_addresses_under(db, address, others)? {
        return Ok(Looks::LooksMain);
    }
    Ok(Looks::Fine)
}

/// Whether `host` (a tidied, lower-case host name) is one of Bottleship's
/// own names (#466): a site's domain, the Caddy domain, the name an admin
/// last opened it at, or `localhost`. A website stored under one of these
/// is never answered in Bottleship's place. Names under `localhost`
/// (`blog.localhost`) stay free for websites: browsers send them to this
/// machine, which makes them handy for trying a website at home.
pub fn is_bottleships_own(db: &Connection, host: &str) -> rusqlite::Result<bool> {
    if host == "localhost" {
        return Ok(true);
    }
    let site_domain: bool = db
        .prepare("SELECT EXISTS (SELECT 1 FROM hub_sites WHERE domain = ?1)")?
        .query_row([host], |row| row.get(0))?;
    if site_domain {
        return Ok(true);
    }
    let setting = |key: &str| -> rusqlite::Result<Option<String>> {
        db.prepare("SELECT value FROM settings WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()
    };
    let domain = setting("caddy_domain")?
        .as_deref()
        .and_then(crate::sites::host_name);
    let remembered = setting("bottleship_address")?
        .as_deref()
        .and_then(crate::sites::host_name);
    Ok(domain.as_deref() == Some(host) || remembered.as_deref() == Some(host))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE sites (id INTEGER PRIMARY KEY, address TEXT NOT NULL);
             CREATE TABLE apps (id INTEGER PRIMARY KEY, address TEXT NOT NULL);
             CREATE TABLE hub_sites (id INTEGER PRIMARY KEY, domain TEXT NOT NULL, name TEXT NOT NULL DEFAULT '');
             INSERT INTO hub_sites (id, domain, name) VALUES (1, 'example.com', 'Home'), (2, 'other.example.org', 'Other');
             INSERT INTO settings VALUES ('caddy_domain', 'example.com'),
                                         ('bottleship_address', 'bottleship.lan:8585');
             INSERT INTO sites (address) VALUES ('blog.example.com');
             INSERT INTO apps (id, address) VALUES (7, 'tv.example.com');",
        )
        .unwrap();
        db
    }

    #[test]
    fn bottleships_own_names_are_known() {
        let db = db();
        for own in [
            "example.com",
            "other.example.org",
            "bottleship.lan",
            "localhost",
        ] {
            assert!(is_bottleships_own(&db, own).unwrap(), "{own}");
        }
        for other in [
            "blog.example.com",
            "tv.example.com",
            "blog.localhost",
            "localhost.example.com",
        ] {
            assert!(!is_bottleships_own(&db, other).unwrap(), "{other}");
        }
    }

    #[test]
    fn a_main_address_is_told_from_one_that_only_looks_like_it() {
        let db = db();
        let none: Vec<String> = Vec::new();
        // The Caddy domain is the main site's; another site's own domain is its.
        assert_eq!(
            looks(&db, "example.com", &none).unwrap(),
            Looks::Main("Home".to_string())
        );
        assert_eq!(
            looks(&db, "other.example.org", &none).unwrap(),
            Looks::Main("Other".to_string())
        );
        // An address under a site's domain is as before.
        assert_eq!(
            looks(&db, "sonarr.example.com", &none).unwrap(),
            Looks::Fine
        );
        assert_eq!(looks(&db, "tv.example.org", &none).unwrap(), Looks::Fine);
        // Not a site yet, but entries already sit under it, or the same import has some.
        assert_eq!(looks(&db, "example.net", &none).unwrap(), Looks::Fine);
        db.execute(
            "INSERT INTO apps (id, address) VALUES (8, 'feed.cats.org')",
            [],
        )
        .unwrap();
        assert_eq!(looks(&db, "cats.org", &none).unwrap(), Looks::LooksMain);
        let same_import = vec!["sonarr.dogs.org".to_string(), "dogs.org".to_string()];
        assert_eq!(
            looks(&db, "dogs.org", &same_import).unwrap(),
            Looks::LooksMain
        );
        // A name that merely ends the same way is not under it.
        assert_eq!(looks(&db, "ats.org", &none).unwrap(), Looks::Fine);
        assert_eq!(
            looks(&db, "dogs.org", &["xdogs.org".to_string()]).unwrap(),
            Looks::Fine
        );
    }

    #[test]
    fn every_kind_of_address_is_seen_by_every_other() {
        let db = db();
        let check = |address: &str, saving| in_use(&db, address, saving).unwrap();
        for saving in [Saving::Website, Saving::App(None)] {
            assert_eq!(check("blog.example.com", saving), Some(InUse::Website));
            assert_eq!(check("tv.example.com", saving), Some(InUse::App));
            assert_eq!(check("example.com", saving), Some(InUse::Bottleship));
            assert_eq!(check("bottleship.lan", saving), Some(InUse::Bottleship));
            assert_eq!(check("free.example.com", saving), None);
        }
        // Bottleship's domain can't take a website's or an app's address,
        // and its own old domain or remembered name doesn't count.
        assert_eq!(
            check("blog.example.com", Saving::BottleshipDomain),
            Some(InUse::Website)
        );
        assert_eq!(
            check("tv.example.com", Saving::BottleshipDomain),
            Some(InUse::App)
        );
        assert_eq!(check("example.com", Saving::BottleshipDomain), None);
        // A second site's domain is Bottleship's: nothing else may take it, and
        // it can't take a website's, an app's or another site's.
        assert_eq!(
            check("other.example.org", Saving::Website),
            Some(InUse::Bottleship)
        );
        assert_eq!(
            check("other.example.org", Saving::BottleshipDomain),
            Some(InUse::Bottleship)
        );
        assert_eq!(check("other.example.org", Saving::HubSite(2)), None);
        assert_eq!(
            check("blog.example.com", Saving::HubSite(2)),
            Some(InUse::Website)
        );
        assert_eq!(
            check("example.com", Saving::HubSite(2)),
            Some(InUse::Bottleship)
        );
        // An app keeps its own address when it's changed.
        assert_eq!(check("tv.example.com", Saving::App(Some(7))), None);
        assert_eq!(
            check("tv.example.com", Saving::App(Some(8))),
            Some(InUse::App)
        );
    }
}
