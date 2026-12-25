//! The sites already in the owner's Caddy, added to Bottleship by themselves
//! (#515; 2026-12-10).
//!
//! Bottleship reads what Caddy is running, or the Caddyfile when Caddy
//! doesn't answer, and adds each site it doesn't know as a subdomain.
//! Reading is all it does to Caddy: how people reach the site doesn't
//! change, and it isn't put behind Bottleship's sign-in. A new one is listed
//! for admins only until someone chooses who may open it, and each address
//! is added once, so one that was removed stays removed.

use std::time::Duration;

use rusqlite::Connection;
use serde_json::Value;

use super::{Caddy, admin, caddyfile, read, read_caddyfile, write};
use crate::addresses::{Saving, in_use};
use crate::auth::{
    AuthError, Event, TwoStepAdminSession, record_admin_change, record_system_change,
};
use crate::sites::check_address;

/// "off" when the Admin switched this off; on unless switched off.
const SETTING: &str = "caddy_add_found";
/// How often Bottleship looks.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// Nobody has more sites than this; a Caddy setup that says so is odd.
const MOST: usize = 200;
/// Routes inside routes: real setups nest a handful deep.
const DEEPEST: usize = 24;

/// The addresses Caddy answers at, from the setup it is running. Each route
/// that shows an app or files gives its first usable address.
fn in_running_setup(config: &str, bottleship: &str) -> Vec<String> {
    let Ok(config) = serde_json::from_str::<Value>(config) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if let Some(servers) = config
        .pointer("/apps/http/servers")
        .and_then(Value::as_object)
    {
        for server in servers.values() {
            routes(server.get("routes"), &[], bottleship, 0, &mut found);
        }
    }
    found
}

fn routes(
    list: Option<&Value>,
    outer: &[&str],
    bottleship: &str,
    depth: usize,
    found: &mut Vec<String>,
) {
    if depth > DEEPEST {
        return;
    }
    for route in list.and_then(Value::as_array).into_iter().flatten() {
        // A route's own addresses, or those of the route it is inside: with
        // one wildcard site, each app is a route inside it.
        let own: Vec<&str> = array(route.get("match"))
            .flat_map(|matcher| array(matcher.get("host")))
            .filter_map(Value::as_str)
            .collect();
        let hosts = if own.is_empty() { outer } else { &own };
        for handler in array(route.get("handle")) {
            match handler.get("handler").and_then(Value::as_str) {
                Some("subroute") => {
                    routes(handler.get("routes"), hosts, bottleship, depth + 1, found);
                }
                Some("reverse_proxy") if !is_a_question(handler) => {
                    let to_bottleship = array(handler.get("upstreams")).any(|upstream| {
                        upstream.get("dial").and_then(Value::as_str) == Some(bottleship)
                    });
                    if !to_bottleship {
                        add_first(hosts.iter().copied(), found);
                    }
                }
                Some("file_server") => add_first(hosts.iter().copied(), found),
                _ => {}
            }
        }
    }
}

fn array(value: Option<&Value>) -> impl Iterator<Item = &Value> {
    value.and_then(Value::as_array).into_iter().flatten()
}

/// `forward_auth` is a reverse proxy too: it asks a sign-in service about
/// the visit, and shows nothing.
fn is_a_question(handler: &Value) -> bool {
    handler.get("handle_response").is_some()
}

/// The addresses in a Caddyfile, for when Caddy doesn't answer.
fn in_caddyfile(reading: &caddyfile::Reading, bottleship: &str) -> Vec<String> {
    let mut found = Vec::new();
    for site in &reading.sites {
        if !site.sends_to.is_empty() && !site.sends_to.iter().any(|to| to == bottleship) {
            let addresses = site.addresses.iter().map(|address| {
                let bare = address
                    .trim_start_matches("https://")
                    .trim_start_matches("http://");
                bare.trim_end_matches(":443").trim_end_matches(":80")
            });
            add_first(addresses, &mut found);
        }
    }
    found
}

/// Adds the first address that is a plain name (not a wildcard, a number or
/// a placeholder). Only the first: the rest are the same site again.
fn add_first<'a>(addresses: impl Iterator<Item = &'a str>, found: &mut Vec<String>) {
    let first = addresses
        .filter_map(|address| check_address(address, None).ok())
        .next();
    if let Some(address) = first
        && !found.contains(&address)
        && found.len() < MOST
    {
        found.push(address);
    }
}

/// `home-assistant.example.com` is "Home Assistant"; an address with nothing
/// in front (`example.com`, `www.example.com`) is called by its address.
pub(crate) fn name_for(address: &str) -> String {
    let labels: Vec<&str> = address.split('.').collect();
    match labels.as_slice() {
        [first, _, _, ..] if *first != "www" => {
            let words: Vec<String> = first
                .split('-')
                .filter(|word| !word.is_empty())
                .map(|word| {
                    let mut letters = word.chars();
                    letters.next().map_or_else(String::new, |letter| {
                        letter.to_uppercase().chain(letters).collect()
                    })
                })
                .collect();
            words.join(" ")
        }
        _ => address.chars().take(crate::apps::MAX_NAME_CHARS).collect(),
    }
}

/// Adds the ones Bottleship has never seen. Says which it added.
fn add_new(db: &Connection, addresses: &[String], now: i64) -> rusqlite::Result<Vec<String>> {
    let mut added = Vec::new();
    for address in addresses {
        // A site's main address, or one that looks like it (others sit under
        // it), is never added by itself, and not remembered either: it is
        // looked at again, so it can still come in after the site is gone.
        if crate::addresses::looks(db, address, addresses)? != crate::addresses::Looks::Fine {
            continue;
        }
        let first_time = db.execute(
            "INSERT OR IGNORE INTO caddy_found (address, found_at) VALUES (?1, ?2)",
            (address, now),
        )? == 1;
        // Already a website, an app or Bottleship's own address: remembered,
        // so that removing it later doesn't bring it back.
        if !first_time || in_use(db, address, Saving::App(None))?.is_some() {
            continue;
        }
        db.execute(
            "INSERT INTO apps (name, address, upstream, visibility, created_at, found_in_caddy)
             VALUES (?1, ?2, '', 'admins', ?3, 1)",
            (name_for(address), address, now),
        )?;
        record_system_change(
            db,
            now,
            Event::AppAdded,
            address,
            ("", "found in Caddy"),
            None,
        )?;
        added.push(address.clone());
    }
    if !added.is_empty() {
        crate::uptime::check_soon();
    }
    Ok(added)
}

/// An address as the look above would see it: a plain name, without its
/// scheme, port or path. `None` for a wildcard, a number or a placeholder.
pub(crate) fn plain_name(address: &str) -> Option<String> {
    let bare = address
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let bare = bare.split_once('/').map_or(bare, |(name, _)| name);
    let bare = match bare.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => bare,
    };
    check_address(bare, None).ok()
}

/// A site in the Caddyfile is given other addresses (2026-12-24). When one
/// of its old ones belongs to an app, the new ones are remembered as seen,
/// in the same step as the save: else the next look would take the new
/// address for a new site and add a second app, and the first could no
/// longer be changed to it. The app itself is left alone: its address is
/// the Admin's to change. A site with no app is found as before. An old
/// address written as a placeholder (`{$TV_HOST}`) hides its name from the
/// file, so whether it has an app can't be told: the new ones are
/// remembered then too. Gives the addresses it remembered, to [`forget`]
/// if the save fails.
pub(super) fn remember_moved(
    db: &Connection,
    old: &[String],
    new: &[String],
    now: i64,
) -> rusqlite::Result<Vec<String>> {
    // Only Caddy knows what a placeholder stands for.
    let mut has_app = old.iter().any(|address| address.contains('{'));
    for address in old.iter().filter_map(|address| plain_name(address)) {
        has_app |= db.query_row(
            "SELECT EXISTS (SELECT 1 FROM apps WHERE address = ?1)",
            [&address],
            |row| row.get::<_, bool>(0),
        )?;
    }
    let mut remembered = Vec::new();
    if !has_app {
        return Ok(remembered);
    }
    for address in new.iter().filter_map(|address| plain_name(address)) {
        let first_time = db.execute(
            "INSERT OR IGNORE INTO caddy_found (address, found_at) VALUES (?1, ?2)",
            (&address, now),
        )? == 1;
        if first_time {
            remembered.push(address);
        }
    }
    Ok(remembered)
}

/// Takes back what [`remember_moved`] remembered: the save didn't happen.
pub(super) fn forget(db: &Connection, addresses: &[String]) -> rusqlite::Result<()> {
    for address in addresses {
        db.execute("DELETE FROM caddy_found WHERE address = ?1", [address])?;
    }
    Ok(())
}

/// A found site with `import bottleship_gate` is Bottleship's to guard, and
/// so to test, like any app.
pub(super) fn guard_gated(db: &Connection, reading: &caddyfile::Reading) -> rusqlite::Result<()> {
    for address in reading
        .sites
        .iter()
        .filter(|site| site.gated)
        .flat_map(|site| &site.addresses)
        .filter_map(|address| check_address(address, None).ok())
    {
        db.execute(
            "UPDATE apps SET found_in_caddy = 0 WHERE address = ?1",
            [address],
        )?;
    }
    Ok(())
}

impl Caddy {
    /// Whether sites found in Caddy are added.
    pub async fn adds_found(&self) -> Result<bool, AuthError> {
        self.read(|db| Ok(read(db, SETTING)?.as_deref() != Some("off")))
            .await
    }

    pub async fn set_adds_found(
        &self,
        who: &TwoStepAdminSession,
        on: bool,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let who = who.as_admin();
        self.run(move |db| {
            let before = read(db, SETTING)?.as_deref() != Some("off");
            if before != on {
                let word = |on: bool| if on { "on" } else { "off" };
                write(db, SETTING, word(on))?;
                let change = Some((word(before), word(on)));
                record_admin_change(db, now, &who, Event::SettingChanged, SETTING, change, from)?;
            }
            Ok(())
        })
        .await
    }

    /// Looks in Caddy now and adds what is new.
    pub async fn add_found(&self, now: i64) -> Result<Vec<String>, AuthError> {
        // Not before there is an Admin: nothing is set up yet.
        let wanted = self
            .read(|db| {
                let set_up: bool =
                    db.query_row("SELECT EXISTS (SELECT 1 FROM accounts)", [], |row| {
                        row.get(0)
                    })?;
                Ok(set_up && read(db, SETTING)?.as_deref() != Some("off"))
            })
            .await?;
        if !wanted {
            return Ok(Vec::new());
        }
        let upstream = &self.paths.upstream;
        let addresses = match admin::running_config(&self.paths.admin).await {
            Ok(config) => in_running_setup(&config, upstream),
            Err(_) => match read_caddyfile(&self.paths.caddyfile).await {
                Ok(text) => in_caddyfile(&caddyfile::read(&text), upstream),
                // No Caddy here, or not one Bottleship can read: the Proxy
                // page says so.
                Err(_) => return Ok(Vec::new()),
            },
        };
        let text = read_caddyfile(&self.paths.caddyfile).await.ok();
        let reading = text.as_deref().map(caddyfile::read);
        self.run(move |db| {
            let added = add_new(db, &addresses, now)?;
            if let Some(reading) = &reading {
                guard_gated(db, reading)?;
            }
            Ok(added)
        })
        .await
    }
}

/// Looks every few minutes, for as long as Bottleship runs.
pub async fn keep_adding(caddy: Caddy) {
    tokio::time::sleep(Duration::from_secs(20)).await;
    loop {
        if let Err(error) = caddy.add_found(crate::web::now()).await {
            eprintln!("Bottleship could not add the sites it found in Caddy: {error}");
        }
        tokio::time::sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const BOTTLESHIP: &str = "localhost:8585";

    #[test]
    fn a_main_address_is_never_added_by_itself() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('caddy_domain', 'example.org')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO hub_sites (name, domain, position, created) VALUES ('Cats', 'cats.example.net', 2, 0)",
            [],
        )
        .unwrap();
        let found: Vec<String> = [
            "example.org",
            "sonarr.example.org",
            "cats.example.net",
            "dogs.example.net",
            "tv.dogs.example.net",
            "plain.example.com",
        ]
        .map(String::from)
        .to_vec();
        let added = add_new(&db, &found, 1).unwrap();
        // The two main addresses are skipped; so is the one with others of the same
        // pass under it (a site that may not exist yet). Names under them go in as before.
        assert_eq!(
            added,
            [
                "sonarr.example.org",
                "tv.dogs.example.net",
                "plain.example.com"
            ]
        );
        // None of the skipped ones is remembered, so they are looked at again.
        let remembered: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM caddy_found WHERE address IN ('example.org', 'cats.example.net', 'dogs.example.net')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(remembered, 0);
        // Another pass with an entry now under dogs.example.net: still not added by itself.
        assert!(
            add_new(&db, &["dogs.example.net".to_string()], 2)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_site_given_a_new_address_is_not_added_as_a_second_app() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let list = |all: &[&str]| all.iter().map(|a| (*a).to_string()).collect::<Vec<_>>();
        let apps = |db: &Connection| -> i64 {
            db.query_row("SELECT COUNT(*) FROM apps", [], |row| row.get(0))
                .unwrap()
        };
        // Found once, as an app.
        assert_eq!(
            add_new(&db, &list(&["jellyfin.example.com"]), 1).unwrap(),
            ["jellyfin.example.com"]
        );
        let app: i64 = db
            .query_row("SELECT id FROM apps", [], |row| row.get(0))
            .unwrap();
        // Its site gets other addresses, in every spelling the box takes.
        let old = list(&["https://jellyfin.example.com:443"]);
        let new = list(&[
            "films.example.com",
            "http://www.films.example.com:8080",
            "*.example.com",
            "{$HOME_NAME}",
        ]);
        let remembered = remember_moved(&db, &old, &new, 2).unwrap();
        assert_eq!(remembered, ["films.example.com", "www.films.example.com"]);
        // The next look adds nothing, whichever of them Caddy puts first.
        for found in ["films.example.com", "www.films.example.com"] {
            assert!(add_new(&db, &list(&[found]), 3).unwrap().is_empty());
        }
        assert_eq!(apps(&db), 1);
        // And the app can be given the new address: nothing else has it.
        let free = |db: &Connection, address: &str| {
            in_use(db, address, Saving::App(Some(app)))
                .unwrap()
                .is_none()
        };
        assert!(free(&db, "films.example.com"));
        // A save that failed takes it back: the site is found like any other.
        forget(&db, &remembered).unwrap();
        assert_eq!(
            add_new(&db, &list(&["films.example.com"]), 4).unwrap(),
            ["films.example.com"]
        );
        assert!(!free(&db, "films.example.com"));
        // A site with no app is found as before.
        let none = remember_moved(
            &db,
            &list(&["old.example.net"]),
            &list(&["new.example.net"]),
            5,
        )
        .unwrap();
        assert!(none.is_empty());
        assert_eq!(
            add_new(&db, &list(&["new.example.net"]), 6).unwrap(),
            ["new.example.net"]
        );
        // A path doesn't hide the name of the app's site.
        let with_path = remember_moved(
            &db,
            &list(&["jellyfin.example.com/films/*"]),
            &list(&["https://shows.example.com/films/*"]),
            7,
        )
        .unwrap();
        assert_eq!(with_path, ["shows.example.com"]);
        // A placeholder does: there may be an app, so the new one is remembered.
        let hidden =
            remember_moved(&db, &list(&["{$TV_HOST}"]), &list(&["tv.example.org"]), 8).unwrap();
        assert_eq!(hidden, ["tv.example.org"]);
        assert!(
            add_new(&db, &list(&["shows.example.com", "tv.example.org"]), 9)
                .unwrap()
                .is_empty()
        );
        // A wildcard or a bare port names no app.
        for old in ["*.example.org", ":8080"] {
            let none = remember_moved(&db, &list(&[old]), &list(&["other.example.org"]), 10);
            assert!(none.unwrap().is_empty(), "{old}");
        }
    }

    #[test]
    fn sites_are_found_in_what_caddy_runs() {
        let config = serde_json::json!({"apps": {"http": {"servers": {"srv0": {"routes": [
            // An ordinary site, as the Caddyfile makes it.
            {"match": [{"host": ["sonarr.example.com", "www.sonarr.example.com"]}], "handle": [
                {"handler": "subroute", "routes": [{"handle": [
                    {"handler": "reverse_proxy", "upstreams": [{"dial": "localhost:8989"}]}]}]}]},
            // One wildcard site, with an app per route inside it.
            {"match": [{"host": ["*.example.com"]}], "handle": [{"handler": "subroute", "routes": [
                {"match": [{"host": ["tv.example.com"]}], "handle": [{"handler": "subroute", "routes": [
                    {"handle": [{"handler": "reverse_proxy", "upstreams": [{"dial": "localhost:8096"}]}]}]}]},
                {"handle": [{"handler": "static_response", "abort": true}]}]}]},
            // Files.
            {"match": [{"host": ["example.org"]}], "handle": [{"handler": "file_server"}]},
            // Bottleship itself, a redirect, and a site that only asks.
            {"match": [{"host": ["home.example.com"]}], "handle": [
                {"handler": "reverse_proxy", "upstreams": [{"dial": BOTTLESHIP}]}]},
            {"match": [{"host": ["old.example.com"]}], "handle": [{"handler": "static_response"}]},
            {"match": [{"host": ["ask.example.com"]}], "handle": [
                {"handler": "reverse_proxy", "handle_response": [], "upstreams": [{"dial": "localhost:9091"}]}]}
        ]}}}}});
        assert_eq!(
            in_running_setup(&config.to_string(), BOTTLESHIP),
            ["sonarr.example.com", "tv.example.com", "example.org"]
        );
        for odd in [
            "",
            "null",
            "[]",
            "{\"apps\": 3}",
            "{\"apps\":{\"http\":{\"servers\":{\"s\":{\"routes\":[1]}}}}}",
        ] {
            assert!(in_running_setup(odd, BOTTLESHIP).is_empty(), "{odd}");
        }
    }

    #[test]
    fn sites_are_found_in_a_caddyfile() {
        let reading = caddyfile::read(
            "{\n\temail me@example.com\n}\n\
             http://radarr.example.com:80, r.example.com {\n\treverse_proxy localhost:7878\n}\n\
             :8080 {\n\treverse_proxy localhost:1\n}\n\
             {$HOST} {\n\treverse_proxy localhost:2\n}\n\
             home.example.com {\n\treverse_proxy localhost:8585\n}\n",
        );
        assert_eq!(in_caddyfile(&reading, BOTTLESHIP), ["radarr.example.com"]);
    }

    #[test]
    fn names_are_made_from_addresses() {
        assert_eq!(name_for("home-assistant.example.com"), "Home Assistant");
        assert_eq!(name_for("sonarr.example.com"), "Sonarr");
        assert_eq!(name_for("example.com"), "example.com");
        assert_eq!(name_for("www.example.com"), "www.example.com");
    }
}
