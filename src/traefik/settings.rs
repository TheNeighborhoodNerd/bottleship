//! The text of Bottleship's settings file for Traefik.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use yaml_rust2::{Yaml, YamlLoader};

use crate::caddy::GatedApp;
use crate::web::gate::{GATE_CHECK_PATH, PASS_PATH, USER_HEADER};

/// The highest priority Traefik lets anyone give; higher ones are its own
/// (its answer to Let's Encrypt, say). Only the pass address has it.
pub const PASS_PRIORITY: i64 = i64::MAX - 1000;
/// Every other router of Bottleship's. A router of someone else at this or
/// above could win, see [`super::api::rivals`].
pub const PRIORITY: i64 = PASS_PRIORITY - 1;

// Each comes after [`prefix`].
pub const KEY: &str = "key";
pub const GATE: &str = "gate";
const UNKEY: &str = "unkey";
const TO_HTTPS: &str = "https";
/// Before the fingerprint of the file that holds it.
pub const MARK: &str = "bottleship-mark-";

/// What the file is made from. Names and addresses are already checked
/// (letters, digits, dots, hyphens, `:` and port), the key hexadecimal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub domain: String,
    pub websites: Vec<String>,
    pub apps: Vec<GatedApp>,
    pub upstream: String,
    pub key: String,
    /// For the names, see [`prefix`]: letters and digits.
    pub id: String,
    /// Which of the owner's certificate resolvers to use; none: Traefik's
    /// own choice for the entry point, or its default certificate.
    pub resolver: Option<String>,
}

/// What every name in the file starts with. Its own for each Bottleship: two
/// files with the same name in them clash, and Traefik then uses either, so
/// a gate could turn into nothing at all. The settings the Proxy page gives to
/// paste have plain names. `id` is made once and never changes: the running
/// file must still be known as Bottleship's when a new one is written.
pub fn prefix(id: &str) -> String {
    ["bottleship-", id, "-"].concat()
}

/// Whether this Bottleship wrote the text. Another one's has a mark too, but
/// other names.
pub fn is_ours(text: &str, prefix: &str) -> bool {
    mark_in(text).is_some() && text.contains(&[prefix, GATE, ":"].concat())
}

impl Facts {
    pub fn prefix(&self) -> String {
        prefix(&self.id)
    }

    /// Every name Bottleship answers for in Traefik.
    pub fn names(&self) -> Vec<String> {
        std::iter::once(&self.domain)
            .chain(&self.websites)
            .chain(self.apps.iter().map(|app| &app.address))
            .cloned()
            .collect()
    }
}

/// The entry points of the running Traefik that Bottleship's routers go on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entries {
    pub all: Vec<String>,
    /// Those that also take plain http.
    pub plain: Vec<String>,
}

/// A router as it must show up in Traefik.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub name: String,
    pub rule: String,
    pub service: String,
    pub priority: i64,
    pub middlewares: Vec<String>,
    pub entries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub text: String,
    /// The middleware named after this very text: Traefik lists it once it
    /// has taken the file.
    pub mark: String,
    pub routers: Vec<Wanted>,
    pub prefix: String,
    pub gate: String,
}

/// Whether [`build`] gives a router this name.
pub fn is_router_name(prefix: &str, name: &str) -> bool {
    let Some(name) = name.strip_prefix(prefix) else {
        return false;
    };
    let name = name
        .strip_suffix("-pass")
        .or_else(|| name.strip_suffix("-http"))
        .unwrap_or(name);
    let numbered = |kind: &str| {
        name.strip_prefix(kind)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit()))
    };
    name == "hub" || numbered("app-") || numbered("website-")
}

/// Whether a certificate resolver's name can go into the file.
pub fn resolver_ok(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Builds the file. `None` when it doesn't read back as what was meant: it is
/// then never written.
pub fn build(facts: &Facts, entries: &Entries) -> Option<Settings> {
    let prefix = facts.prefix();
    let ours = |name: &str| [&prefix, name].concat();
    let hub = ours("hub");
    let mut routers = Vec::new();
    let mut services = Map::new();
    let server = |place: &str| {
        let url = ["http://", place].concat();
        json!({"loadBalancer": {"servers": [{"url": url}]}})
    };
    services.insert(hub.clone(), server(&facts.upstream));
    let mut add = |name: &str, host: &str, service: &str, gated: bool| {
        let rule = format!("Host(`{host}`)");
        let to_app: &[&str] = if gated { &[KEY, GATE, UNKEY] } else { &[KEY] };
        let to_app: Vec<String> = to_app.iter().map(|one| ours(one)).collect();
        routers.push((
            router(name, &rule, service, PRIORITY, to_app, &entries.all),
            true,
        ));
        if gated {
            let rule = format!("{rule} && Path(`{PASS_PATH}`)");
            let name = [name, "-pass"].concat();
            let key = vec![ours(KEY)];
            routers.push((
                router(&name, &rule, &hub, PASS_PRIORITY, key, &entries.all),
                true,
            ));
        }
        // Without this one, a router of someone else on the plain http entry
        // point could still answer there.
        if !entries.plain.is_empty() {
            let name = [name, "-http"].concat();
            let to_https = vec![ours(TO_HTTPS)];
            routers.push((
                router(&name, &rule, &hub, PRIORITY, to_https, &entries.plain),
                false,
            ));
        }
    };
    add(&hub, &facts.domain, &hub, false);
    for (n, website) in facts.websites.iter().enumerate() {
        add(&ours(&format!("website-{}", n + 1)), website, &hub, false);
    }
    for (n, app) in facts.apps.iter().enumerate() {
        let name = ours(&format!("app-{}", n + 1));
        services.insert(name.clone(), server(&app.upstream));
        add(&name, &app.address, &name, true);
    }

    let tls = match &facts.resolver {
        Some(resolver) if !resolver_ok(resolver) => return None,
        Some(resolver) => json!({"certResolver": resolver}),
        None => json!({}),
    };
    let mut listed = Map::new();
    for (wanted, https) in &routers {
        let mut one = json!({
            "rule": wanted.rule,
            "service": wanted.service,
            "priority": wanted.priority,
            "middlewares": wanted.middlewares,
            "entryPoints": wanted.entries,
        });
        if *https && let Some(one) = one.as_object_mut() {
            one.insert("tls".into(), tls.clone());
        }
        listed.insert(wanted.name.clone(), one);
    }
    let gate = ["http://", &facts.upstream, GATE_CHECK_PATH].concat();
    let signature = crate::auth::identity::SIGNATURE_HEADER;
    let sent = |headers: Value| json!({"headers": {"customRequestHeaders": headers}});
    let mut middlewares = Map::new();
    middlewares.insert(
        ours(KEY),
        sent(json!({
            "X-Bottleship-Proxy-Key": facts.key,
            "X-Bottleship-Proxy": "traefik",
            USER_HEADER: "",
            signature: "",
        })),
    );
    middlewares.insert(
        ours(GATE),
        json!({"forwardAuth": {
            "address": gate,
            // Cookie: the visitor's cookies without the app's Bottleship pass.
            "authResponseHeaders": [USER_HEADER, signature, "Cookie"],
        }}),
    );
    middlewares.insert(
        ours(UNKEY),
        sent(json!({"X-Bottleship-Proxy-Key": "", "X-Bottleship-Proxy": ""})),
    );
    middlewares.insert(
        ours(TO_HTTPS),
        json!({"redirectScheme": {"scheme": "https", "permanent": true}}),
    );
    let mut all = json!({"http": {
        "middlewares": middlewares,
        "routers": listed,
        "services": services,
    }});
    let fingerprint = crate::auth::hex(&Sha256::digest(yaml(&all).as_bytes()));
    let fingerprint = fingerprint.get(..16)?;
    let mark = [MARK, fingerprint].concat();
    all.pointer_mut("/http/middlewares")?
        .as_object_mut()?
        .insert(
            mark.clone(),
            sent(json!({"X-Bottleship-Mark": fingerprint})),
        );

    let text = [HEAD, &yaml(&all)].concat();
    // Traefik runs the file through a template first: nothing may look like one.
    let read = YamlLoader::load_from_str(&text).ok()?;
    if text.contains("{{") || read.len() != 1 || !same(read.first()?, &all) {
        return None;
    }
    Some(Settings {
        text,
        mark,
        routers: routers.into_iter().map(|(wanted, ..)| wanted).collect(),
        prefix,
        gate,
    })
}

const HEAD: &str = "# Written by Bottleship, and written again with every change: don't edit it.\n\
     # It holds Bottleship's proxy key. Keep it private.\n";

fn router(
    name: &str,
    rule: &str,
    service: &str,
    priority: i64,
    middlewares: Vec<String>,
    on: &[String],
) -> Wanted {
    Wanted {
        name: name.to_string(),
        rule: rule.to_string(),
        service: service.to_string(),
        priority,
        middlewares,
        entries: on.to_vec(),
    }
}

/// The mark in a file written before, if it is one of ours.
pub fn mark_in(text: &str) -> Option<String> {
    let after = text.split(MARK).nth(1)?;
    let fingerprint = after.get(..16)?;
    fingerprint
        .bytes()
        .all(|byte| byte.is_ascii_hexdigit())
        .then(|| [MARK, fingerprint].concat())
}

/// Data as YAML, one thing a line. Every text is quoted the JSON way, which
/// YAML reads the same.
fn yaml(value: &Value) -> String {
    let mut text = String::new();
    write(&mut text, value, 0);
    text
}

fn write(text: &mut String, value: &Value, deep: usize) {
    let Value::Object(map) = value else { return };
    for (name, value) in map {
        text.push_str(&"  ".repeat(deep));
        text.push_str(name);
        text.push(':');
        match value {
            Value::Object(inner) if !inner.is_empty() => {
                text.push('\n');
                write(text, value, deep + 1);
            }
            // JSON on one line is YAML too.
            _ => {
                text.push(' ');
                text.push_str(&value.to_string());
                text.push('\n');
            }
        }
    }
}

/// Whether YAML holds exactly this data.
fn same(yaml: &Yaml, json: &Value) -> bool {
    match (yaml, json) {
        (Yaml::Hash(read), Value::Object(meant)) => {
            read.len() == meant.len()
                && meant.iter().all(|(name, meant)| {
                    read.get(&Yaml::String(name.clone()))
                        .is_some_and(|read| same(read, meant))
                })
        }
        (Yaml::Array(read), Value::Array(meant)) => {
            read.len() == meant.len()
                && read
                    .iter()
                    .zip(meant)
                    .all(|(read, meant)| same(read, meant))
        }
        (Yaml::String(read), Value::String(meant)) => read == meant,
        (Yaml::Integer(read), Value::Number(meant)) => Some(*read) == meant.as_i64(),
        (Yaml::Boolean(read), Value::Bool(meant)) => read == meant,
        _ => false,
    }
}
