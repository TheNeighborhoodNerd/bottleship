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

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Duration;

use bollard::Docker;
use bollard::query_parameters::ListImagesOptionsBuilder;

/// Checked this often, at most this many tags, this many at once.
const EVERY_SECONDS: u64 = 24 * 60 * 60;
const FIRST_SECONDS: u64 = 15 * 60;
const MAX_TAGS: usize = 50;
const AT_ONCE: usize = 4;
const REQUEST_SECONDS: u64 = 10;
/// The most of an answer read (a token).
const MAX_BODY: usize = 64 * 1024;
/// Token services besides the registry's own domain.
const TOKEN_SERVICES: [&str; 2] = ["auth.docker.io", "ghcr.io"];

/// The answers so far: tag → (newer image available, when answered). A
/// registry error is never kept, so the next check asks again (C2; Portainer
/// keeps answers a day but errors only minutes).
static LAST: Mutex<Option<HashMap<String, (bool, i64)>>> = Mutex::new(None);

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
            body,
        })
    };
    tokio::time::timeout(Duration::from_secs(REQUEST_SECONDS), work)
        .await
        .map_err(|_| "no answer in time".to_string())?
}

const MANIFESTS: &str = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";

/// The digest a tag points to now, or why not.
pub async fn remote_digest(
    reference: &str,
    login: Option<&(String, String)>,
    named: &[String],
) -> Result<String, String> {
    let (host, path, tag) = place(reference).ok_or("not an image a registry can be asked about")?;
    let manifest = format!("/v2/{path}/manifests/{tag}");
    let accept = ("Accept", MANIFESTS.to_string());
    let first = https(
        &host,
        "HEAD",
        &manifest,
        std::slice::from_ref(&accept),
        named,
    )
    .await?;
    let said = first.authenticate.clone().unwrap_or_default();
    let answer =
        if first.status == 401 && said.trim_start().to_ascii_lowercase().starts_with("basic") {
            let login = login.ok_or("the registry wants a login")?;
            https(
                &host,
                "HEAD",
                &manifest,
                &[accept, ("Authorization", basic(login))],
                named,
            )
            .await?
        } else if first.status == 401 {
            let (realm, query) = challenge(&said).ok_or("the registry wants a login")?;
            // With a login, only the registry's own token service is asked.
            let (token_host, token_path) = match login {
                Some(_) => realm_ok_with_login(&realm, &host),
                None => realm_ok(&realm, &host),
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
            let token = https(&token_host, "GET", &token_path, &token_headers, named).await?;
            let json: serde_json::Value =
                serde_json::from_slice(&token.body).map_err(|_| "no token")?;
            let token = json
                .get("token")
                .or_else(|| json.get("access_token"))
                .and_then(|t| t.as_str())
                .filter(|t| t.len() < 8192)
                .ok_or("no token (the image may be private)")?;
            https(
                &host,
                "HEAD",
                &manifest,
                &[accept, ("Authorization", format!("Bearer {token}"))],
                named,
            )
            .await?
        } else {
            first
        };
    if answer.status != 200 {
        return Err(format!("the registry answered {}", answer.status));
    }
    answer
        .digest
        .filter(|d| {
            d.starts_with("sha256:")
                && d.len() == 71
                && d[7..].chars().all(|c| c.is_ascii_hexdigit())
        })
        .ok_or_else(|| "no digest in the answer".to_string())
}

/// Each tag in use with the digests its local image has for its repository.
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
            if out.len() >= MAX_TAGS {
                return out;
            }
        }
    }
    out
}

/// Asks every registry, a few at once: tag → newer available.
pub async fn check(
    tags: Vec<(String, Vec<String>)>,
    logins: &HashMap<String, (String, String)>,
    named: &[String],
) -> HashMap<String, bool> {
    let mut out = HashMap::new();
    for chunk in tags.chunks(AT_ONCE) {
        let asked = futures_util::future::join_all(chunk.iter().map(|(tag, local)| async move {
            let login = place(tag)
                .and_then(|(host, _, _)| ghostship_proto::registries::normal_registry(&host))
                .and_then(|registry| logins.get(&registry));
            (
                tag.clone(),
                local.clone(),
                remote_digest(tag, login, named).await,
            )
        }))
        .await;
        for (tag, local, remote) in asked {
            // An image built here has no digest: not known.
            if let (Ok(remote), false) = (remote, local.is_empty()) {
                out.insert(tag, !local.contains(&remote));
            }
        }
    }
    out
}

/// Whether a tag has a newer image, from the last check (`None`: not known).
pub fn newer(tag: &str) -> Option<bool> {
    LAST.lock()
        .ok()?
        .as_ref()?
        .get(tag)
        .map(|(newer, _)| *newer)
}

/// The tags to ask now: never answered, or answered more than `gap`
/// seconds ago.
pub fn due(
    tags: Vec<(String, Vec<String>)>,
    answered: &HashMap<String, (bool, i64)>,
    now: i64,
    gap: i64,
) -> Vec<(String, Vec<String>)> {
    tags.into_iter()
        .filter(|(tag, _)| {
            answered
                .get(tag)
                .is_none_or(|(_, at)| now.saturating_sub(*at) >= gap || *at > now)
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
    let found = check(
        due(local_tags(docker).await, &answered, now, gap),
        &logins,
        &settings.registry_hosts,
    )
    .await;
    if let Ok(mut last) = LAST.lock() {
        let kept = last.get_or_insert_with(HashMap::new);
        for (tag, newer) in found {
            kept.insert(tag, (newer, now));
        }
    }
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
        let answered = HashMap::from([("caddy:2".to_string(), (false, 1_000))]);
        let asked: Vec<String> = due(tags.clone(), &answered, 1_060, 600)
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        assert_eq!(asked, ["nginx:1"]);
        // Past the gap, both are asked.
        assert_eq!(due(tags, &answered, 2_000, 600).len(), 2);
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(encode("repository:a/b:pull"), "repository%3Aa%2Fb%3Apull");
    }
}
