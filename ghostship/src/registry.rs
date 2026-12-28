//! "Newer image available" (#71): once a day, on a machine that allows
//! `update`, Ghostship asks each image's own registry which image its tag
//! points to now (the Registry v2 API: `HEAD /v2/<repo>/manifests/<tag>`,
//! `Docker-Content-Digest`), with an anonymous token when the registry asks
//! for one. Podman's Docker-compatible API can't do this, so Ghostship asks
//! the registry itself.
//!
//! Only HTTPS, only the image's own registry, never a private, loopback or
//! link-local address (checked on the address actually connected to), a
//! token only from the registry's own domain or a known token service,
//! nothing followed elsewhere, small answers, short time limits. A registry
//! that wants a login is "not known": no password is ever sent.
//!
//! For an image with a newer one waiting, its labels are read too (version,
//! project page, build day): the two manifests and the small config file.
//! A registry keeps that file elsewhere, so this one read follows one
//! redirect, to a public address over HTTPS, with no login or token.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::time::Duration;

use bollard::Docker;
use bollard::query_parameters::ListImagesOptionsBuilder;
use ghostship_engine::storage::same_image;
use ghostship_proto::updates::{Change, MAX_LABEL, MAX_PROJECT};

/// Checked this often, at most this many tags, this many at once.
const EVERY_SECONDS: u64 = 24 * 60 * 60;
const FIRST_SECONDS: u64 = 15 * 60;
const MAX_TAGS: usize = 500;
const AT_ONCE: usize = 4;
const REQUEST_SECONDS: u64 = 10;
/// A registry that doesn't answer this many times in a row is left until the
/// next check.
const GIVE_UP_AFTER: usize = 3;
/// The most newer images whose labels are kept.
const MAX_LABELS: usize = 200;
/// The most of an answer read (a token, a manifest, an image's config).
const MAX_BODY: usize = 512 * 1024;
/// The longest a redirect's address may be (signed storage links are long).
const MAX_LOCATION: usize = 4000;
/// Token services besides the registry's own domain.
const TOKEN_SERVICES: [&str; 2] = ["auth.docker.io", "ghcr.io"];

/// A registry's answer about one tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// It has a newer image than the one here.
    newer: bool,
    /// The start of the newest image's digest.
    newest: String,
    at: i64,
}

/// The answers so far, by tag. A
/// registry error is never kept, so the next check asks again (C2; Portainer
/// keeps answers a day but errors only minutes).
static LAST: Mutex<Option<HashMap<String, Answered>>> = Mutex::new(None);

/// How many times an answer has been dropped.
static DROPS: AtomicU64 = AtomicU64::new(0);
/// Tags whose answer was dropped, and the number of that drop: a check
/// already under way must not put the old one back.
static FORGOTTEN: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// The number of the last drop.
pub fn drops() -> u64 {
    DROPS.load(Ordering::SeqCst)
}

/// The names an answer about `image` may be kept under: as written, with its
/// tag, and as Docker lists that tag, without Docker Hub's prefix, which a
/// container made from the full name keeps.
fn spellings(image: &str) -> impl Iterator<Item = String> {
    [
        Some(image.to_string()),
        crate::update::reference(image),
        Some(same_image(image)),
    ]
    .into_iter()
    .flatten()
}

/// What was kept about `image`, under any of its [`spellings`].
fn kept<T>(image: &str, said: impl Fn(&Answered) -> T) -> Option<T> {
    let last = LAST.lock().ok()?;
    let last = last.as_ref()?;
    spellings(image).find_map(|name| last.get(&name)).map(said)
}

/// Drops what is known of an image's tag, so the next check asks again.
pub fn forget(image: &str) {
    let number = DROPS.fetch_add(1, Ordering::SeqCst) + 1;
    for name in spellings(image) {
        if let Ok(mut last) = LAST.lock()
            && let Some(last) = last.as_mut()
        {
            last.remove(&name);
        }
        if let Ok(mut forgotten) = FORGOTTEN.lock() {
            forgotten
                .get_or_insert_with(HashMap::new)
                .insert(name, number);
        }
    }
}

/// Keeps the answers of a check made at `at`, but none for a tag dropped
/// after drop number `seen`, the last one when the check began.
fn keep_answers(found: HashMap<String, (bool, String)>, at: i64, seen: u64) {
    let forgotten = FORGOTTEN
        .lock()
        .ok()
        .and_then(|forgotten| forgotten.clone())
        .unwrap_or_default();
    if let Ok(mut last) = LAST.lock() {
        let kept = last.get_or_insert_with(HashMap::new);
        for (tag, (newer, digest)) in found {
            if forgotten.get(&tag).is_some_and(|dropped| *dropped > seen) {
                continue;
            }
            let newest = digest
                .trim_start_matches("sha256:")
                .chars()
                .take(ghostship_proto::updates::VERSION_CHARS)
                .collect();
            kept.insert(tag, Answered { newer, newest, at });
        }
    }
}

/// Where a reference's manifests are asked for: the registry's host (and
/// port), the repository's path there, and the tag.
pub fn place(reference: &str) -> Option<(String, String, String)> {
    let reference = crate::update::reference(reference)?;
    let (repository, tag) = crate::update::split_reference(&reference);
    let registry = crate::update::registry_of(repository);
    if crate::update::is_loopback(registry) {
        return None;
    }
    let path = if registry == "docker.io" {
        let name = repository
            .strip_prefix("docker.io/")
            .or_else(|| repository.strip_prefix("index.docker.io/"))
            .unwrap_or(repository);
        if name.contains('/') {
            name.to_string()
        } else {
            format!("library/{name}")
        }
    } else {
        repository
            .strip_prefix(&format!("{registry}/"))?
            .to_string()
    };
    let host = if registry == "docker.io" {
        "registry-1.docker.io".to_string()
    } else {
        registry.to_string()
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-/:".contains(c))
    };
    (ok(&host) && ok(&path) && ok(tag) && !path.contains(".."))
        .then(|| (host, path, tag.to_string()))
}

/// An address on the public internet (see `ghostship_proto::net::on_internet`).
pub fn public(ip: IpAddr) -> bool {
    ghostship_proto::net::on_internet(ip)
}

/// `Bearer realm="https://auth.docker.io/token",service="…",scope="…"`.
pub fn challenge(header: &str) -> Option<(String, Vec<(String, String)>)> {
    let rest = header.trim().strip_prefix("Bearer ")?;
    let mut realm = None;
    let mut query = Vec::new();
    for part in rest.split(',') {
        let (key, value) = part.trim().split_once('=')?;
        let value = value.trim().trim_matches('"').to_string();
        match key.trim() {
            "realm" => realm = Some(value),
            "service" | "scope" => query.push((key.trim().to_string(), value)),
            _ => {}
        }
    }
    Some((realm?, query))
}

/// Whether a token service may be asked: HTTPS, and the registry's own
/// domain (or under it) or a known token service.
pub fn realm_ok(realm: &str, registry_host: &str) -> Option<(String, String)> {
    let rest = realm.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let registry = registry_host
        .split(':')
        .next()
        .unwrap_or(registry_host)
        .to_ascii_lowercase();
    let parent = registry
        .split_once('.')
        .map(|(_, parent)| parent.to_string());
    let same = host == registry
        || parent.as_deref().is_some_and(|parent| {
            parent.contains('.') && (host == parent || host.ends_with(&format!(".{parent}")))
        });
    let known = TOKEN_SERVICES.contains(&host.as_str());
    (same || known).then(|| (host, format!("/{path}")))
}

/// Whether a token service may be sent a login: HTTPS, and the registry's
/// own domain (as [`realm_ok`]), plus exactly Docker Hub's and GitHub's own
/// token services. Never the other known services for another registry.
pub fn realm_ok_with_login(realm: &str, registry_host: &str) -> Option<(String, String)> {
    let rest = realm.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let registry = ghostship_proto::registries::normal_registry(registry_host)?;
    let bare = registry.split(':').next().unwrap_or(&registry).to_string();
    let parent = bare.split_once('.').map(|(_, parent)| parent.to_string());
    let same = host == bare
        || parent.as_deref().is_some_and(|parent| {
            parent.contains('.') && (host == parent || host.ends_with(&format!(".{parent}")))
        });
    let known = matches!(
        (registry.as_str(), host.as_str()),
        ("docker.io", "auth.docker.io") | ("ghcr.io", "ghcr.io")
    );
    (same || known).then(|| (host, format!("/{path}")))
}

/// Where a registry (normal) is asked: Docker Hub's API host for docker.io.
fn api_host(registry: &str) -> &str {
    if registry == "docker.io" {
        "registry-1.docker.io"
    } else {
        registry
    }
}

fn basic(login: &(String, String)) -> String {
    format!(
        "Basic {}",
        crate::registries::base64_encode(format!("{}:{}", login.0, login.1).as_bytes())
    )
}

/// Checks a login against the registry before it is kept: `GET /v2/` with
/// it (Basic), or a token asked with it from the registry's own token
/// service (Bearer). Never says the password.
pub async fn check_login(
    registry: &str,
    login: &(String, String),
    named: &[String],
) -> Result<(), String> {
    let host = api_host(registry).to_string();
    let first = https(&host, "GET", "/v2/", &[], named).await?;
    match first.status {
        200 => return Ok(()),
        401 => {}
        other => return Err(format!("the registry answered {other}")),
    }
    let said = first.authenticate.unwrap_or_default();
    if said.trim_start().to_ascii_lowercase().starts_with("basic") {
        let again = https(
            &host,
            "GET",
            "/v2/",
            &[("Authorization", basic(login))],
            named,
        )
        .await?;
        return if again.status == 200 {
            Ok(())
        } else {
            Err("the registry refused the login".to_string())
        };
    }
    let (realm, query) =
        challenge(&said).ok_or("the registry asks for a login Ghostship can't use")?;
    let (token_host, token_path) = realm_ok_with_login(&realm, registry)
        .ok_or("the registry's token service isn't its own, so the login wasn't sent")?;
    let query: Vec<String> = query
        .iter()
        .map(|(key, value)| format!("{key}={}", encode(value)))
        .collect();
    let token_path = if query.is_empty() {
        token_path
    } else {
        format!("{token_path}?{}", query.join("&"))
    };
    let token = https(
        &token_host,
        "GET",
        &token_path,
        &[("Authorization", basic(login))],
        named,
    )
    .await?;
    if token.status != 200 {
        return Err("the registry refused the login".to_string());
    }
    let json: serde_json::Value =
        serde_json::from_slice(&token.body).map_err(|_| "the registry gave no token")?;
    json.get("token")
        .or_else(|| json.get("access_token"))
        .and_then(|t| t.as_str())
        .filter(|t| !t.is_empty())
        .map(|_| ())
        .ok_or_else(|| "the registry gave no token".to_string())
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// What one exchange gave: status, the two headers wanted, and (for a GET)
/// up to [`MAX_BODY`] of the answer.
struct Answer {
    status: u16,
    authenticate: Option<String>,
    digest: Option<String>,
    location: Option<String>,
    body: Vec<u8>,
}

/// One HTTPS request to `host` (port 443 unless given), connecting only to
/// a public address.
async fn https(
    host_port: &str,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    named: &[String],
) -> Result<Answer, String> {
    use http_body_util::{BodyExt, Empty, Limited};
    use hyper::body::Bytes;
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => (
            host.to_string(),
            port.parse::<u16>().map_err(|_| "a bad port")?,
        ),
        _ => (host_port.to_string(), 443),
    };
    let work = async {
        let address = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| format!("can't find {host}: {e}"))?
            .find(|address| crate::registries::address_ok(address.ip(), &host, named))
            .ok_or_else(|| format!("{host} isn't on the internet (a registry at home needs its name in GHOSTSHIP_REGISTRY_HOSTS)"))?;
        let tcp = tokio::net::TcpStream::connect(address)
            .await
            .map_err(|e| format!("can't connect: {e}"))?;
        let name = rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|_| "a bad host name".to_string())?;
        let tls = tokio_rustls::TlsConnector::from(crate::watch::tls())
            .connect(name, tcp)
            .await
            .map_err(|e| format!("TLS: {e}"))?;
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(tls))
                .await
                .map_err(|e| e.to_string())?;
        let driving = tokio::spawn(connection);
        let mut builder = hyper::Request::builder()
            .method(method)
            .uri(path)
            .header("Host", host_port)
            .header("User-Agent", "Ghostship");
        for (name, value) in headers {
            builder = builder.header(*name, value.as_str());
        }
        let request = builder
            .body(Empty::<Bytes>::new())
            .map_err(|e| e.to_string())?;
        let answer = sender
            .send_request(request)
            .await
            .map_err(|e| e.to_string());
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => {
                driving.abort();
                return Err(why);
            }
        };
        let header = |name: &str| {
            answer
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(|value| value.chars().take(1000).collect::<String>())
        };
        let location = answer
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.len() <= MAX_LOCATION)
            .map(str::to_string);
        let (status, authenticate, digest) = (
            answer.status().as_u16(),
            header("www-authenticate"),
            header("docker-content-digest"),
        );
        let body = if method == "GET" && status == 200 {
            Limited::new(answer.into_body(), MAX_BODY)
                .collect()
                .await
                .map(|collected| collected.to_bytes().to_vec())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        driving.abort();
        Ok(Answer {
            status,
            authenticate,
            digest,
            location,
            body,
        })
    };
    tokio::time::timeout(Duration::from_secs(REQUEST_SECONDS), work)
        .await
        .map_err(|_| "no answer in time".to_string())?
}

const MANIFESTS: &str = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";

/// A status that says "not now", whatever was asked.
fn busy(status: u16) -> bool {
    status == 429 || status >= 500
}

/// One request to the registry, answering its challenge with a token or the
/// login. Gives the answer and the `Authorization` that got it. `silent` is
/// set when the registry (or its token service) didn't answer.
async fn asked(
    host: &str,
    method: &str,
    path: &str,
    login: Option<&(String, String)>,
    named: &[String],
    silent: &mut bool,
) -> Result<(Answer, Option<String>), String> {
    let accept = ("Accept", MANIFESTS.to_string());
    let first = https(host, method, path, std::slice::from_ref(&accept), named)
        .await
        .inspect_err(|_| *silent = true)?;
    *silent |= busy(first.status);
    if first.status != 401 {
        return Ok((first, None));
    }
    let said = first.authenticate.clone().unwrap_or_default();
    let authorization = if said.trim_start().to_ascii_lowercase().starts_with("basic") {
        basic(login.ok_or("the registry wants a login")?)
    } else {
        let (realm, query) = challenge(&said).ok_or("the registry wants a login")?;
        // With a login, only the registry's own token service is asked.
        let (token_host, token_path) = match login {
            Some(_) => realm_ok_with_login(&realm, host),
            None => realm_ok(&realm, host),
        }
        .ok_or("the registry's token service isn't its own")?;
        let query: Vec<String> = query
            .iter()
            .map(|(key, value)| format!("{key}={}", encode(value)))
            .collect();
        let token_path = if query.is_empty() {
            token_path
        } else {
            format!("{token_path}?{}", query.join("&"))
        };
        let token_headers: Vec<(&str, String)> = login
            .map(|login| ("Authorization", basic(login)))
            .into_iter()
            .collect();
        let token = https(&token_host, "GET", &token_path, &token_headers, named)
            .await
            .inspect_err(|_| *silent = true)?;
        *silent |= busy(token.status);
        let json: serde_json::Value =
            serde_json::from_slice(&token.body).map_err(|_| "no token")?;
        let token = json
            .get("token")
            .or_else(|| json.get("access_token"))
            .and_then(|t| t.as_str())
            .filter(|t| t.len() < 8192)
            .ok_or("no token (the image may be private)")?;
        format!("Bearer {token}")
    };
    let again = https(
        host,
        method,
        path,
        &[accept, ("Authorization", authorization.clone())],
        named,
    )
    .await
    .inspect_err(|_| *silent = true)?;
    *silent |= busy(again.status);
    Ok((again, Some(authorization)))
}

/// A `sha256:` digest, written the one way.
fn digest_ok(digest: &str) -> bool {
    digest.len() == 71
        && digest.starts_with("sha256:")
        && digest[7..].chars().all(|c| c.is_ascii_hexdigit())
}

/// The digest a tag points to now, or why not. `silent` is set when the
/// registry didn't answer.
pub async fn remote_digest(
    reference: &str,
    login: Option<&(String, String)>,
    named: &[String],
    silent: &mut bool,
) -> Result<String, String> {
    let (host, path, tag) = place(reference).ok_or("not an image a registry can be asked about")?;
    let manifest = format!("/v2/{path}/manifests/{tag}");
    let (answer, _) = asked(&host, "HEAD", &manifest, login, named, silent).await?;
    if answer.status != 200 {
        return Err(format!("the registry answered {}", answer.status));
    }
    answer
        .digest
        .filter(|digest| digest_ok(digest))
        .ok_or_else(|| "no digest in the answer".to_string())
}

fn document(answer: &Answer) -> Result<serde_json::Value, String> {
    if answer.status != 200 {
        return Err(format!("the registry answered {}", answer.status));
    }
    serde_json::from_slice(&answer.body).map_err(|_| "not an answer Ghostship reads".to_string())
}

/// In a list of manifests, the one for this kind of machine.
pub fn for_platform(list: &serde_json::Value, architecture: &str) -> Option<String> {
    list.get("manifests")?
        .as_array()?
        .iter()
        .find(|one| {
            let platform = |key: &str| one.pointer(&["/platform/", key].concat());
            platform("os").and_then(|v| v.as_str()) == Some("linux")
                && platform("architecture").and_then(|v| v.as_str()) == Some(architecture)
        })?
        .get("digest")?
        .as_str()
        .filter(|digest| digest_ok(digest))
        .map(str::to_string)
}

/// A label's words, without control characters, cut.
fn label(value: Option<&serde_json::Value>) -> Option<String> {
    let text: String = value?
        .as_str()?
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PROJECT)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// A build time's day: `2026-12-03T10:00:00Z` → `2026-12-03`.
pub fn day(created: &str) -> Option<String> {
    let day = created.get(..10)?;
    day.bytes()
        .enumerate()
        .all(|(at, b)| match at {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
        .then(|| day.to_string())
}

/// An image's version and project page, from its labels.
pub fn from_labels(labels: &dyn Fn(&str) -> Option<String>) -> (Option<String>, Option<String>) {
    let version = labels("org.opencontainers.image.version")
        .map(|one| ghostship_proto::updates::cut(&one, MAX_LABEL));
    let project = labels("org.opencontainers.image.source")
        .or_else(|| labels("org.opencontainers.image.url"))
        .filter(|one| one.starts_with("https://"));
    (version, project)
}

/// The registries at home a redirect may lead to: only when the image's own
/// registry is one of them, so a public one can't point inward.
fn named_for<'a>(registry: &str, named: &'a [String]) -> &'a [String] {
    // A home address passes only for a named host.
    let home = IpAddr::from([10, 0, 0, 1]);
    if crate::registries::address_ok(home, registry, named) {
        named
    } else {
        &[]
    }
}

/// What the image a tag has now says about itself.
pub async fn newest_labels(
    reference: &str,
    architecture: &str,
    login: Option<&(String, String)>,
    named: &[String],
) -> Result<Change, String> {
    let (host, path, tag) = place(reference).ok_or("not an image a registry can be asked about")?;
    let manifest = |name: &str| format!("/v2/{path}/manifests/{name}");
    // Read once for a report: a registry that is silent here is simply not read.
    let mut silent = false;
    let (first, mut authorization) =
        asked(&host, "GET", &manifest(&tag), login, named, &mut silent).await?;
    let mut found = document(&first)?;
    if found.get("manifests").is_some() {
        let digest = for_platform(&found, architecture).ok_or("no image for this machine")?;
        let (one, auth) =
            asked(&host, "GET", &manifest(&digest), login, named, &mut silent).await?;
        authorization = auth.or(authorization);
        found = document(&one)?;
    }
    let config = found
        .pointer("/config/digest")
        .and_then(|v| v.as_str())
        .filter(|digest| digest_ok(digest))
        .ok_or("the manifest names no config")?;
    let blob = format!("/v2/{path}/blobs/{config}");
    let headers: Vec<(&str, String)> = authorization
        .map(|value| ("Authorization", value))
        .into_iter()
        .collect();
    let mut answer = https(&host, "GET", &blob, &headers, named).await?;
    if matches!(answer.status, 301 | 302 | 303 | 307 | 308) {
        let to = answer.location.ok_or("a redirect to nowhere")?;
        let rest = to
            .strip_prefix("https://")
            .ok_or("a redirect that isn't https")?;
        let (there, path) = rest.split_once('/').ok_or("a redirect to nowhere")?;
        // No login and no token goes to where the file is kept.
        let named = named_for(&host, named);
        answer = https(there, "GET", &format!("/{path}"), &[], named).await?;
    }
    let file = document(&answer)?;
    let (will, project) = from_labels(&|key| label(file.get("config")?.get("Labels")?.get(key)));
    Ok(Change {
        have: None,
        will,
        built: file.get("created").and_then(|v| v.as_str()).and_then(day),
        project,
    })
}

/// One image's labels as read, or not (asked again after a day).
type Read = (Option<Change>, i64);
/// The labels of newer images, by tag and the newest digest's start.
static LABELS: Mutex<Option<HashMap<(String, String), Read>>> = Mutex::new(None);

/// The labels of the newer image of a tag, kept so each newer image is read
/// once. `left` is how many registry reads this report may still make
/// (Docker Hub counts them against its pull limit).
pub async fn labels_kept(
    settings: &crate::config::Settings,
    reference: &str,
    newest: &str,
    architecture: &str,
    now: i64,
    left: &mut usize,
) -> Option<Change> {
    let key = (reference.to_string(), newest.to_string());
    let kept = LABELS
        .lock()
        .ok()
        .and_then(|labels| labels.as_ref()?.get(&key).cloned());
    if let Some((change, at)) = kept {
        let day = i64::try_from(EVERY_SECONDS).unwrap_or(i64::MAX);
        if change.is_some() || now.saturating_sub(at) < day {
            return change;
        }
    }
    *left = left.checked_sub(1)?;
    let store = crate::registries::Store::load(&settings.data);
    let host = crate::registries::read_host_files(&settings.registry_auth);
    let logins = crate::registries::all_credentials(&store, &host);
    let login = place(reference)
        .and_then(|(host, _, _)| ghostship_proto::registries::normal_registry(&host))
        .and_then(|registry| logins.get(&registry));
    let read = tokio::time::timeout(
        Duration::from_secs(2 * REQUEST_SECONDS),
        newest_labels(reference, architecture, login, &settings.registry_hosts),
    )
    .await
    .ok()
    .and_then(Result::ok);
    if let Ok(mut labels) = LABELS.lock() {
        let labels = labels.get_or_insert_with(HashMap::new);
        // Old versions are never asked for again: start over when full.
        if labels.len() >= MAX_LABELS {
            labels.clear();
        }
        labels.insert(key, (read.clone(), now));
    }
    read
}

/// The tags containers run first, then the rest, at most [`MAX_TAGS`]; and
/// how many didn't fit. `used`: each container's image.
fn in_order(
    mut tags: Vec<(String, Vec<String>)>,
    used: &[String],
) -> (Vec<(String, Vec<String>)>, usize) {
    let used: HashSet<String> = used.iter().map(|image| same_image(image)).collect();
    tags.sort_by_cached_key(|(tag, _)| !used.contains(&same_image(tag)));
    let left_out = tags.len().saturating_sub(MAX_TAGS);
    tags.truncate(MAX_TAGS);
    (tags, left_out)
}

/// Said once: there are more tags than a check asks about.
static LEFT_OUT: Once = Once::new();

/// Each local tag with the digests its image has for its repository, in the
/// order of [`in_order`].
async fn local_tags(docker: &Docker) -> Vec<(String, Vec<String>)> {
    let Ok(images) = docker
        .list_images(Some(ListImagesOptionsBuilder::default().all(false).build()))
        .await
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for image in images {
        for tag in image
            .repo_tags
            .iter()
            .filter(|t| t.as_str() != "<none>:<none>")
        {
            let digests: Vec<String> = image
                .repo_digests
                .iter()
                .filter_map(|d| d.split_once('@').map(|(_, digest)| digest.to_string()))
                .collect();
            out.push((tag.clone(), digests));
        }
    }
    let used: Vec<String> = crate::containers::list(docker)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|container| container.image)
        .collect();
    let (tags, left_out) = in_order(out, &used);
    if left_out > 0 {
        LEFT_OUT.call_once(|| {
            eprintln!(
                "This machine has more image tags than one update check asks about ({MAX_TAGS}): {left_out} left out, images no container runs before any other."
            );
        });
    }
    tags
}

/// Asks every registry, a few at once: tag → newer available, and the digest
/// the tag has now.
pub async fn check(
    tags: Vec<(String, Vec<String>)>,
    logins: &HashMap<String, (String, String)>,
    named: &[String],
) -> HashMap<String, (bool, String)> {
    in_turn(tags, |tag| async move {
        let login = place(&tag)
            .and_then(|(host, _, _)| ghostship_proto::registries::normal_registry(&host))
            .and_then(|registry| logins.get(&registry));
        let mut silent = false;
        let remote = remote_digest(&tag, login, named, &mut silent).await;
        (remote, silent)
    })
    .await
}

/// Asks `ask` about each tag, a few at once; it says the digest the tag has
/// now, and whether the registry didn't answer. One that doesn't answer
/// [`GIVE_UP_AFTER`] times in a row isn't asked again in this check.
async fn in_turn<F, A>(tags: Vec<(String, Vec<String>)>, ask: F) -> HashMap<String, (bool, String)>
where
    F: Fn(String) -> A,
    A: Future<Output = (Result<String, String>, bool)>,
{
    let registry = |tag: &str| place(tag).map(|(host, _, _)| host);
    let mut silences: HashMap<String, usize> = HashMap::new();
    let mut waiting = tags.into_iter();
    let mut out = HashMap::new();
    loop {
        let next: Vec<_> = waiting
            .by_ref()
            .filter(|(tag, _)| {
                registry(tag)
                    .and_then(|host| silences.get(&host))
                    .is_none_or(|times| *times < GIVE_UP_AFTER)
            })
            .take(AT_ONCE)
            .collect();
        if next.is_empty() {
            return out;
        }
        let asked = futures_util::future::join_all(next.into_iter().map(|(tag, local)| {
            let answer = ask(tag.clone());
            async move { (tag, local, answer.await) }
        }))
        .await;
        for (tag, local, (remote, silent)) in asked {
            if let Some(host) = registry(&tag) {
                let times = silences.entry(host).or_default();
                *times = if silent { *times + 1 } else { 0 };
            }
            // An image built here has no digest: not known.
            if let (Ok(remote), false) = (remote, local.is_empty()) {
                out.insert(tag, (!local.contains(&remote), remote));
            }
        }
    }
}

/// Whether a tag has a newer image, from the last check (`None`: not known).
pub fn newer(tag: &str) -> Option<bool> {
    kept(tag, |answered| answered.newer)
}

/// What the last check said of this image's tag, if it could ask.
pub fn answer(image: &str) -> Option<bool> {
    newer(image)
}

/// Whether the last check found a newer image for this one's tag.
pub fn waits(image: &str) -> bool {
    answer(image) == Some(true)
}

/// Which image a tag has now, from the last check: the start of its digest.
pub fn newest(tag: &str) -> Option<String> {
    kept(tag, |answered| answered.newest.clone())
}

/// The tags to ask now: never answered, or answered more than `gap`
/// seconds ago.
pub fn due(
    tags: Vec<(String, Vec<String>)>,
    answered: &HashMap<String, Answered>,
    now: i64,
    gap: i64,
) -> Vec<(String, Vec<String>)> {
    tags.into_iter()
        .filter(|(tag, _)| {
            answered
                .get(tag)
                .is_none_or(|one| now.saturating_sub(one.at) >= gap || one.at > now)
        })
        .collect()
}

/// Asks the registries for the tags that are due and keeps the answers.
/// The daily check asks every tag again; "Check now" only what is unknown
/// or a day old.
pub async fn check_due(docker: &Docker, settings: &crate::config::Settings, now: i64) {
    // A little under a day, so the daily check asks every tag again.
    let gap = i64::try_from(EVERY_SECONDS).unwrap_or(i64::MAX) - 600;
    let answered = LAST
        .lock()
        .ok()
        .and_then(|last| last.clone())
        .unwrap_or_default();
    let store = crate::registries::Store::load(&settings.data);
    let host = crate::registries::read_host_files(&settings.registry_auth);
    let logins = crate::registries::all_credentials(&store, &host);
    let seen = drops();
    let found = check(
        due(local_tags(docker).await, &answered, now, gap),
        &logins,
        &settings.registry_hosts,
    )
    .await;
    keep_answers(found, now, seen);
}

/// Runs for as long as Ghostship does: once a day (first 15 minutes after
/// start), on a machine that allows `update`, while paired.
pub async fn keep_checking(settings: crate::config::Settings) {
    let mut every = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(FIRST_SECONDS),
        Duration::from_secs(EVERY_SECONDS),
    );
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let allowed = crate::config::Paired::load(&settings.state_file())
            .map(|paired| paired.allowed(&settings))
            .unwrap_or_default();
        if !allowed.iter().any(|word| word == "update") {
            continue;
        }
        let Ok(docker) = crate::containers::connect(&settings.socket) else {
            continue;
        };
        crate::update_check::check_and_keep(&docker, &settings).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn places() {
        let p = |r: &str| place(r).map(|(h, path, t)| format!("{h} {path} {t}"));
        assert_eq!(
            p("jellyfin/jellyfin:10.11").as_deref(),
            Some("registry-1.docker.io jellyfin/jellyfin 10.11")
        );
        assert_eq!(
            p("busybox").as_deref(),
            Some("registry-1.docker.io library/busybox latest")
        );
        assert_eq!(
            p("docker.io/library/caddy:2").as_deref(),
            Some("registry-1.docker.io library/caddy 2")
        );
        assert_eq!(
            p("ghcr.io/home/app:1.2").as_deref(),
            Some("ghcr.io home/app 1.2")
        );
        assert_eq!(
            p("registry.example.com:5000/x/y:z").as_deref(),
            Some("registry.example.com:5000 x/y z")
        );
        assert_eq!(p("localhost:5000/x:1"), None);
        assert_eq!(p("x@sha256:abc"), None);
    }

    #[test]
    fn only_public_addresses() {
        for no in [
            "192.168.104.1",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.104.1",
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "2002:7f00:1::1",
            "2001::1",
            "2001:db8::1",
            "198.18.0.1",
            "192.0.0.8",
        ] {
            assert!(!public(no.parse().unwrap()), "{no}");
        }
        for yes in ["1.1.1.1", "2606:4700::1111"] {
            assert!(public(yes.parse().unwrap()), "{yes}");
        }
    }

    #[test]
    fn challenges_and_where_tokens_may_come_from() {
        let (realm, query) = challenge(r#"Bearer realm="https://auth.docker.io/token",service="registry.docker.io",scope="repository:library/busybox:pull""#).unwrap();
        assert_eq!(realm, "https://auth.docker.io/token");
        assert_eq!(query.len(), 2);
        assert!(challenge("Basic realm=\"x\"").is_none());
        assert_eq!(
            realm_ok("https://auth.docker.io/token", "registry-1.docker.io"),
            Some(("auth.docker.io".into(), "/token".into()))
        );
        assert!(realm_ok("https://ghcr.io/token", "ghcr.io").is_some());
        assert!(realm_ok("https://quay.io/v2/auth", "quay.io").is_some());
        assert!(realm_ok("https://auth.example.com/t", "registry.example.com").is_some());
        // Elsewhere, or not HTTPS: refused.
        assert!(realm_ok("http://auth.docker.io/token", "registry-1.docker.io").is_none());
        assert!(realm_ok("https://evil.test/token", "ghcr.io").is_none());
        assert!(realm_ok("https://192.168.104.1/token", "registry.example.com").is_none());
        assert!(realm_ok("https://io/token", "ghcr.io").is_none());
    }

    #[test]
    fn credentials_only_go_to_the_registrys_own_token_service() {
        assert_eq!(
            realm_ok_with_login("https://auth.docker.io/token", "evil.example"),
            None
        );
        assert_eq!(
            realm_ok_with_login("https://auth.ghcr.io/token", "ghcr.io"),
            None
        );
        assert!(realm_ok_with_login("https://auth.docker.io/token", "docker.io").is_some());
        assert!(
            realm_ok_with_login("https://auth.docker.io/token", "registry-1.docker.io").is_some()
        );
        assert!(realm_ok_with_login("https://ghcr.io/token", "ghcr.io").is_some());
        assert!(
            realm_ok_with_login(
                "https://token.registry.example.com/t",
                "registry.example.com"
            )
            .is_some()
        );
        // The anonymous rule's extra services are not for logins.
        assert_eq!(
            realm_ok_with_login("https://ghcr.io/token", "registry.example.com"),
            None
        );
        assert_eq!(
            realm_ok_with_login("http://registry.example.com/t", "registry.example.com"),
            None
        );
    }

    #[test]
    fn unknown_is_retried_next_check() {
        let tags = vec![
            ("nginx:1".to_string(), vec!["sha256:a".to_string()]),
            ("caddy:2".to_string(), vec![]),
        ];
        // A registry error for nginx:1 kept nothing; caddy:2 was answered a
        // minute ago.
        let answered = HashMap::from([(
            "caddy:2".to_string(),
            Answered {
                newer: false,
                newest: "a".to_string(),
                at: 1_000,
            },
        )]);
        let asked: Vec<String> = due(tags.clone(), &answered, 1_060, 600)
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        assert_eq!(asked, ["nginx:1"]);
        // Past the gap, both are asked.
        assert_eq!(due(tags, &answered, 2_000, 600).len(), 2);
    }

    fn tagged(tags: &[&str]) -> Vec<(String, Vec<String>)> {
        tags.iter()
            .map(|tag| (tag.to_string(), vec!["sha256:a".to_string()]))
            .collect()
    }

    #[test]
    fn tags_containers_run_come_first() {
        let tags = tagged(&[
            "docker.io/library/unused:1",
            "docker.io/library/nginx:latest",
            "example.com/spare:2",
            "ghcr.io/home/app:1",
        ]);
        // As containers name their images.
        let used = ["ghcr.io/home/app:1".to_string(), "nginx".to_string()];
        let (ordered, left_out) = in_order(tags, &used);
        let names: Vec<&str> = ordered.iter().map(|(tag, _)| tag.as_str()).collect();
        assert_eq!(
            names,
            [
                "docker.io/library/nginx:latest",
                "ghcr.io/home/app:1",
                "docker.io/library/unused:1",
                "example.com/spare:2",
            ]
        );
        assert_eq!(left_out, 0);
    }

    #[test]
    fn past_the_limit_the_unused_are_left_out() {
        let mut names: Vec<String> = (0..MAX_TAGS + 7).map(|n| format!("app{n}:1")).collect();
        names.push("used:1".to_string());
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (ordered, left_out) = in_order(tagged(&names), &["used:1".to_string()]);
        assert_eq!(ordered.len(), MAX_TAGS);
        assert_eq!(ordered[0].0, "used:1");
        assert_eq!(left_out, 8);
    }

    /// The tags asked about, when the registry `dead.example.com` is silent
    /// every time `silent` says so.
    async fn asked_of(tags: &[String], silent: impl Fn(&str) -> bool) -> Vec<String> {
        let asked = Mutex::new(Vec::new());
        let names: Vec<&str> = tags.iter().map(String::as_str).collect();
        in_turn(tagged(&names), |tag| {
            asked.lock().unwrap().push(tag.clone());
            let silent = tag.starts_with("dead.") && silent(&tag);
            async move { (Err("the registry answered 404".to_string()), silent) }
        })
        .await;
        asked.into_inner().unwrap()
    }

    #[tokio::test]
    async fn a_silent_registry_is_left_and_the_others_are_asked() {
        let tags: Vec<String> = (0..8)
            .flat_map(|n| {
                [
                    format!("dead.example.com/a{n}:1"),
                    format!("ok.example.com/b{n}:1"),
                ]
            })
            .collect();
        let asked = asked_of(&tags, |_| true).await;
        let of = |registry: &str| asked.iter().filter(|tag| tag.starts_with(registry)).count();
        // Two at a time of each, until three in a row were seen.
        assert_eq!((of("dead."), of("ok.")), (4, 8));
        // A "no" about one tag is an answer: nothing is left out.
        assert_eq!(asked_of(&tags, |_| false).await.len(), 16);
        // Silences that an answer breaks up don't count as in a row.
        let third = |tag: &str| !["a2:", "a5:"].iter().any(|one| tag.contains(one));
        assert_eq!(asked_of(&tags, third).await.len(), 16);
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(encode("repository:a/b:pull"), "repository%3Aa%2Fb%3Apull");
    }

    #[test]
    fn what_a_newer_image_says_about_itself() {
        let digest = ["sha256:", &"a".repeat(64)].concat();
        let list = serde_json::json!({ "manifests": [
            { "digest": "sha256:no", "platform": { "os": "linux", "architecture": "amd64" } },
        ] });
        assert_eq!(for_platform(&list, "amd64"), None, "a digest written oddly");
        let list = serde_json::json!({ "manifests": [
            { "digest": digest, "platform": { "os": "windows", "architecture": "amd64" } },
            { "digest": digest, "platform": { "os": "linux", "architecture": "amd64" } },
        ] });
        assert_eq!(for_platform(&list, "amd64"), Some(digest));
        assert_eq!(for_platform(&list, "s390x"), None);

        assert_eq!(
            day("2026-12-03T10:11:12.5Z"),
            Some("2026-12-03".to_string())
        );
        assert_eq!(day("yesterday!!"), None);

        let labels = |key: &str| match key {
            "org.opencontainers.image.version" => Some("2.19.0".to_string()),
            "org.opencontainers.image.source" => Some("git@example.com:a/b".to_string()),
            _ => None,
        };
        // A project page is only kept when it is an https address.
        assert_eq!(from_labels(&labels), (Some("2.19.0".to_string()), None));
    }

    #[test]
    fn an_updated_image_is_asked_again_and_an_older_check_cannot_undo_that() {
        let tag = "registry.example.com/forgotten:1";
        let answer = || HashMap::from([(tag.to_string(), (true, "sha256:ab".to_string()))]);
        let before = drops();
        keep_answers(answer(), 100, before);
        assert_eq!(newer(tag), Some(true));
        assert!(waits(tag));
        forget(tag);
        assert_eq!(newer(tag), None);
        assert!(!waits(tag));
        assert!(drops() > before);
        // A check that began before the update ends after it.
        keep_answers(answer(), 150, before);
        assert_eq!(newer(tag), None);
        keep_answers(answer(), 150, drops());
        assert_eq!(newer(tag), Some(true));
    }

    #[test]
    fn a_full_docker_hub_name_finds_the_answer_for_the_short_tag() {
        // Docker lists the tag without the prefix; a container keeps the
        // name it was made from.
        let found = (true, "sha256:abc123".to_string());
        let found = HashMap::from([("fullname:alpine".to_string(), found)]);
        keep_answers(found, 100, drops());
        for written in [
            "fullname:alpine",
            "library/fullname:alpine",
            "docker.io/library/fullname:alpine",
            "index.docker.io/library/fullname:alpine",
        ] {
            assert_eq!(answer(written), Some(true), "{written}");
            assert_eq!(newest(written).as_deref(), Some("abc123"), "{written}");
        }
        assert_eq!(answer("example.com/library/fullname:alpine"), None);
        forget("docker.io/library/fullname:alpine");
        assert_eq!(answer("fullname:alpine"), None);
    }

    #[test]
    fn only_a_home_registrys_redirect_may_stay_at_home() {
        let named = ["registry.home.example".to_string()];
        assert_eq!(named_for("registry.home.example:5000", &named), named);
        assert!(named_for("registry-1.docker.io", &named).is_empty());
    }
}
