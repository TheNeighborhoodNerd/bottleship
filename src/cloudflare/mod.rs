//! Step 43: Cloudflare, one setting (2026-11-18): **off**, a **tunnel**
//! (`cloudflared` at home, no open ports), or **direct** (dynamic DNS: the
//! domain's records follow home's public address, ports open). One mode at
//! a time; switching removes the old mode's records. One API token.
//!
//! Bottleship only ever changes records it made: their Cloudflare ids are
//! kept in `cloudflare_records`, and each carries the comment
//! [`MANAGED_COMMENT`]. A record with the same name that Bottleship didn't
//! make is left alone, and so is that name.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use crate::auth::CloudflareSealer;
use crate::db::Db;
use crate::fetch::{self, AppAddress, Request};

pub mod words;

/// Cloudflare's API, the only place the token is sent.
pub const API: &str = "https://api.cloudflare.com/client/v4";
/// The comment on every record Bottleship makes.
pub const MANAGED_COMMENT: &str = "bottleship: managed";
/// The most records Bottleship looks after.
pub const MAX_RECORDS: usize = 100;
/// How often records are checked.
pub const SYNC_SECONDS: u64 = 5 * 60;
/// The activity log's words.
pub const LOG_SUBJECT: &str = "cloudflare";
pub const TOKEN_SAVED_LOG: &str = "API token saved";
pub const TOKEN_REMOVED_LOG: &str = "API token removed";
pub const TUNNEL_SHOWN_LOG: &str = "cloudflared settings shown (with the tunnel's token)";
pub const TUNNEL_REMOVED_LOG: &str = "tunnel removed";

pub fn mode_log(mode: Mode) -> &'static str {
    match mode {
        Mode::Off => "set to off (Bottleship's records removed)",
        Mode::Tunnel => "set to a tunnel",
        Mode::Direct => "set to direct (dynamic DNS)",
    }
}

pub fn published_log(names: &[String]) -> String {
    format!("names published: {}", names.join(", "))
        .chars()
        .take(300)
        .collect()
}

/// The Admin's notice when a Co-Admin changed Cloudflare.
pub fn co_admin_words(co_admin: &str, words: &str) -> String {
    format!("{co_admin} changed Cloudflare: {words}")
}

/// The `cloudflared` service to add beside Caddy.
pub fn cloudflared_snippet(token: &str) -> String {
    format!(
        "services:\n  bottleship-cloudflared:\n    image: cloudflare/cloudflared:2025.11.1\n    command: tunnel --no-autoupdate run\n    environment:\n      TUNNEL_TOKEN: \"{token}\"\n    restart: unless-stopped\n"
    )
}

/// What the tunnel's last rule says for a name it doesn't know.
const NOT_FOUND_RULE: &str = "http_status:404";

/// The owner's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Off,
    Tunnel,
    Direct,
}

impl Mode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Tunnel => "tunnel",
            Self::Direct => "direct",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Off, Self::Tunnel, Self::Direct]
            .into_iter()
            .find(|mode| mode.key() == text)
    }
}

/// Why talking to Cloudflare didn't work, in words the owner can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfError {
    /// Cloudflare couldn't be reached.
    Unreachable(String),
    /// The token was refused, or lacks a permission.
    Token,
    /// Cloudflare said no, with its reason.
    Said(String),
    /// No zone for Bottleship's domain in this account.
    NoZone,
    /// Home's public address couldn't be found (two sources disagreed, or
    /// gave a private one).
    NoAddress,
    /// An answer that wasn't what Cloudflare documents.
    Odd,
    /// Cloudflare has no such thing (404).
    Gone,
    /// The tunnel still has connections (Cloudflare's code 1022), which it
    /// keeps for a few minutes after `cloudflared` stops.
    Busy,
}

impl CfError {
    pub fn words(&self) -> String {
        match self {
            Self::Unreachable(detail) => format!("Cloudflare couldn't be reached ({detail})."),
            Self::Token => "Cloudflare refused the token, or it lacks a permission it needs. Check the token's permissions.".to_string(),
            Self::Said(reason) => format!("Cloudflare said: {reason}"),
            Self::NoZone => "This Cloudflare account has no zone for Bottleship's domain.".to_string(),
            Self::NoAddress => "Home's public address couldn't be found for certain, so nothing was changed.".to_string(),
            Self::Odd => "Cloudflare's answer wasn't what was expected.".to_string(),
            Self::Gone => "Cloudflare no longer has it.".to_string(),
            Self::Busy => "The tunnel is still connected. Stop cloudflared, then try again.".to_string(),
        }
    }
}

/// Which part of a token didn't work ([`Api::try_token`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lacks {
    /// Cloudflare doesn't know the token at all.
    Token,
    /// The domain isn't in what the token may reach.
    Zone,
    /// It may not read the domain's records.
    Dns,
    /// It may not reach tunnels in the domain's account.
    Tunnel,
}

/// A Cloudflare id (zone, account, tunnel, record): checked before it goes
/// into a path.
fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

/// A host name as Cloudflare and DNS want it.
fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

/// Text from Cloudflare made safe to show: one line, short.
fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

// ----- the API -----------------------------------------------------------

/// Cloudflare's API with one token.
pub struct Api {
    base: AppAddress,
    token: String,
}

impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Api(hidden)")
    }
}

/// A zone: its id, its name and its account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    pub id: String,
    pub name: String,
    pub account: String,
}

/// A record Cloudflare has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Have {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub content: String,
    pub proxied: bool,
    pub comment: String,
}

/// A record Bottleship wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub name: String,
    pub kind: &'static str,
    pub content: String,
    pub proxied: bool,
}

impl Api {
    /// The real API.
    pub fn cloudflare(token: &str) -> Option<Self> {
        Self::at(API, token)
    }

    /// The API at another address (tests).
    pub(crate) fn at(base: &str, token: &str) -> Option<Self> {
        let token_ok = !token.is_empty()
            && token.len() <= 200
            && token.bytes().all(|byte| byte.is_ascii_graphic());
        token_ok.then_some(())?;
        Some(Self {
            base: AppAddress::parse_connection(base)?,
            token: token.to_string(),
        })
    }

    async fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, CfError> {
        let bearer = ["Bearer ", self.token.as_str()].concat();
        let headers = [("Authorization", bearer.as_str())];
        let json = body.map(Value::to_string);
        let answer = fetch::send(
            &self.base,
            &Request {
                method,
                path,
                headers: &headers,
                json: json.as_deref(),
                form: None,
            },
        )
        .await
        .map_err(|error| CfError::Unreachable(error.to_string()))?;
        if matches!(answer.status, 401 | 403) {
            return Err(CfError::Token);
        }
        if answer.status == 404 {
            return Err(CfError::Gone);
        }
        let value: Value = serde_json::from_str(&answer.body).map_err(|_| CfError::Odd)?;
        if value.get("success").and_then(Value::as_bool) != Some(true) {
            let reason = value
                .pointer("/errors/0/message")
                .and_then(Value::as_str)
                .map(shown)
                .unwrap_or_else(|| format!("error {}", answer.status));
            // Cloudflare's "not allowed" codes: a permission is missing.
            let code = value.pointer("/errors/0/code").and_then(Value::as_i64);
            if matches!(code, Some(9109 | 10000 | 10001)) {
                return Err(CfError::Token);
            }
            if code == Some(1022) {
                return Err(CfError::Busy);
            }
            return Err(CfError::Said(reason));
        }
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    }

    /// The token works (`GET /user/tokens/verify`).
    pub async fn verify(&self) -> Result<(), CfError> {
        let result = self.call("GET", "/user/tokens/verify", None).await?;
        match result.get("status").and_then(Value::as_str) {
            Some("active") => Ok(()),
            _ => Err(CfError::Token),
        }
    }

    /// The zone holding `domain`: the longest of its parents the account has.
    pub async fn find_zone(&self, domain: &str) -> Result<Zone, CfError> {
        self.find_zone_below(domain, None)
            .await?
            .ok_or(CfError::NoZone)
    }

    /// The longest zone holding `domain` whose name is longer than `known`
    /// (a zone already known to hold it): a child zone such as
    /// `sub.example.com` under `example.com` (#184). With `None`, any zone.
    pub async fn find_zone_below(
        &self,
        domain: &str,
        known: Option<&str>,
    ) -> Result<Option<Zone>, CfError> {
        if !name_ok(domain) {
            return Ok(None);
        }
        let labels: Vec<&str> = domain.split('.').collect();
        for start in 0..labels.len().saturating_sub(1) {
            let candidate = labels[start..].join(".");
            if known.is_some_and(|known| candidate.len() <= known.len()) {
                break;
            }
            let path = [
                "/zones?name=",
                &crate::web::form::percent_encode(&candidate),
                "&status=active",
            ]
            .concat();
            let result = self.call("GET", &path, None).await?;
            let found = result.as_array().and_then(|zones| {
                zones.iter().find_map(|zone| {
                    let id = zone.get("id")?.as_str()?;
                    let name = zone.get("name")?.as_str()?;
                    let account = zone.pointer("/account/id")?.as_str()?;
                    (name == candidate && id_ok(id) && id_ok(account)).then(|| Zone {
                        id: id.to_string(),
                        name: name.to_string(),
                        account: account.to_string(),
                    })
                })
            });
            if let Some(zone) = found {
                return Ok(Some(zone));
            }
        }
        Ok(None)
    }

    /// The records at one name.
    pub async fn records(&self, zone: &str, name: &str) -> Result<Vec<Have>, CfError> {
        if !id_ok(zone) || !name_ok(name) {
            return Err(CfError::Odd);
        }
        let path = [
            "/zones/",
            zone,
            "/dns_records?per_page=100&name=",
            &crate::web::form::percent_encode(name),
        ]
        .concat();
        let result = self.call("GET", &path, None).await?;
        let rows = result.as_array().ok_or(CfError::Odd)?;
        Ok(rows
            .iter()
            .map(|row| {
                Self::have(row).unwrap_or_else(|| Have {
                    // A row that couldn't be read: never Bottleship's, and
                    // in the way of anything at its name.
                    id: String::new(),
                    name: name.to_string(),
                    kind: "?".to_string(),
                    content: String::new(),
                    proxied: false,
                    comment: String::new(),
                })
            })
            .filter(|have| have.name == name)
            .collect())
    }

    fn have(row: &Value) -> Option<Have> {
        let id = row.get("id")?.as_str()?;
        id_ok(id).then_some(())?;
        Some(Have {
            id: id.to_string(),
            name: row.get("name")?.as_str()?.to_ascii_lowercase(),
            kind: row.get("type")?.as_str()?.to_string(),
            content: row.get("content")?.as_str()?.to_string(),
            proxied: row.get("proxied").and_then(Value::as_bool).unwrap_or(false),
            comment: row
                .get("comment")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        })
    }

    fn record_body(want: &Want) -> Value {
        json!({
            "type": want.kind,
            "name": want.name,
            "content": want.content,
            "proxied": want.proxied,
            "ttl": 1,
            "comment": MANAGED_COMMENT,
        })
    }

    /// Makes a record; its id.
    pub async fn create(&self, zone: &str, want: &Want) -> Result<String, CfError> {
        if !id_ok(zone) {
            return Err(CfError::Odd);
        }
        let path = ["/zones/", zone, "/dns_records"].concat();
        let result = self
            .call("POST", &path, Some(&Self::record_body(want)))
            .await?;
        result
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| id_ok(id))
            .map(str::to_string)
            .ok_or(CfError::Odd)
    }

    pub async fn update(&self, zone: &str, id: &str, want: &Want) -> Result<(), CfError> {
        if !id_ok(zone) || !id_ok(id) {
            return Err(CfError::Odd);
        }
        let path = ["/zones/", zone, "/dns_records/", id].concat();
        self.call("PATCH", &path, Some(&Self::record_body(want)))
            .await
            .map(|_| ())
    }

    /// Removes a record (one already gone counts as removed).
    pub async fn delete(&self, zone: &str, id: &str) -> Result<(), CfError> {
        if !id_ok(zone) || !id_ok(id) {
            return Err(CfError::Odd);
        }
        let path = ["/zones/", zone, "/dns_records/", id].concat();
        match self.call("DELETE", &path, None).await {
            Ok(_) | Err(CfError::Gone) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The tunnel with this name, if the account has one.
    pub async fn find_tunnel(&self, account: &str, name: &str) -> Result<Option<String>, CfError> {
        if !id_ok(account) {
            return Err(CfError::Odd);
        }
        let path = [
            "/accounts/",
            account,
            "/cfd_tunnel?is_deleted=false&name=",
            &crate::web::form::percent_encode(name),
        ]
        .concat();
        let result = self.call("GET", &path, None).await?;
        Ok(result.as_array().and_then(|tunnels| {
            tunnels.iter().find_map(|tunnel| {
                let id = tunnel.get("id")?.as_str()?;
                (tunnel.get("name")?.as_str()? == name && id_ok(id)).then(|| id.to_string())
            })
        }))
    }

    /// Makes a tunnel configured from Cloudflare; its id.
    pub async fn create_tunnel(&self, account: &str, name: &str) -> Result<String, CfError> {
        if !id_ok(account) {
            return Err(CfError::Odd);
        }
        let path = ["/accounts/", account, "/cfd_tunnel"].concat();
        let result = self
            .call(
                "POST",
                &path,
                Some(&json!({ "name": name, "config_src": "cloudflare" })),
            )
            .await?;
        result
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| id_ok(id))
            .map(str::to_string)
            .ok_or(CfError::Odd)
    }

    /// The token `cloudflared` runs the tunnel with.
    pub async fn tunnel_token(&self, account: &str, tunnel: &str) -> Result<String, CfError> {
        if !id_ok(account) || !id_ok(tunnel) {
            return Err(CfError::Odd);
        }
        let path = ["/accounts/", account, "/cfd_tunnel/", tunnel, "/token"].concat();
        let result = self.call("GET", &path, None).await?;
        result
            .as_str()
            .filter(|token| {
                !token.is_empty()
                    && token.len() <= 4096
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+/=_-.".contains(&b))
            })
            .map(str::to_string)
            .ok_or(CfError::Odd)
    }

    /// Whether a `cloudflared` is connected to the tunnel now, as Cloudflare
    /// sees it.
    pub async fn tunnel_connected(&self, account: &str, tunnel: &str) -> Result<bool, CfError> {
        if !id_ok(account) || !id_ok(tunnel) {
            return Err(CfError::Odd);
        }
        let path = ["/accounts/", account, "/cfd_tunnel/", tunnel].concat();
        let result = self.call("GET", &path, None).await?;
        match result.get("status").and_then(Value::as_str) {
            // Degraded: connected, with fewer connections than usual.
            Some("healthy" | "degraded") => Ok(true),
            Some("inactive" | "down") => Ok(false),
            _ => Err(CfError::Odd),
        }
    }

    /// Everything a tunnel for `domain` needs from the token, tried in turn,
    /// so what is missing can be named (#632). Only reads: that the token may
    /// also change things shows when the tunnel and its record are made.
    pub async fn try_token(&self, domain: &str) -> Result<Zone, (Lacks, CfError)> {
        self.verify().await.map_err(|error| (Lacks::Token, error))?;
        let zone = self
            .find_zone(domain)
            .await
            .map_err(|error| (Lacks::Zone, error))?;
        self.records(&zone.id, domain)
            .await
            .map_err(|error| (Lacks::Dns, error))?;
        self.find_tunnel(&zone.account, &tunnel_name(domain))
            .await
            .map_err(|error| (Lacks::Tunnel, error))?;
        Ok(zone)
    }

    /// Sets which names the tunnel serves: each to Caddy, by its own name.
    /// `own_certificate`: Caddy makes its certificates itself, so the tunnel
    /// takes them as they are (#632).
    pub async fn set_tunnel_names(
        &self,
        account: &str,
        tunnel: &str,
        names: &[String],
        caddy: &str,
        own_certificate: bool,
    ) -> Result<(), CfError> {
        if !id_ok(account) || !id_ok(tunnel) {
            return Err(CfError::Odd);
        }
        let mut ingress: Vec<Value> = names
            .iter()
            .map(|name| {
                let mut origin = json!({ "originServerName": name });
                if own_certificate {
                    origin["noTLSVerify"] = json!(true);
                }
                json!({ "hostname": name, "service": caddy, "originRequest": origin })
            })
            .collect();
        ingress.push(json!({ "service": NOT_FOUND_RULE }));
        let path = [
            "/accounts/",
            account,
            "/cfd_tunnel/",
            tunnel,
            "/configurations",
        ]
        .concat();
        self.call(
            "PUT",
            &path,
            Some(&json!({ "config": { "ingress": ingress } })),
        )
        .await
        .map(|_| ())
    }

    pub async fn delete_tunnel(&self, account: &str, tunnel: &str) -> Result<(), CfError> {
        if !id_ok(account) || !id_ok(tunnel) {
            return Err(CfError::Odd);
        }
        let path = ["/accounts/", account, "/cfd_tunnel/", tunnel].concat();
        match self.call("DELETE", &path, None).await {
            // Already gone at Cloudflare: removed, as the admin asked.
            Ok(_) | Err(CfError::Gone) => Ok(()),
            // Cloudflare keeps a stopped cloudflared's connections for a few
            // minutes and refuses until then (live check, 2026-11-20). The
            // admin asked to remove the tunnel, so its connections are
            // cleared and the delete sent once more.
            Err(CfError::Busy) => {
                let connections = [path.as_str(), "/connections"].concat();
                self.call("DELETE", &connections, None).await?;
                self.call("DELETE", &path, None).await.map(|_| ())
            }
            Err(error) => Err(error),
        }
    }
}

// ----- deciding what to change --------------------------------------------

/// One change to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Create(Want),
    Update {
        id: String,
        want: Want,
    },
    Delete {
        id: String,
    },
    /// A record Bottleship made but lost track of (the answer to its create
    /// never came): exactly what is wanted, with Bottleship's comment.
    Adopt {
        id: String,
        want: Want,
    },
}

/// What should change at each name, given what is wanted, what Cloudflare
/// has, and which record ids are Bottleship's. Each name's changes are
/// applied together (a removal just before the record that replaces it),
/// and one name failing never stops the others. Also gives the names left
/// alone because someone else's record is there; Bottleship's own records
/// at such a name go.
pub fn plan(
    zone: &str,
    wanted: &[Want],
    have: &BTreeMap<String, Vec<Have>>,
    ours: &BTreeSet<String>,
) -> (Vec<(String, Vec<Change>)>, Vec<String>) {
    let is_ours = |record: &Have| ours.contains(&record.id) && record.comment == MANAGED_COMMENT;
    let mut names: BTreeSet<&str> = wanted.iter().map(|want| want.name.as_str()).collect();
    names.extend(have.keys().map(String::as_str));
    let mut changes = Vec::new();
    let mut left_alone = Vec::new();
    for name in names {
        let records = have.get(name).map(Vec::as_slice).unwrap_or_default();
        let wants: Vec<&Want> = wanted.iter().filter(|want| want.name == name).collect();
        let adoptable = |record: &Have| {
            !is_ours(record)
                && record.comment == MANAGED_COMMENT
                && wants.iter().any(|want| {
                    want.kind == record.kind
                        && want.content == record.content
                        && want.proxied == record.proxied
                })
        };
        let mine: Vec<&Have> = records.iter().filter(|record| is_ours(record)).collect();
        let removals = |kept: &dyn Fn(&Have) -> bool| -> Vec<Change> {
            mine.iter()
                .filter(|record| !kept(record))
                .map(|record| Change::Delete {
                    id: record.id.clone(),
                })
                .collect()
        };
        if wants.is_empty() {
            let gone = removals(&|_| false);
            if !gone.is_empty() {
                changes.push((name.to_string(), gone));
            }
            continue;
        }
        // Someone else's record: a CNAME can't share a name with anything;
        // A and AAAA can't share one with a CNAME (or a record that couldn't
        // be read).
        // At the zone's apex Cloudflare flattens a CNAME, so it can sit
        // beside the zone's mail and verification records.
        let cname = wants.iter().any(|want| want.kind == "CNAME") && name != zone;
        let conflict = records.iter().any(|record| {
            !is_ours(record)
                && !adoptable(record)
                && (cname || matches!(record.kind.as_str(), "A" | "AAAA" | "CNAME" | "?"))
        });
        if conflict {
            left_alone.push(name.to_string());
            let gone = removals(&|_| false);
            if !gone.is_empty() {
                changes.push((name.to_string(), gone));
            }
            continue;
        }
        let mut here = removals(&|record| wants.iter().any(|want| want.kind == record.kind));
        for want in &wants {
            if let Some(record) = mine.iter().find(|record| record.kind == want.kind) {
                if record.content != want.content || record.proxied != want.proxied {
                    here.push(Change::Update {
                        id: record.id.clone(),
                        want: (*want).clone(),
                    });
                }
            } else if let Some(record) = records
                .iter()
                .find(|record| adoptable(record) && record.kind == want.kind)
            {
                here.push(Change::Adopt {
                    id: record.id.clone(),
                    want: (*want).clone(),
                });
            } else {
                here.push(Change::Create((*want).clone()));
            }
        }
        if !here.is_empty() {
            changes.push((name.to_string(), here));
        }
    }
    (changes, left_alone)
}

// ----- home's public address ----------------------------------------------

/// An address worth pointing a domain at: on the public internet.
pub fn public_v4(address: Ipv4Addr) -> bool {
    ghostship_proto::net::on_internet(IpAddr::V4(address))
}

/// Global unicast (2000::/3) as given, never unwrapped: a NAT64 or
/// IPv4-mapped address must not become an AAAA record.
pub fn public_v6(address: Ipv6Addr) -> bool {
    (address.segments()[0] & 0xe000) == 0x2000
        && ghostship_proto::net::on_internet(IpAddr::V6(address))
}

/// The address two answers agree on, if both are the same public one.
pub fn agreed(first: Option<IpAddr>, second: Option<IpAddr>) -> Option<IpAddr> {
    match (first, second) {
        (Some(one), Some(two)) if one == two => match one {
            IpAddr::V4(v4) if public_v4(v4) => Some(one),
            IpAddr::V6(v6) if public_v6(v6) => Some(one),
            _ => None,
        },
        _ => None,
    }
}

/// `ip=` from Cloudflare's trace answer.
fn from_trace(body: &str) -> Option<IpAddr> {
    body.lines()
        .find_map(|line| line.strip_prefix("ip="))
        .and_then(|ip| ip.trim().parse().ok())
}

async fn ask_text(address: &str, path: &str) -> Option<String> {
    let address = AppAddress::parse_connection(address)?;
    let answer = fetch::send(
        &address,
        &Request {
            method: "GET",
            path,
            headers: &[],
            json: None,
            form: None,
        },
    )
    .await
    .ok()?;
    (answer.status == 200).then_some(answer.body)
}

/// Second opinions on home's address, tried in turn until one answers.
/// Several, because home ad-blockers (Pi-hole, AdGuard Home) often block
/// some of them by name: on dev-box, 2026-11-19, ipify, icanhazip and
/// Amazon's checkip were all blocked.
const SECOND_OPINIONS_V4: [(&str, &str); 4] = [
    ("https://api.ipify.org", "/"),
    ("https://v4.ident.me", "/"),
    ("https://ifconfig.me", "/ip"),
    ("https://checkip.amazonaws.com", "/"),
];
const SECOND_OPINIONS_V6: [(&str, &str); 2] = [
    ("https://api6.ipify.org", "/"),
    ("https://v6.ident.me", "/"),
];

/// The first second opinion that answers with an address.
async fn second_opinion(services: &[(&str, &str)]) -> Option<IpAddr> {
    for (address, path) in services {
        if let Some(ip) = ask_text(address, path)
            .await
            .and_then(|body| body.trim().parse().ok())
        {
            return Some(ip);
        }
    }
    None
}

/// Home's public addresses: each from Cloudflare's trace and a second
/// opinion, only when both agree. IPv6 is optional.
pub async fn public_addresses() -> (Option<Ipv4Addr>, Option<Ipv6Addr>) {
    let v4 = agreed(
        ask_text("https://1.1.1.1", "/cdn-cgi/trace")
            .await
            .and_then(|body| from_trace(&body)),
        second_opinion(&SECOND_OPINIONS_V4).await,
    );
    let v6 = agreed(
        ask_text("https://[2606:4700:4700::1111]", "/cdn-cgi/trace")
            .await
            .and_then(|body| from_trace(&body)),
        second_opinion(&SECOND_OPINIONS_V6).await,
    );
    (
        match v4 {
            Some(IpAddr::V4(v4)) => Some(v4),
            _ => None,
        },
        match v6 {
            Some(IpAddr::V6(v6)) => Some(v6),
            _ => None,
        },
    )
}

// ----- what is stored -----------------------------------------------------

/// The stored setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub mode: Mode,
    pub token: Option<Vec<u8>>,
    pub zone_id: Option<String>,
    pub zone_name: Option<String>,
    pub account_id: Option<String>,
    pub tunnel_id: Option<String>,
    pub tunnel_token: Option<Vec<u8>>,
    pub caddy_address: String,
    pub synced_at: Option<i64>,
    pub problem: Option<String>,
    pub public_v4: Option<String>,
    pub public_v6: Option<String>,
    pub left_alone: Vec<String>,
    pub ipv6: bool,
    pub failed: Vec<String>,
    pub waiting: Vec<String>,
}

/// How a name's own line begins in [`Stored::failed`], and the tunnel's.
const TUNNEL_NAMES: &str = "the tunnel's names";

impl Stored {
    /// Why Cloudflare didn't do what `name` needs, last time.
    pub fn trouble_with(&self, name: &str) -> Option<String> {
        let own = [name, ":"].concat();
        self.problem.clone().or_else(|| {
            self.failed
                .iter()
                .find(|line| line.starts_with(&own) || line.starts_with(TUNNEL_NAMES))
                .cloned()
        })
    }
}

/// Whether Cloudflare holds the tunnel and the record that sends `name`
/// into it.
pub fn tunnel_made(db: &Connection, stored: &Stored, name: &str) -> rusqlite::Result<bool> {
    Ok(stored.tunnel_id.is_some()
        && ours(db)?
            .iter()
            .any(|record| record.name == name && record.kind == "CNAME"))
}

fn listed(text: &str) -> Vec<String> {
    text.split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn load(db: &Connection) -> rusqlite::Result<Stored> {
    db.query_row(
        "SELECT mode, token, zone_id, zone_name, account_id, tunnel_id, tunnel_token,
                caddy_address, synced_at, problem, public_v4, public_v6, left_alone,
                ipv6, failed, waiting
           FROM cloudflare WHERE id = 1",
        [],
        |row| {
            let mode: String = row.get(0)?;
            Ok(Stored {
                mode: Mode::parse(&mode).unwrap_or(Mode::Off),
                token: row.get(1)?,
                zone_id: row.get(2)?,
                zone_name: row.get(3)?,
                account_id: row.get(4)?,
                tunnel_id: row.get(5)?,
                tunnel_token: row.get(6)?,
                caddy_address: row.get(7)?,
                synced_at: row.get(8)?,
                problem: row.get(9)?,
                public_v4: row.get(10)?,
                public_v6: row.get(11)?,
                left_alone: listed(&row.get::<_, String>(12)?),
                ipv6: row.get(13)?,
                failed: row
                    .get::<_, String>(14)?
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect(),
                waiting: listed(&row.get::<_, String>(15)?),
            })
        },
    )
}

/// Saves (or, `None`, removes) the sealed token; the zone is found again.
pub fn set_token(db: &Connection, sealed: Option<&[u8]>) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE cloudflare SET token = ?1, zone_id = NULL, zone_name = NULL,
                account_id = NULL, problem = NULL, alerted = 0 WHERE id = 1",
        [sealed],
    )?;
    db.execute("DELETE FROM cloudflare_zones", [])?;
    Ok(())
}

/// The zones beyond the main one found so far (step 48e).
pub fn other_zones(db: &Connection) -> rusqlite::Result<Vec<Zone>> {
    db.prepare("SELECT zone_id, zone_name, account_id FROM cloudflare_zones ORDER BY zone_name")?
        .query_map([], |row| {
            Ok(Zone {
                id: row.get(0)?,
                name: row.get(1)?,
                account: row.get(2)?,
            })
        })?
        .collect()
}

/// Keeps a zone beyond the main one, found for another site's domain.
pub fn keep_zone(db: &Connection, zone: &Zone, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO cloudflare_zones (zone_id, zone_name, account_id, found_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (zone_id) DO UPDATE SET zone_name = excluded.zone_name,
                account_id = excluded.account_id",
        (&zone.id, &zone.name, &zone.account, now),
    )?;
    Ok(())
}

/// The zone a name belongs to: the known zone with the longest name that
/// is the name itself or one of its parents.
pub fn zone_for<'z>(zones: &'z [Zone], name: &str) -> Option<&'z Zone> {
    zones
        .iter()
        .filter(|zone| name == zone.name || name.ends_with(&[".", &zone.name].concat()))
        .max_by_key(|zone| zone.name.len())
}

/// How many zones one sync may look for: each lookup asks Cloudflare once
/// per label of the name (a child-zone check, once per label below the
/// zone already known, usually once).
const ZONE_LOOKUPS: usize = 10;

/// Said for a record Bottleship made in a zone this token can't reach.
pub const STRANDED: &str = "Bottleship made this record in a Cloudflare zone the token can't reach now. Put back the token that made it to change or remove it, or remove it yourself in Cloudflare.";

/// The main zone, found again. One it replaces (the domain moved) is kept
/// with the others, so records Bottleship made there are still looked
/// after (#179).
pub fn set_zone(db: &Connection, zone: &Zone) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO cloudflare_zones (zone_id, zone_name, account_id, found_at)
         SELECT zone_id, zone_name, account_id, CAST(strftime('%s', 'now') AS INTEGER)
           FROM cloudflare
          WHERE id = 1 AND zone_id IS NOT NULL AND zone_name IS NOT NULL
                AND account_id IS NOT NULL AND zone_id != ?1
         ON CONFLICT (zone_id) DO NOTHING",
        [&zone.id],
    )?;
    db.execute(
        "UPDATE cloudflare SET zone_id = ?1, zone_name = ?2, account_id = ?3, problem = NULL
          WHERE id = 1",
        (&zone.id, &zone.name, &zone.account),
    )?;
    Ok(())
}

/// The last sync's troubles, forgotten before it is tried again, so what the
/// page shows next is what the new try found.
pub fn forget_troubles(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE cloudflare SET problem = NULL, failed = '', left_alone = '' WHERE id = 1",
        [],
    )?;
    Ok(())
}

/// Shows a problem on the page (no alert: the owner is looking).
pub fn set_problem(db: &Connection, error: &CfError) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE cloudflare SET problem = ?1 WHERE id = 1",
        [shown(&error.words())],
    )?;
    Ok(())
}

pub fn set_mode(
    db: &Connection,
    mode: Mode,
    caddy_address: &str,
    ipv6: bool,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE cloudflare SET mode = ?1, caddy_address = ?2, ipv6 = ?3 WHERE id = 1",
        (mode.key(), caddy_address, ipv6),
    )?;
    Ok(())
}

/// The tunnel was removed at Cloudflare.
pub fn forget_tunnel(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE cloudflare SET tunnel_id = NULL, tunnel_token = NULL WHERE id = 1",
        [],
    )?;
    Ok(())
}

/// A record Bottleship made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ours {
    pub record_id: String,
    pub name: String,
    pub kind: String,
    pub content: String,
    pub mode: String,
    pub zone_id: String,
    pub changed_at: i64,
    pub checked_at: i64,
}

pub fn ours(db: &Connection) -> rusqlite::Result<Vec<Ours>> {
    db.prepare(
        "SELECT record_id, name, kind, content, mode, zone_id, changed_at, checked_at
           FROM cloudflare_records ORDER BY name, kind",
    )?
    .query_map([], |row| {
        Ok(Ours {
            record_id: row.get(0)?,
            name: row.get(1)?,
            kind: row.get(2)?,
            content: row.get(3)?,
            mode: row.get(4)?,
            zone_id: row.get(5)?,
            changed_at: row.get(6)?,
            checked_at: row.get(7)?,
        })
    })?
    .collect()
}

/// A Caddy address the tunnel may send visitors to: `https://` or `http://`
/// with a host and maybe a port, nothing else.
/// Only ports 80 and 443 (never Caddy's admin port or Bottleship's own),
/// and never a link-local or unspecified address (a cloud's metadata
/// service, say).
pub fn caddy_address_ok(text: &str) -> bool {
    let (rest, default) = match (text.strip_prefix("https://"), text.strip_prefix("http://")) {
        (Some(rest), _) => (rest, "443"),
        (None, Some(rest)) => (rest, "80"),
        _ => return false,
    };
    let (host, port) = rest.rsplit_once(':').unwrap_or((rest, default));
    let odd_address = match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast(),
        Err(_) => false,
    };
    name_ok(host) && !odd_address && matches!(port, "80" | "443")
}

/// The tunnel's name in Cloudflare.
/// Why no tunnel was made: one with its name is already there.
pub fn tunnel_taken_words(name: &str) -> String {
    format!(
        "this account already has a tunnel called {name}, which this Bottleship didn't make, so it was left alone. Remove or rename it in Cloudflare (Zero Trust, Networks, Tunnels), then try again."
    )
}

pub fn tunnel_name(domain: &str) -> String {
    ["bottleship-", domain].concat()
}

// ----- keeping records right ----------------------------------------------

/// What a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub created: usize,
    pub updated: usize,
    pub deleted: usize,
    pub left_alone: Vec<String>,
    /// Names whose changes Cloudflare refused, and why (the others went on).
    pub failed: Vec<(String, String)>,
    /// Names Caddy serves that no two-step admin has agreed to publish yet.
    pub waiting: Vec<String>,
}

impl Report {
    /// The sync's outcome for [`note`]: a problem when any name failed.
    pub fn outcome(&self) -> Result<(), CfError> {
        match self.failed.first() {
            None => Ok(()),
            Some((name, why)) => Err(CfError::Said(shown(&format!("{name}: {why}")))),
        }
    }
}

/// Names joined with commas, whole names only, at most `longest` bytes.
fn joined(names: impl IntoIterator<Item = String>, longest: usize) -> String {
    let mut out = String::new();
    for name in names {
        if out.len() + name.len() + 1 > longest {
            break;
        }
        if !out.is_empty() {
            out.push(',');
        }
        out.push_str(&name);
    }
    out
}

/// Names Caddy serves that aren't approved yet (shown with the mode).
pub fn unapproved(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let agreed = approved(db)?;
    Ok(crate::caddy::served_names(db)?
        .into_iter()
        .filter(|name| !agreed.contains(name))
        .take(MAX_RECORDS)
        .collect())
}

/// Approves for publishing exactly the names a two-step admin was shown
/// (and that Caddy still serves). The names approved.
pub fn approve_names(db: &Connection, shown: &[String], now: i64) -> rusqlite::Result<Vec<String>> {
    let served = crate::caddy::served_names(db)?;
    let mut approved = Vec::new();
    for name in shown.iter().filter(|name| served.contains(name)) {
        db.execute(
            "INSERT OR IGNORE INTO cloudflare_names (name, approved_at) VALUES (?1, ?2)",
            (name, now),
        )?;
        approved.push(name.clone());
    }
    Ok(approved)
}

pub fn approved(db: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    db.prepare("SELECT name FROM cloudflare_names")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// Makes Cloudflare match the setting: the records for every approved name
/// Caddy serves inside the zone (or none, when off), changing only
/// Bottleship's own. Each name is done on its own: one Cloudflare refuses
/// is noted in the report and the rest go on. `addresses` is home's public
/// address (Direct needs a v4 one).
pub(crate) async fn sync(
    db: &Db,
    sealer: &CloudflareSealer,
    api_base: &str,
    addresses: (Option<Ipv4Addr>, Option<Ipv6Addr>),
    now: i64,
) -> Result<Report, CfError> {
    let stored = db.read(load).await.map_err(|_| CfError::Odd)?;
    let mine = db.read(ours).await.map_err(|_| CfError::Odd)?;
    let Some(token) = stored
        .token
        .as_deref()
        .and_then(|sealed| sealer.open("token", sealed))
    else {
        return if mine.is_empty() {
            Ok(Report::default())
        } else {
            Err(CfError::Token)
        };
    };
    let api = Api::at(api_base, &token).ok_or(CfError::Token)?;
    let domain = db
        .read(crate::caddy::chosen_domain)
        .await
        .map_err(|_| CfError::Odd)?;
    let zone = match (&stored.zone_id, &stored.zone_name, &stored.account_id) {
        (Some(id), Some(name), Some(account)) => Zone {
            id: id.clone(),
            name: name.clone(),
            account: account.clone(),
        },
        _ => {
            let Some(domain) = &domain else {
                return if mine.is_empty() {
                    Ok(Report::default())
                } else {
                    Err(CfError::NoZone)
                };
            };
            let zone = api.find_zone(domain).await?;
            let found = zone.clone();
            db.call(move |db| set_zone(db, &found))
                .await
                .map_err(|_| CfError::Odd)?;
            zone
        }
    };
    // The main zone first, then the others found for other sites' domains
    // (step 48e).
    let mut zones: Vec<Zone> = vec![zone.clone()];
    zones.extend(
        db.read(other_zones)
            .await
            .map_err(|_| CfError::Odd)?
            .into_iter()
            .filter(|other| other.id != zone.id),
    );
    let mut report = Report::default();
    let mut looked = 0;
    // Records made in a zone it no longer knows (the token or the domain
    // changed) are found again when this token reaches that zone (#179).
    // The rest are said and kept, never forgotten or guessed at, and
    // everything else goes on: Off still removes every record it can reach.
    let mut lost: BTreeMap<String, String> = BTreeMap::new();
    for record in &mine {
        if !zones.iter().any(|known| known.id == record.zone_id) {
            lost.entry(record.zone_id.clone())
                .or_insert_with(|| record.name.clone());
        }
    }
    let mut stranded: BTreeSet<String> = BTreeSet::new();
    for (zone_id, name) in lost {
        let found = if looked < ZONE_LOOKUPS {
            looked += 1;
            match api.find_zone_below(&name, None).await {
                Err(CfError::Token) => return Err(CfError::Token),
                found => found.ok().flatten().filter(|found| found.id == zone_id),
            }
        } else {
            None
        };
        match found {
            Some(found) => {
                let kept = found.clone();
                db.call(move |db| keep_zone(db, &kept, now))
                    .await
                    .map_err(|_| CfError::Odd)?;
                zones.push(found);
            }
            None => {
                stranded.insert(zone_id);
            }
        }
    }
    for record in mine
        .iter()
        .filter(|record| stranded.contains(&record.zone_id))
    {
        report
            .failed
            .push((record.name.clone(), STRANDED.to_string()));
    }
    report.failed.dedup();
    // A name being published for the first time: its own zone, if the
    // token reaches one. That is a zone for another site's domain (step
    // 48e), or a child zone under a known one (`sub.example.com` under
    // `example.com`, #184), where a record in the parent would be hidden.
    // A name in no zone the token can see is left to the owner, as before;
    // one not looked at yet waits for the next sync.
    let mut later: BTreeSet<String> = BTreeSet::new();
    let names: Vec<String> = match stored.mode {
        Mode::Off => Vec::new(),
        _ => {
            let (served, agreed) = db
                .read(|db| Ok((crate::caddy::served_names(db)?, approved(db)?)))
                .await
                .map_err(|_| CfError::Odd)?;
            let served: Vec<String> = served.into_iter().filter(|name| name_ok(name)).collect();
            // Started at a different name each minute, so a few names that
            // never get a record can't keep the rest from being looked at.
            let start = usize::try_from(now / 60).unwrap_or(0) % served.len().max(1);
            for name in served[start..].iter().chain(&served[..start]) {
                let known = zone_for(&zones, name).map(|zone| zone.name.clone());
                let new = !mine.iter().any(|record| record.name == *name);
                if known.as_deref() == Some(name.as_str()) || (known.is_some() && !new) {
                    continue;
                }
                if looked >= ZONE_LOOKUPS {
                    later.insert(name.clone());
                    continue;
                }
                looked += 1;
                match api.find_zone_below(name, known.as_deref()).await {
                    Ok(Some(found)) => {
                        let kept = found.clone();
                        db.call(move |db| keep_zone(db, &kept, now))
                            .await
                            .map_err(|_| CfError::Odd)?;
                        zones.push(found);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        report.failed.push((name.clone(), error.words()));
                        later.insert(name.clone());
                    }
                }
            }
            let served: Vec<String> = served
                .into_iter()
                .filter(|name| !later.contains(name) && zone_for(&zones, name).is_some())
                .collect();
            report.waiting = served
                .iter()
                .filter(|name| !agreed.contains(*name))
                .take(MAX_RECORDS)
                .cloned()
                .collect();
            // Approved first, then the limit: names added by anyone can't
            // push approved ones out.
            served
                .into_iter()
                .filter(|name| agreed.contains(name))
                .take(MAX_RECORDS)
                .collect()
        }
    };
    let mut tunnel_id = stored.tunnel_id.clone();
    let wanted: Vec<Want> = match stored.mode {
        Mode::Off => Vec::new(),
        Mode::Tunnel => {
            let id = match &tunnel_id {
                Some(id) => id.clone(),
                None => {
                    let name = tunnel_name(domain.as_deref().unwrap_or(&zone.name));
                    // A tunnel with this name that Bottleship doesn't know
                    // is someone else's (made by hand, or another
                    // Bottleship's): never taken over, as its routes would
                    // be replaced (#184).
                    if api.find_tunnel(&zone.account, &name).await?.is_some() {
                        return Err(CfError::Said(tunnel_taken_words(&name)));
                    }
                    let id = api.create_tunnel(&zone.account, &name).await?;
                    let run_token = api.tunnel_token(&zone.account, &id).await?;
                    let sealed = sealer
                        .seal("tunnel", &run_token)
                        .map_err(|_| CfError::Odd)?;
                    let kept = id.clone();
                    db.call(move |db| {
                        db.execute(
                            "UPDATE cloudflare SET tunnel_id = ?1, tunnel_token = ?2 WHERE id = 1",
                            (&kept, &sealed),
                        )
                    })
                    .await
                    .map_err(|_| CfError::Odd)?;
                    tunnel_id = Some(id.clone());
                    id
                }
            };
            // A tunnel only answers names in zones of its own account.
            for name in &names {
                if zone_for(&zones, name).is_some_and(|found| found.account != zone.account) {
                    report.failed.push((
                        name.clone(),
                        "its zone is in another Cloudflare account, which can't reach this tunnel"
                            .to_string(),
                    ));
                }
            }
            names
                .iter()
                .filter(|name| {
                    zone_for(&zones, name).is_some_and(|found| found.account == zone.account)
                })
                .map(|name| Want {
                    name: name.clone(),
                    kind: "CNAME",
                    content: [id.as_str(), ".cfargotunnel.com"].concat(),
                    proxied: true,
                })
                .collect()
        }
        Mode::Direct => {
            let Some(v4) = addresses.0 else {
                return Err(CfError::NoAddress);
            };
            let mut wanted: Vec<Want> = names
                .iter()
                .map(|name| Want {
                    name: name.clone(),
                    kind: "A",
                    content: v4.to_string(),
                    proxied: false,
                })
                .collect();
            if stored.ipv6 {
                for name in &names {
                    // IPv6 not known for certain this time: the AAAA kept
                    // as it is, rather than removed and made again.
                    let content = addresses.1.map(|v6| v6.to_string()).or_else(|| {
                        mine.iter()
                            .find(|record| record.name == *name && record.kind == "AAAA")
                            .map(|record| record.content.clone())
                    });
                    if let Some(content) = content {
                        wanted.push(Want {
                            name: name.clone(),
                            kind: "AAAA",
                            content,
                            proxied: false,
                        });
                    }
                }
            }
            wanted
        }
    };
    // Each zone on its own (step 48e): what Cloudflare has at every name
    // involved there, then the changes, made with that zone's id.
    let ours_ids: BTreeSet<String> = mine.iter().map(|record| record.record_id.clone()).collect();
    let mode_key = stored.mode.key().to_string();
    let mut have: BTreeMap<String, Vec<Have>> = BTreeMap::new();
    for here_zone in &zones {
        let belongs =
            |name: &str| zone_for(&zones, name).is_some_and(|found| found.id == here_zone.id);
        let mut look_at: BTreeSet<String> =
            names.iter().filter(|name| belongs(name)).cloned().collect();
        look_at.extend(
            mine.iter()
                .filter(|record| record.zone_id == here_zone.id)
                .map(|record| record.name.clone()),
        );
        if look_at.is_empty() {
            continue;
        }
        let mut have_here: BTreeMap<String, Vec<Have>> = BTreeMap::new();
        let mut unread = None;
        for name in look_at.iter().filter(|name| name_ok(name)) {
            match api.records(&here_zone.id, name).await {
                Ok(found) => {
                    have_here.insert(name.clone(), found);
                }
                Err(CfError::Token) => return Err(CfError::Token),
                Err(error) => {
                    unread = Some(error);
                    break;
                }
            }
        }
        // One other zone that can't be read (removed at Cloudflare, say) is
        // said; the others go on, and its records are kept as they are. The
        // main zone failing stops the sync, so it is alerted on as before.
        if let Some(error) = unread {
            if here_zone.id == zone.id {
                return Err(error);
            }
            let why = error.words();
            report.failed.push((here_zone.name.clone(), why));
            stranded.insert(here_zone.id.clone());
            continue;
        }
        let wanted_here: Vec<Want> = wanted
            .iter()
            .filter(|want| belongs(&want.name))
            .cloned()
            .collect();
        let (changes, left_alone) = plan(&here_zone.name, &wanted_here, &have_here, &ours_ids);
        report.left_alone.extend(left_alone);
        for (name, here) in changes {
            let mut failed = None;
            for change in here {
                if let Err(error) =
                    apply(db, &api, &here_zone.id, &mode_key, change, now, &mut report).await
                {
                    failed = Some(error.words());
                    break;
                }
            }
            if let Some(why) = failed {
                report.failed.push((name, why));
            }
        }
        have.extend(have_here);
    }
    // Kept records Cloudflare no longer has (the owner removed them) are
    // forgotten; the rest were checked now.
    let still: BTreeSet<String> = have
        .values()
        .flatten()
        .map(|record| record.id.clone())
        .collect();
    db.call(move |db| {
        // An approval lasts as long as the name is served: a name removed
        // and added again waits to be agreed to again.
        let served = crate::caddy::served_names(db)?;
        let agreed = approved(db)?;
        for name in agreed.iter().filter(|name| !served.contains(*name)) {
            db.execute("DELETE FROM cloudflare_names WHERE name = ?1", [name])?;
        }
        let gone: Vec<String> = ours(db)?
            .into_iter()
            .filter(|record| {
                !still.contains(&record.record_id)
                    && record.changed_at < now
                    && !stranded.contains(&record.zone_id)
            })
            .map(|record| record.record_id)
            .collect();
        for id in gone {
            db.execute("DELETE FROM cloudflare_records WHERE record_id = ?1", [&id])?;
        }
        db.execute("UPDATE cloudflare_records SET checked_at = ?1", [now])?;
        Ok::<_, rusqlite::Error>(())
    })
    .await
    .map_err(|_| CfError::Odd)?;
    // The tunnel serves exactly the names whose CNAME is Bottleship's now
    // (none when the mode isn't Tunnel), whatever else failed.
    if let Some(id) = &tunnel_id {
        let served: Vec<String> = if stored.mode == Mode::Tunnel {
            let kept = db.read(ours).await.map_err(|_| CfError::Odd)?;
            names
                .iter()
                .filter(|name| {
                    kept.iter()
                        .any(|record| record.name == **name && record.kind == "CNAME")
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let own_certificate = db
            .read(crate::caddy::own_certificate)
            .await
            .map_err(|_| CfError::Odd)?;
        if let Err(error) = api
            .set_tunnel_names(
                &zone.account,
                id,
                &served,
                &stored.caddy_address,
                own_certificate,
            )
            .await
        {
            report
                .failed
                .push((TUNNEL_NAMES.to_string(), error.words()));
        }
    }
    // Home's address changed: worth knowing (a VPN or a shared address
    // would move the domain too).
    let new_v4 = addresses.0.map(|a| a.to_string());
    let moved = stored.mode == Mode::Direct
        && report.failed.is_empty()
        && stored.public_v4.is_some()
        && new_v4.is_some()
        && stored.public_v4 != new_v4;
    let v6 = addresses
        .1
        .map(|a| a.to_string())
        .or(stored.public_v6.clone());
    let skipped = joined(report.left_alone.clone(), 4000);
    let failed: String = report
        .failed
        .iter()
        .map(|(name, why)| shown(&format!("{name}: {why}")))
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(4000)
        .collect();
    let waiting = joined(report.waiting.clone(), 4000);
    db.call(move |db| {
        let db = db.transaction()?;
        db.execute(
            "UPDATE cloudflare SET synced_at = ?1, public_v4 = COALESCE(?2, public_v4),
                    public_v6 = ?3, left_alone = ?4, failed = ?5, waiting = ?6
              WHERE id = 1",
            (now, &new_v4, &v6, &skipped, &failed, &waiting),
        )?;
        if moved && let Some(address) = &new_v4 {
            crate::events::record(
                &db,
                crate::events::EventKind::CloudflareAddress,
                &address_changed_words(address),
                now,
            )?;
        }
        db.commit()
    })
    .await
    .map_err(|_| CfError::Odd)?;
    Ok(report)
}

/// The alert's words when home's address changed.
pub fn address_changed_words(address: &str) -> String {
    format!(
        "Home's public address is now {address}; Bottleship pointed your names at it. If that isn't your home (a VPN, say), switch Cloudflare to Off."
    )
}

/// Makes one change at Cloudflare and keeps the table in step.
async fn apply(
    db: &Db,
    api: &Api,
    zone: &str,
    mode: &str,
    change: Change,
    now: i64,
    report: &mut Report,
) -> Result<(), CfError> {
    let (zone, mode) = (zone.to_string(), mode.to_string());
    let kept = match change {
        Change::Delete { id } => {
            api.delete(&zone, &id).await?;
            report.deleted += 1;
            db.call(move |db| {
                db.execute("DELETE FROM cloudflare_records WHERE record_id = ?1", [&id])
            })
            .await
        }
        Change::Update { id, want } => {
            api.update(&zone, &id, &want).await?;
            report.updated += 1;
            db.call(move |db| {
                db.execute(
                    "UPDATE cloudflare_records SET content = ?2, mode = ?3, changed_at = ?4, checked_at = ?4
                      WHERE record_id = ?1",
                    (&id, &want.content, &mode, now),
                )
            })
            .await
        }
        Change::Create(want) => {
            let id = api.create(&zone, &want).await?;
            report.created += 1;
            remember(db, id, want, zone, mode, now).await
        }
        Change::Adopt { id, want } => remember(db, id, want, zone, mode, now).await,
    };
    kept.map(|_| ()).map_err(|_| CfError::Odd)
}

async fn remember(
    db: &Db,
    id: String,
    want: Want,
    zone: String,
    mode: String,
    now: i64,
) -> Result<usize, crate::db::DbError> {
    db.call(move |db| {
        db.execute(
            "INSERT OR REPLACE INTO cloudflare_records
                (record_id, name, kind, content, mode, zone_id, changed_at, checked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            (&id, &want.name, want.kind, &want.content, &mode, &zone, now),
        )
    })
    .await
}

/// Notes how the last sync went. A problem raises one alert, until a sync
/// works again.
pub fn note(db: &mut Connection, outcome: Result<(), &CfError>, now: i64) -> rusqlite::Result<()> {
    let db = db.transaction()?;
    match outcome {
        Ok(()) => {
            db.execute(
                "UPDATE cloudflare SET problem = NULL, alerted = 0 WHERE id = 1",
                [],
            )?;
        }
        Err(error) => {
            let words = error.words();
            let alerted: bool =
                db.query_row("SELECT alerted FROM cloudflare WHERE id = 1", [], |row| {
                    row.get(0)
                })?;
            db.execute(
                "UPDATE cloudflare SET problem = ?1, alerted = 1 WHERE id = 1",
                [&shown(&words)],
            )?;
            if !alerted {
                crate::events::record(
                    &db,
                    crate::events::EventKind::CloudflareProblem,
                    &words,
                    now,
                )?;
            }
        }
    }
    db.commit()
}

/// Whether there is anything to do: a token, or records still to remove.
fn worth_syncing(db: &Connection) -> rusqlite::Result<bool> {
    let stored = load(db)?;
    let any: bool = db
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM cloudflare_records)",
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false);
    // With records still about, a missing token is said (as a problem).
    Ok(stored.mode != Mode::Off || any || (stored.token.is_some() && stored.tunnel_id.is_some()))
}

/// Keeps records right for as long as Bottleship runs: every 5 minutes, and
/// at once when [`sync_soon`] is called.
pub async fn keep_synced(db: Db, sealer: CloudflareSealer) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(SYNC_SECONDS));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = every.tick() => {}
            () = WAKE.notified() => {}
        }
        if !db.read(worth_syncing).await.unwrap_or(false) {
            continue;
        }
        let mode = db.read(load).await.map(|stored| stored.mode).ok();
        let addresses = if mode == Some(Mode::Direct) {
            public_addresses().await
        } else {
            (None, None)
        };
        let now = jiff::Timestamp::now().as_second();
        let outcome = sync(&db, &sealer, API, addresses, now)
            .await
            .and_then(|report| report.outcome());
        let noted = db
            .call(move |db| note(db, outcome.as_ref().map(|_| ()), now))
            .await;
        if let Err(error) = noted {
            eprintln!("Bottleship couldn't note how Cloudflare went: {error}");
        }
    }
}

static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Syncs soon (after the setting or Caddy's names changed).
pub fn sync_soon() {
    WAKE.notify_one();
}

#[cfg(test)]
mod tests;
