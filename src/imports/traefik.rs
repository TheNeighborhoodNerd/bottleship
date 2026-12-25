//! The web addresses a running Traefik serves (0.0.6): one question to its
//! API, `/api/rawdata`, which holds what came from container labels and from
//! settings files alike. Only reads.
//!
//! That answer also holds what must not get out, such as the password hashes
//! of `basicAuth`. Only the fields named here are decoded, and only an
//! address without a name, password or path is kept of a server.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use serde::Deserialize;
use serde::de::IgnoredAny;

use super::words;
use crate::caddy::bring::{File, Left, MAX_SITES, SignIn, Site, Why, asked_at};
use crate::fetch::{self, AppAddress, FetchError, Request};
use crate::sites::check_address;

/// The most of its answer read: a few hundred routers are well under 1 MB.
const MAX_ANSWER: usize = 8 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(15);
/// A rule longer than this, or nested deeper, isn't read.
const LONGEST_RULE: usize = 8 * 1024;
const DEEPEST: usize = 32;
/// Services and middlewares that name others.
const NAMES_DEEP: usize = 5;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    /// Always there: Traefik's own dashboard has one.
    routers: BTreeMap<String, Router>,
    #[serde(default)]
    services: BTreeMap<String, Service>,
    #[serde(default)]
    middlewares: BTreeMap<String, Middleware>,
    #[serde(default)]
    tcp_routers: BTreeMap<String, IgnoredAny>,
    #[serde(default)]
    udp_routers: BTreeMap<String, IgnoredAny>,
}

#[derive(Deserialize)]
struct Router {
    #[serde(default)]
    rule: String,
    #[serde(default)]
    service: String,
    #[serde(default)]
    middlewares: Vec<String>,
    #[serde(default)]
    status: String,
    tls: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Service {
    load_balancer: Option<Servers>,
    weighted: Option<Weighted>,
    mirroring: Option<Named>,
    failover: Option<Named>,
}

#[derive(Deserialize)]
struct Servers {
    #[serde(default)]
    servers: Vec<Server>,
}

#[derive(Deserialize)]
struct Server {
    #[serde(default)]
    url: String,
}

#[derive(Deserialize)]
struct Weighted {
    #[serde(default)]
    services: Vec<OneName>,
}

#[derive(Deserialize)]
struct OneName {
    name: String,
}

#[derive(Deserialize)]
struct Named {
    service: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Middleware {
    forward_auth: Option<ForwardAuth>,
    basic_auth: Option<IgnoredAny>,
    digest_auth: Option<IgnoredAny>,
    chain: Option<Chain>,
    redirect_scheme: Option<IgnoredAny>,
    redirect_regex: Option<IgnoredAny>,
    /// Someone else's code: some of these are sign-ins.
    plugin: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct ForwardAuth {
    #[serde(default)]
    address: String,
}

#[derive(Deserialize)]
struct Chain {
    #[serde(default)]
    middlewares: Vec<String>,
}

/// The answer isn't Traefik's.
#[derive(Debug, PartialEq, Eq)]
pub struct NotTraefik;

/// Asks the Traefik at `typed` for its addresses. The name and password are
/// for a dashboard that asks for them; they are sent once and not kept.
/// `own`: where Bottleship answers, as a proxy reaches it.
pub async fn ask(typed: &str, name: &str, password: &str, own: &str) -> Result<File, String> {
    let mut address = AppAddress::parse_connection(typed)
        .ok_or_else(|| words::TRAEFIK_ADDRESS_BAD.to_string())?;
    // As copied from the browser with the dashboard open.
    for page in ["/dashboard", "/api"] {
        if let Some(base) = address.base.strip_suffix(page) {
            address.base = base.to_string();
        }
    }
    let sign_in = {
        use base64::Engine;
        let both = format!("{name}:{password}");
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(both)
        )
    };
    let with_name = [("Authorization", sign_in.as_str())];
    let asked = fetch::send_long(
        &address,
        &Request {
            method: "GET",
            path: "/api/rawdata",
            headers: if name.is_empty() { &[] } else { &with_name },
            json: None,
            form: None,
        },
        None,
        WAIT,
        MAX_ANSWER,
    )
    .await;
    let (status, body) = asked.map_err(|error| match error {
        // Nothing was sent: the name and password only go to a certificate
        // this server trusts.
        FetchError::Unreachable(why) if why.starts_with("TLS:") => {
            words::TRAEFIK_CERTIFICATE.to_string()
        }
        error => words::traefik_no_answer(&error.to_string()),
    })?;
    match status {
        200 => {}
        401 | 403 => return Err(words::TRAEFIK_PASSWORD.to_string()),
        300..=399 => return Err(words::TRAEFIK_MOVED.to_string()),
        404 => return Err(words::TRAEFIK_NO_API.to_string()),
        other => return Err(words::traefik_answered(other)),
    }
    let own = own.to_string();
    // Reading it is CPU work: off the request threads.
    tokio::task::spawn_blocking(move || read(&body, &own))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| words::TRAEFIK_NOT_ONE.to_string())
}

/// One way a rule can be true.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Way {
    pub(crate) host: Option<String>,
    /// A pattern of names instead of a name.
    pattern: Option<String>,
    /// Only a part of the address, such as `/api`.
    part: bool,
}

/// Where an address leads, by the router that serves most of it.
struct Best<'a> {
    /// Lower is better: the whole address, working, no redirect, https.
    rank: (bool, bool, bool, bool),
    name: &'a str,
    router: &'a Router,
}

/// Reads the answer to `/api/rawdata`.
pub fn read(body: &[u8], own: &str) -> Result<File, NotTraefik> {
    let raw: Raw = serde_json::from_slice(body).map_err(|_| NotTraefik)?;
    let mut left: Vec<(String, Why)> = Vec::new();
    let mut found: BTreeMap<String, Best<'_>> = BTreeMap::new();
    for (name, router) in &raw.routers {
        if name.ends_with("@internal") {
            continue;
        }
        let Some(ways) = ways(&router.rule) else {
            left.push((name.clone(), Why::Rule));
            continue;
        };
        if ways.iter().all(|way| way.host.is_none()) {
            let pattern = ways.iter().find_map(|way| way.pattern.as_deref());
            left.push(match pattern {
                Some(pattern) => (format!("{name} {pattern}"), Why::Pattern),
                None => (name.clone(), Why::NoAddress),
            });
            continue;
        }
        for way in &ways {
            let Some(host) = &way.host else { continue };
            let Ok(address) = check_address(host, None) else {
                left.push((format!("{name} {host}"), Why::NotAName));
                continue;
            };
            let rank = (
                way.part,
                router.status == "disabled",
                redirects(&raw, name, &router.middlewares, 0),
                router.tls.is_none(),
            );
            let better = found.get(&address).is_none_or(|best| rank < best.rank);
            if better {
                found.insert(address, Best { rank, name, router });
            }
        }
    }
    let mut file = File::default();
    for (address, best) in found {
        let ends = ends(&raw, best.name, &best.router.service, 0);
        let why = if best.rank.0 {
            Some(Why::OnlyAPart)
        } else if ends == Ends::Answer {
            Some(Why::NoApp)
        } else if best.rank.1 || ends == Ends::Nowhere {
            Some(Why::NotWorking)
        } else if file.sites.len() >= MAX_SITES {
            Some(Why::TooMany)
        } else {
            None
        };
        if let Some(why) = why {
            left.push((format!("{} {address}", best.name), why));
            continue;
        }
        let to = match ends {
            Ends::At(to) => Some(to),
            _ => None,
        };
        if to.as_deref() == Some(own) {
            continue;
        }
        let sign_in = sign_in(&raw, best.name, &best.router.middlewares, 0);
        file.sites
            .push(Site::listed(address, to, sign_in.unwrap_or(SignIn::None)));
    }
    for name in raw.tcp_routers.keys().chain(raw.udp_routers.keys()) {
        left.push((name.clone(), Why::NotWeb));
    }
    // One rule can name the same address in several ways.
    let mut told = HashSet::new();
    left.retain(|(what, _)| told.insert(what.clone()));
    file.left = left
        .into_iter()
        .take(MAX_SITES)
        .map(|(what, why)| Left::named(&what, why))
        .collect();
    Ok(file)
}

/// Where a service leads in the end.
#[derive(Debug, PartialEq, Eq)]
enum Ends {
    /// `jellyfin:8096`, or `https://nas:5001`.
    At(String),
    /// Traefik's own dashboard.
    Dashboard,
    /// Nothing behind it: Traefik answers by itself.
    Answer,
    Nowhere,
}

/// A name as another part writes it: without `@`, it is from the same place.
pub(crate) fn full(name: &str, from: &str) -> String {
    match (name.contains('@'), from.rsplit_once('@')) {
        (false, Some((_, place))) => format!("{name}@{place}"),
        _ => name.to_string(),
    }
}

fn ends(raw: &Raw, from: &str, service: &str, deep: usize) -> Ends {
    let name = full(service, from);
    match name.as_str() {
        "api@internal" | "dashboard@internal" => return Ends::Dashboard,
        internal if internal.ends_with("@internal") => return Ends::Answer,
        _ => {}
    }
    let Some(service) = raw.services.get(&name).filter(|_| deep < NAMES_DEEP) else {
        return Ends::Nowhere;
    };
    if let Some(balancer) = &service.load_balancer {
        return balancer
            .servers
            .iter()
            .find_map(|server| place(&server.url))
            .map_or(Ends::Nowhere, Ends::At);
    }
    let next = service
        .weighted
        .as_ref()
        .and_then(|weighted| weighted.services.first())
        .map(|one| &one.name)
        .or_else(|| service.mirroring.as_ref().map(|named| &named.service))
        .or_else(|| service.failover.as_ref().map(|named| &named.service));
    next.map_or(Ends::Nowhere, |next| ends(raw, &name, next, deep + 1))
}

/// A server's machine and port, and nothing else its address may hold.
fn place(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let host = url.host_str()?;
    let port = url.port_or_known_default()?;
    let scheme = if url.scheme() == "https" {
        "https://"
    } else {
        ""
    };
    Some(format!("{scheme}{host}:{port}"))
}

fn redirects(raw: &Raw, from: &str, names: &[String], deep: usize) -> bool {
    deep < NAMES_DEEP
        && names.iter().any(|name| {
            let name = full(name, from);
            raw.middlewares.get(&name).is_some_and(|one| {
                one.redirect_scheme.is_some()
                    || one.redirect_regex.is_some()
                    || one
                        .chain
                        .as_ref()
                        .is_some_and(|chain| redirects(raw, &name, &chain.middlewares, deep + 1))
            })
        })
}

/// The first sign-in a visitor meets.
fn sign_in(raw: &Raw, from: &str, names: &[String], deep: usize) -> Option<SignIn> {
    if deep >= NAMES_DEEP {
        return Some(SignIn::Unknown);
    }
    let mut plugin = None;
    for name in names {
        let name = full(name, from);
        // One it doesn't have: Traefik doesn't serve that router anyway.
        let Some(one) = raw.middlewares.get(&name) else {
            continue;
        };
        if let Some(asks) = &one.forward_auth {
            let path = url::Url::parse(&asks.address).map_or_else(
                |_| String::new(),
                |url| match url.query() {
                    Some(query) => format!("{}?{query}", url.path()),
                    None => url.path().to_string(),
                },
            );
            return Some(asked_at(&path));
        }
        if one.basic_auth.is_some() || one.digest_auth.is_some() {
            return Some(SignIn::Password);
        }
        if let Some(chain) = &one.chain
            && let Some(found) = sign_in(raw, &name, &chain.middlewares, deep + 1)
        {
            return Some(found);
        }
        if one.plugin.is_some() {
            plugin = Some(SignIn::Unknown);
        }
    }
    plugin
}

/// Every way a rule can be true; `None` when it can't be read.
pub(crate) fn ways(rule: &str) -> Option<Vec<Way>> {
    if rule.len() > LONGEST_RULE {
        return None;
    }
    let mut reader = Rule { rest: rule };
    let ways = reader.either(0)?;
    reader.rest.trim_start().is_empty().then_some(ways)
}

/// Reads a rule: ``Host(`a.example.com`) && !PathPrefix(`/x`)``.
struct Rule<'a> {
    rest: &'a str,
}

impl<'a> Rule<'a> {
    fn takes(&mut self, sign: &str) -> bool {
        let rest = self.rest.trim_start();
        match rest.strip_prefix(sign) {
            Some(after) => {
                self.rest = after;
                true
            }
            None => false,
        }
    }

    fn either(&mut self, deep: usize) -> Option<Vec<Way>> {
        let mut ways = self.both(deep)?;
        while self.takes("||") {
            ways.extend(self.both(deep)?);
            if ways.len() > MAX_SITES {
                return None;
            }
        }
        Some(ways)
    }

    fn both(&mut self, deep: usize) -> Option<Vec<Way>> {
        let mut ways = self.one(deep)?;
        while self.takes("&&") {
            let more = self.one(deep)?;
            if ways.len() * more.len() > MAX_SITES {
                return None;
            }
            ways = ways
                .iter()
                .flat_map(|way| {
                    more.iter().map(|other| Way {
                        host: way.host.clone().or_else(|| other.host.clone()),
                        pattern: way.pattern.clone().or_else(|| other.pattern.clone()),
                        part: way.part || other.part,
                    })
                })
                .collect();
        }
        Some(ways)
    }

    fn one(&mut self, deep: usize) -> Option<Vec<Way>> {
        if deep > DEEPEST {
            return None;
        }
        if self.takes("!") {
            // What it isn't names no address.
            self.one(deep + 1)?;
            return Some(vec![Way::default()]);
        }
        if self.takes("(") {
            let ways = self.either(deep + 1)?;
            return self.takes(")").then_some(ways);
        }
        self.rest = self.rest.trim_start();
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        self.rest = rest;
        if name.is_empty() || !self.takes("(") {
            return None;
        }
        let mut given = Vec::new();
        while !self.takes(")") {
            given.push(self.text()?);
            self.takes(",");
        }
        Some(match name.to_ascii_lowercase().as_str() {
            "host" | "hostheader" => given
                .iter()
                .map(|host| Way {
                    host: Some((*host).to_string()),
                    ..Way::default()
                })
                .collect(),
            "hostregexp" => vec![Way {
                pattern: Some(given.first().copied().unwrap_or_default().to_string()),
                ..Way::default()
            }],
            "path" | "pathprefix" | "pathregexp" => vec![Way {
                part: given != ["/"],
                ..Way::default()
            }],
            _ => vec![Way::default()],
        })
    }

    /// A text between backquotes or quotes.
    fn text(&mut self) -> Option<&'a str> {
        let rest = self.rest.trim_start();
        let quote = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '`' | '"' | '\''))?;
        let (text, after) = rest.get(1..)?.split_once(quote)?;
        self.rest = after;
        Some(text)
    }
}

#[cfg(test)]
#[path = "traefik_tests.rs"]
mod tests;
