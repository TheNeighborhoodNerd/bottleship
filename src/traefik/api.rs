//! What the running Traefik says about itself: its version, its entry points
//! and its routers. Only reads, and decodes only the fields named here (the
//! answer also holds password hashes of others).

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};

use super::settings::{self, Entries, PRIORITY, Settings};
use crate::fetch::{self, AppAddress, FetchError, Request};
use crate::imports::traefik::{full, ways};

const MAX_ANSWER: usize = 8 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(5);

/// Where the API is, and the name and password of a dashboard that asks.
#[derive(Clone)]
pub struct Api {
    address: AppAddress,
    sign_in: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    Unreachable(String),
    /// It asks for a name and password, or refuses these.
    Password,
    /// It answers, and its API is off or elsewhere.
    NoApi(u16),
    NotTraefik,
    /// Not version 3.
    Version(String),
}

/// Everything read at once.
#[derive(Debug, Clone, Default)]
pub struct Running {
    pub version: String,
    pub raw: Raw,
    entries: Vec<Entry>,
    /// The API answered without a name and password.
    pub open: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Raw {
    routers: BTreeMap<String, Router>,
    #[serde(default)]
    middlewares: BTreeMap<String, Middleware>,
    #[serde(default)]
    tcp_routers: BTreeMap<String, TcpRouter>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Router {
    rule: String,
    service: String,
    middlewares: Vec<String>,
    priority: i64,
    status: String,
    error: Vec<String>,
    /// The entry points it is really on.
    using: Vec<String>,
    tls: Option<Tls>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Tls {
    cert_resolver: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct TcpRouter {
    rule: String,
    status: String,
    using: Vec<String>,
    tls: Option<Tls>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Middleware {
    headers: Option<Headers>,
    forward_auth: Option<ForwardAuth>,
    basic_auth: Option<IgnoredAny>,
    digest_auth: Option<IgnoredAny>,
    chain: Option<Chain>,
    /// What else it is, by name only.
    #[serde(flatten)]
    rest: BTreeMap<String, IgnoredAny>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Chain {
    middlewares: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Headers {
    custom_request_headers: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ForwardAuth {
    address: String,
    auth_response_headers: Vec<String>,
    auth_response_headers_regex: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Entry {
    name: String,
    address: String,
    forwarded_headers: Trusts,
    proxy_protocol: Option<Trusts>,
    http: EntryHttp,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Trusts {
    insecure: bool,
    #[serde(rename = "trustedIPs")]
    trusted_ips: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct EntryHttp {
    /// They run before those of the router.
    middlewares: Vec<String>,
    tls: Option<Tls>,
}

#[derive(Deserialize)]
struct Version {
    #[serde(rename = "Version")]
    version: String,
}

impl Api {
    /// `None`: not an address Bottleship can ask.
    pub fn new(typed: &str, name: &str, password: &str) -> Option<Self> {
        use base64::Engine;
        let mut address = AppAddress::parse_connection(typed)?;
        // As copied from the browser with the dashboard open.
        for page in ["/dashboard", "/api"] {
            if let Some(base) = address.base.strip_suffix(page) {
                address.base = base.to_string();
            }
        }
        let sign_in = (!name.is_empty()).then(|| {
            let both = [name, ":", password].concat();
            let both = base64::engine::general_purpose::STANDARD.encode(both);
            ["Basic ", &both].concat()
        });
        Some(Self { address, sign_in })
    }

    /// Reads it all. A Traefik that isn't version 3 is refused before
    /// anything else is asked.
    pub async fn running(&self) -> Result<Running, ApiError> {
        // First without the password: whether it is needed says who can read
        // Bottleship's key there.
        let open = match self.read::<Version>("/api/version", false).await {
            Ok(_) => true,
            Err(ApiError::Password) if self.sign_in.is_some() => false,
            Err(error) => return Err(error),
        };
        let Version { version } = self.read("/api/version", !open).await?;
        if version.trim_start_matches('v').split('.').next() != Some("3") {
            return Err(ApiError::Version(version));
        }
        let (entries, raw) = tokio::join!(
            self.read("/api/entrypoints", !open),
            self.read("/api/rawdata", !open)
        );
        Ok(Running {
            version,
            raw: raw?,
            entries: entries?,
            open,
        })
    }

    async fn read<T: DeserializeOwned>(&self, path: &str, signed_in: bool) -> Result<T, ApiError> {
        let with = self
            .sign_in
            .as_deref()
            .filter(|_| signed_in)
            .map(|sign_in| ("Authorization", sign_in));
        let request = Request {
            method: "GET",
            path,
            headers: with.as_slice(),
            json: None,
            form: None,
        };
        let (status, body) = fetch::send_long(&self.address, &request, None, WAIT, MAX_ANSWER)
            .await
            .map_err(|error| match error {
                FetchError::BadAnswer => ApiError::NotTraefik,
                error => ApiError::Unreachable(error.to_string()),
            })?;
        match status {
            200 => serde_json::from_slice(&body).map_err(|_| ApiError::NotTraefik),
            // A sign-in page in front sends people elsewhere.
            300..=399 | 401 | 403 => Err(ApiError::Password),
            other => Err(ApiError::NoApi(other)),
        }
    }
}

/// An entry point that believes whatever a visitor says about their address,
/// and the start setting that does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Believes {
    pub entry: String,
    pub setting: String,
    /// The middleware that changes what Bottleship is told, when it is one.
    pub by: Option<String>,
}

/// A middleware on an entry point that Bottleship lives with, but that the
/// owner should know of: it runs before Bottleship's sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct First {
    pub entry: String,
    pub name: String,
    /// It lets in or turns away by itself. Otherwise nobody can tell what it
    /// does.
    pub asks: bool,
}

/// What a middleware before Bottleship's own can do to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    Harmless,
    Unknown,
    Asks,
    /// Another visitor, address or path than the real one.
    Changes,
}

/// Whose router it is.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Whose {
    #[default]
    Other,
    /// From the settings the Proxy page gives to paste (`other_proxies.rs`):
    /// to take out before Bottleship writes its own file.
    Pasted,
    /// Bottleship's own, but changed.
    Ours,
}

/// Someone else's router that could answer for one of Bottleship's names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Rival {
    pub router: String,
    /// The name; `*` when it could be any.
    pub name: String,
    #[serde(default)]
    pub whose: Whose,
}

/// Who can read Bottleship's key in Traefik's API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readers {
    /// It asks for a password.
    Asked,
    /// Whoever reaches the API's own port.
    Port,
    /// Whoever reaches this router: it leads to the API and asks nothing.
    Router(String),
}

impl Running {
    /// A router from a settings file, under the name it has there. Traefik
    /// splits off a copy for each entry point with http settings of its own
    /// (tls, middlewares), called `websecure-` and the name.
    fn in_file<'a>(
        &self,
        whole: &'a str,
        router: &Router,
        is_it: impl Fn(&str) -> bool,
    ) -> Option<&'a str> {
        let name = whole.strip_suffix("@file")?;
        if is_it(name) {
            return Some(name);
        }
        self.entries
            .iter()
            .filter(|entry| router.using == [entry.name.as_str()])
            .filter_map(|entry| name.strip_prefix(&entry.name)?.strip_prefix('-'))
            .find(|name| is_it(name))
    }

    /// The name in Bottleship's file, when it is from there.
    fn own_name<'a>(&self, prefix: &str, whole: &'a str, router: &Router) -> Option<&'a str> {
        self.in_file(whole, router, |name| settings::is_router_name(prefix, name))
    }

    /// Bottleship's routers: the name in its file, the one Traefik uses, and
    /// what Traefik says about it.
    fn own_routers<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a str, &'a Router)> {
        self.raw.routers.iter().filter_map(move |(whole, router)| {
            let name = self.own_name(prefix, whole, router)?;
            Some((name, whole.as_str(), router))
        })
    }

    fn whose(&self, whole: &str, router: &Router) -> Whose {
        match self.in_file(whole, router, |name| name.starts_with("bottleship")) {
            Some(_) => Whose::Pasted,
            None => Whose::Other,
        }
    }

    /// What Traefik puts before a router's own middlewares: those of the entry
    /// point it is on. One that is on more has none, because each entry point
    /// with settings gets its copy.
    fn before(&self, router: &Router) -> &[String] {
        let [on] = router.using.as_slice() else {
            return &[];
        };
        self.entries
            .iter()
            .find(|entry| entry.name == *on)
            .map_or(&[], |entry| &entry.http.middlewares)
    }

    /// What this middleware does to the ones after it.
    fn effect(&self, name: &str, deep: usize) -> Effect {
        // A chain can name itself.
        let Some(one) = self.raw.middlewares.get(name).filter(|_| deep < 10) else {
            return Effect::Unknown;
        };
        let tells = |header: &str| {
            let header = header.to_ascii_lowercase();
            ["x-forwarded-", "x-bottleship-"]
                .iter()
                .any(|start| header.starts_with(start))
                || matches!(
                    header.as_str(),
                    "x-real-ip" | "forwarded" | "host" | "cookie"
                )
        };
        let changes = one.headers.as_ref().is_some_and(|headers| {
            headers.custom_request_headers.iter().any(|(name, value)| {
                // Common, and only says what is true there.
                let https = name.eq_ignore_ascii_case("x-forwarded-proto") && value == "https";
                tells(name) && !https
            })
        }) || one.forward_auth.as_ref().is_some_and(|asked| {
            asked.auth_response_headers.iter().any(|name| tells(name))
                || could_tell(&asked.auth_response_headers_regex)
        });
        let is = |kinds: &[&str]| kinds.iter().any(|kind| one.rest.contains_key(*kind));
        let path = [
            "addPrefix",
            "stripPrefix",
            "stripPrefixRegex",
            "replacePath",
            "replacePathRegex",
        ];
        if changes || is(&path) {
            return Effect::Changes;
        }
        let asks = one.basic_auth.is_some()
            || one.digest_auth.is_some()
            || one.forward_auth.is_some()
            || is(&["ipAllowList", "ipWhiteList"]);
        if asks {
            return Effect::Asks;
        }
        if let Some(chain) = &one.chain {
            let all = chain.middlewares.iter();
            return all
                .map(|name| self.effect(name, deep + 1))
                .max()
                .unwrap_or(Effect::Harmless);
        }
        let known = [
            "buffering",
            "circuitBreaker",
            "compress",
            "contentType",
            "encodedCharacters",
            "errors",
            "grpcWeb",
            "inFlightReq",
            "passTLSClientCert",
            "rateLimit",
            "redirectRegex",
            "redirectScheme",
            "retry",
        ];
        if one.headers.is_some() || is(&known) {
            Effect::Harmless
        } else {
            Effect::Unknown
        }
    }

    fn on_entries(&self) -> impl Iterator<Item = (&str, &str, Effect)> {
        self.entries.iter().flat_map(move |entry| {
            let all = entry.http.middlewares.iter();
            all.map(move |name| (entry.name.as_str(), name.as_str(), self.effect(name, 0)))
        })
    }

    /// Middlewares on an entry point that the owner should know of. Those that
    /// change what Bottleship is told are in [`Self::believes`].
    pub fn first(&self) -> Vec<First> {
        self.on_entries()
            .filter(|(.., effect)| matches!(effect, Effect::Asks | Effect::Unknown))
            .map(|(entry, name, effect)| First {
                entry: entry.into(),
                name: name.into(),
                asks: effect == Effect::Asks,
            })
            .collect()
    }

    pub fn entries(&self) -> Entries {
        let web = || {
            self.entries
                .iter()
                .filter(|entry| !entry.address.ends_with("/udp"))
        };
        Entries {
            all: web().map(|entry| entry.name.clone()).collect(),
            plain: web()
                .filter(|entry| entry.http.tls.is_none())
                .map(|entry| entry.name.clone())
                .collect(),
        }
    }

    /// The certificate resolver for Bottleship's addresses when nobody chose
    /// one: that of an entry point, which Traefik doesn't use for a router
    /// with tls of its own (3.3.7 and 3.8.3), else the one most of the owner's
    /// routers use.
    pub fn usual_resolver(&self) -> Option<String> {
        let of_entry = self
            .entries
            .iter()
            .filter_map(|entry| entry.http.tls.as_ref())
            .map(|tls| &tls.cert_resolver)
            .find(|name| !name.is_empty());
        if let Some(name) = of_entry {
            return Some(name.clone());
        }
        let used = |name: &str| {
            let tls = self.raw.routers.values().filter_map(|one| one.tls.as_ref());
            tls.filter(|tls| tls.cert_resolver == name).count()
        };
        // The first by name among equals.
        self.resolvers()
            .into_iter()
            .rev()
            .max_by_key(|name| used(name))
    }

    /// The certificate resolvers in use, to choose from.
    pub fn resolvers(&self) -> Vec<String> {
        let mut found: Vec<String> = self
            .raw
            .routers
            .values()
            .map(|router| &router.tls)
            .chain(self.entries.iter().map(|entry| &entry.http.tls))
            .flatten()
            .map(|tls| tls.cert_resolver.clone())
            .filter(|name| !name.is_empty())
            .collect();
        found.sort();
        found.dedup();
        found
    }

    /// Entry points where a visitor can make up an address.
    pub fn believes(&self) -> Vec<Believes> {
        let everyone = |trusts: &Trusts| trusts.trusted_ips.iter().any(|ip| ip.ends_with("/0"));
        let mut found = Vec::new();
        for entry in &self.entries {
            let of = |part: &str, trusts: &Trusts| {
                let setting = if trusts.insecure {
                    "insecure"
                } else if everyone(trusts) {
                    "trustedIPs"
                } else {
                    return None;
                };
                Some(Believes {
                    entry: entry.name.clone(),
                    setting: format!("entryPoints.{}.{part}.{setting}", entry.name),
                    by: None,
                })
            };
            found.extend(of("forwardedHeaders", &entry.forwarded_headers));
            found.extend(
                entry
                    .proxy_protocol
                    .as_ref()
                    .and_then(|trusts| of("proxyProtocol", trusts)),
            );
        }
        let changes = self
            .on_entries()
            .filter(|(.., effect)| *effect == Effect::Changes);
        found.extend(changes.map(|(entry, name, _)| Believes {
            entry: entry.into(),
            setting: format!("entryPoints.{entry}.http.middlewares: {name}"),
            by: Some(name.into()),
        }));
        found
    }

    pub fn readers(&self) -> Readers {
        if !self.open {
            return Readers::Asked;
        }
        self.raw
            .routers
            .iter()
            .find(|(name, router)| {
                !name.ends_with("@internal")
                    && matches!(
                        router.service.as_str(),
                        "api@internal" | "dashboard@internal"
                    )
                    && !router
                        .middlewares
                        .iter()
                        .any(|one| self.asks(&full(one, name)))
            })
            .map_or(Readers::Port, |(name, _)| Readers::Router(name.clone()))
    }

    /// Whether a middleware asks who is there. A chain counts as not asking:
    /// better one warning too many.
    fn asks(&self, name: &str) -> bool {
        self.raw.middlewares.get(name).is_some_and(|one| {
            one.basic_auth.is_some() || one.digest_auth.is_some() || one.forward_auth.is_some()
        })
    }

    /// Whether Traefik took exactly this file; else what it says instead.
    pub fn took(&self, settings: &Settings, key: &str) -> Result<(), Vec<String>> {
        let mut wrong = Vec::new();
        if !self.raw.middlewares.contains_key(&ours(&settings.mark)) {
            wrong.push(settings.mark.clone());
        }
        for wanted in &settings.routers {
            let middlewares: Vec<String> = wanted.middlewares.iter().map(|one| ours(one)).collect();
            let there: Vec<&Router> = self
                .own_routers(&settings.prefix)
                .filter(|(name, ..)| *name == wanted.name)
                .map(|(.., router)| router)
                .collect();
            let failed: Vec<&str> = there
                .iter()
                .flat_map(|router| router.error.iter().map(String::as_str))
                .collect();
            let as_wanted = |router: &&Router| {
                router.status == "enabled"
                    && router.rule == wanted.rule
                    && router.service.trim_end_matches("@file") == wanted.service
                    && router.priority == wanted.priority
                    && router.middlewares == [self.before(router), &middlewares].concat()
            };
            let on_all = wanted
                .entries
                .iter()
                .all(|entry| there.iter().any(|router| router.using.contains(entry)));
            if !failed.is_empty() {
                wrong.push([&wanted.name, ": ", &failed.join(", ")].concat());
            } else if !on_all || !there.iter().all(as_wanted) {
                wrong.push(wanted.name.clone());
            }
        }
        // Nor any that isn't in the file.
        for (name, ..) in self.own_routers(&settings.prefix) {
            let known = settings.routers.iter().any(|wanted| wanted.name == name);
            if !known && !wrong.iter().any(|one| one == name) {
                wrong.push(name.to_string());
            }
        }
        // What the names stand for: a changed file could keep them.
        let sends_key = self
            .raw
            .middlewares
            .get(&ours(&[&settings.prefix, settings::KEY].concat()))
            .and_then(|one| one.headers.as_ref())
            .and_then(|headers| {
                headers
                    .custom_request_headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(crate::net::PROXY_KEY_HEADER))
            })
            .is_some_and(|(_, sent)| sent == key);
        if !sends_key {
            wrong.push(settings::KEY.to_string());
        }
        let checks = self
            .raw
            .middlewares
            .get(&ours(&[&settings.prefix, settings::GATE].concat()))
            .and_then(|one| one.forward_auth.as_ref())
            .is_some_and(|asked| {
                asked.address == settings.gate
                    && asked
                        .auth_response_headers
                        .iter()
                        .any(|name| name == "Cookie")
            });
        if !checks {
            wrong.push(settings::GATE.to_string());
        }
        if wrong.is_empty() { Ok(()) } else { Err(wrong) }
    }

    /// Bottleship's own routers to an app that no longer ask it who may come
    /// in: its file, or a name in it, was changed.
    pub fn ungated(&self, prefix: &str) -> Vec<Rival> {
        let gate = ours(&[prefix, settings::GATE].concat());
        let asks = self
            .raw
            .middlewares
            .get(&gate)
            .and_then(|one| one.forward_auth.as_ref())
            .is_some_and(|asked| asked.address.ends_with(crate::web::gate::GATE_CHECK_PATH));
        let apps = [prefix, "app-"].concat();
        // Once for each app, however many entry points it is on.
        let mut told = HashSet::new();
        self.own_routers(prefix)
            .filter(|(name, _, router)| {
                name.starts_with(&apps)
                    && !name.ends_with("-pass")
                    && !name.ends_with("-http")
                    && !(asks && router.middlewares.contains(&gate))
            })
            .map(|(.., whole, router)| Rival {
                router: whole.to_string(),
                name: ways(&router.rule)
                    .and_then(|ways| ways.into_iter().find_map(|way| way.host))
                    .unwrap_or_else(|| "*".into()),
                whose: Whose::Ours,
            })
            .filter(|rival| told.insert(rival.name.clone()))
            .collect()
    }

    /// Whether the file with this mark is the one in use.
    pub fn has_mark(&self, mark: &str) -> bool {
        self.raw.middlewares.contains_key(&ours(mark))
    }

    /// Whether any file of this Bottleship's is in use.
    pub fn has_ours(&self, prefix: &str) -> bool {
        self.raw
            .middlewares
            .keys()
            .any(|name| is_ours(prefix, name))
    }

    /// Whether every router of Bottleship's is there without a fault.
    pub fn ours_all_work(&self, prefix: &str) -> bool {
        self.own_routers(prefix)
            .all(|(.., router)| router.status == "enabled" && router.error.is_empty())
    }

    /// Routers that would answer for one of `names` without Bottleship's file:
    /// also those for any name, which its priority beats until then.
    pub fn without_ours(&self, prefix: &str, names: &[String]) -> Vec<Rival> {
        let mut found = self.rivals(prefix, names);
        let catch_all = self.raw.routers.iter().filter(|(name, router)| {
            self.own_name(prefix, name, router).is_none()
                && !name.ends_with("@internal")
                // To Traefik's own API or ping, so never to an app.
                && !router.service.ends_with("@internal")
                && router.status != "disabled"
                && ways(&router.rule).is_none_or(|ways| ways.iter().any(|way| way.host.is_none()))
        });
        let tcp = self.raw.tcp_routers.iter().filter(|(_, router)| {
            router.status != "disabled"
                && (!router.rule.contains("HostSNI(") || router.rule.contains("`*`"))
        });
        for name in catch_all
            .map(|(name, _)| name)
            .chain(tcp.map(|(name, _)| name))
        {
            let rival = Rival {
                router: name.clone(),
                name: "*".into(),
                whose: Whose::Other,
            };
            if !found.contains(&rival) {
                found.push(rival);
            }
        }
        found
    }

    /// Routers of others that could answer for one of `names`: those that
    /// name it, on whatever entry point and with whatever priority (it would
    /// open the moment Bottleship's file is gone), and those for any name
    /// that Bottleship's priority or entry points don't beat.
    pub fn rivals(&self, prefix: &str, names: &[String]) -> Vec<Rival> {
        let covered: HashSet<String> = self.entries().all.into_iter().collect();
        let mut found = Vec::new();
        let http = self
            .raw
            .routers
            .iter()
            .filter(|(name, router)| self.own_name(prefix, name, router).is_none());
        for (router, about) in http {
            if router.ends_with("@internal") || about.status == "disabled" {
                continue;
            }
            let named = named_in(&about.rule, names);
            let beaten = about.priority < PRIORITY
                && about.using.iter().all(|entry| covered.contains(entry));
            // One with a name in it that isn't ours can't answer for ours.
            let any =
                || ways(&about.rule).is_none_or(|ways| ways.iter().any(|way| way.host.is_none()));
            if named.is_empty() && !beaten && any() {
                found.push(Rival {
                    router: router.clone(),
                    name: "*".into(),
                    whose: self.whose(router, about),
                });
            }
            found.extend(named.into_iter().map(|name| Rival {
                router: router.clone(),
                name,
                whose: self.whose(router, about),
            }));
        }
        for (router, about) in &self.raw.tcp_routers {
            // Without tls it gets every plain http visitor of its entry
            // points before any http router does, whatever the priority.
            // (Its rule can only be for any name then.) With tls, one for any
            // name comes after Bottleship's. Tried on 3.3.7 and 3.8.3.
            let first = about.tls.is_none()
                && about.status != "disabled"
                && (about.using.is_empty()
                    || about.using.iter().any(|entry| covered.contains(entry)));
            if first {
                found.push(Rival {
                    router: router.clone(),
                    name: "*".into(),
                    whose: Whose::Other,
                });
                continue;
            }
            found.extend(named_in(&about.rule, names).into_iter().map(|name| Rival {
                router: router.clone(),
                name,
                whose: Whose::Other,
            }));
        }
        found
    }
}

/// How Traefik lists what stands in Bottleship's file.
fn ours(name: &str) -> String {
    [name, "@file"].concat()
}

fn is_ours(prefix: &str, router: &str) -> bool {
    router.starts_with(prefix) && router.ends_with("@file")
}

/// Whether a forwardAuth that passes on the headers of this pattern could
/// pass on one that says who the visitor is. A pattern that can't be read is
/// no: the owner is told of any forwardAuth.
fn could_tell(pattern: &str) -> bool {
    const TELLING: [&str; 13] = [
        "X-Real-Ip",
        "X-Forwarded-For",
        "X-Forwarded-Host",
        "X-Forwarded-Proto",
        "X-Forwarded-Port",
        "X-Forwarded-Uri",
        "X-Forwarded-Method",
        "X-Bottleship-User",
        "X-Bottleship-User-Signature",
        "X-Bottleship-Proxy",
        "Forwarded",
        "Host",
        "Cookie",
    ];
    !pattern.is_empty()
        && regex::Regex::new(pattern).is_ok_and(|pattern| {
            TELLING
                .iter()
                .any(|name| pattern.is_match(name) || pattern.is_match(&name.to_ascii_lowercase()))
        })
}

/// The names a rule holds between quotes.
fn named_in(rule: &str, names: &[String]) -> Vec<String> {
    let rule = rule.to_ascii_lowercase();
    names
        .iter()
        .filter(|name| {
            ['`', '"', '\'']
                .iter()
                .any(|quote| rule.contains(&format!("{quote}{}{quote}", name.to_ascii_lowercase())))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
