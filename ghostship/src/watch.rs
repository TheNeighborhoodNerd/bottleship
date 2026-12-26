//! The watcher (step 44f, `f121`): one machine, chosen by the admin and
//! allowed by the machine (`watch` in `GHOSTSHIP_ALLOW`), tells the owner
//! when Bottleship itself stops answering (Bottleship can't send that alert
//! while it is down). Bottleship gives the words and the notification
//! services the owner ticked; Ghostship builds each request itself (fixed
//! paths and headers, checked addresses), so it sends nothing else: once
//! when Bottleship has been unreachable for five minutes (no session, and
//! its address doesn't answer either), and once when it answers again.
//!
//! The copy lives in `/data/watch.json`, owner-only. It goes when Bottleship
//! says to stop, the machine no longer allows `watch`, is unpaired or paired
//! again, or after a week without reaching Bottleship (a machine removed
//! while offline is never told).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ghostship_proto::{MAX_WATCH_PLACES, WatchRequest, WatchTo, WatchWords};
use serde::{Deserialize, Serialize};

/// Unreachable this long before the alert.
const DOWN_SECONDS: i64 = 5 * 60;
/// How often the watcher looks.
const LOOK_SECONDS: u64 = 30;
/// Each request's limit, all of it.
const REQUEST_SECONDS: u64 = 10;
/// Without reaching Bottleship this long, the copy goes.
const FORGET_SECONDS: i64 = 7 * 24 * 60 * 60;
/// How often "reached" is written down.
const REACHED_EVERY: i64 = 60 * 60;
/// The largest file kept.
const MAX_FILE: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Watching {
    down: WatchWords,
    back: WatchWords,
    to: Vec<WatchTo>,
    /// The "not answering" alert went out for this outage.
    told: bool,
    /// When Bottleship was last reached (to the hour).
    reached_at: i64,
}

/// One change at a time: the link and the watcher loop both write.
static FILE_LOCK: Mutex<()> = Mutex::new(());

fn path(data: &Path) -> PathBuf {
    data.join("watch.json")
}

fn load(data: &Path) -> Option<Watching> {
    let path = path(data);
    let size = std::fs::metadata(&path).ok()?.len();
    if size > MAX_FILE {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Written to a new owner-only file, then moved into place (as the pairing
/// keys are).
fn save(data: &Path, watching: &Watching) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = path(data);
    let part = path.with_extension("json.part");
    let saved = (|| {
        match std::fs::remove_file(&part) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        file.write_all(&serde_json::to_vec(watching).map_err(std::io::Error::other)?)?;
        file.sync_all()?;
        std::fs::rename(&part, &path)
    })();
    if let Err(error) = saved {
        let _ = std::fs::remove_file(&part);
        eprintln!("The watcher's alerts couldn't be kept: {error}");
    }
}

fn locked() -> std::sync::MutexGuard<'static, ()> {
    FILE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Stops watching: the copy goes.
pub fn forget(data: &Path) {
    let _guard = locked();
    let _ = std::fs::remove_file(path(data));
    crate::self_update::drop_copy(data, "watch.json");
}

/// Changes the kept copy only if it is still there (never brings back one
/// that was removed meanwhile).
fn change(data: &Path, how: impl FnOnce(&mut Watching)) {
    let _guard = locked();
    if let Some(mut watching) = load(data) {
        how(&mut watching);
        save(data, &watching);
    }
}

fn unbracketed(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']')
}

fn place_ok(to: &WatchTo) -> bool {
    ghostship_proto::watch_place_ok(to)
}

#[cfg(test)]
fn address_ok(base: &str) -> bool {
    ghostship_proto::watch_address_ok(base)
}

fn words_ok(words: &WatchWords) -> bool {
    let shown = |text: &str, longest: usize, lines: bool| {
        text.chars().count() <= longest
            && text
                .chars()
                .all(|c| !c.is_control() || (lines && c == '\n'))
    };
    !words.title.is_empty() && shown(&words.title, 120, false) && shown(&words.message, 1000, true)
}

fn request_ok(request: &WatchRequest) -> bool {
    request.to.len() <= MAX_WATCH_PLACES
        && request.to.iter().all(place_ok)
        && words_ok(&request.down)
        && words_ok(&request.back)
}

/// Bottleship's new copy for the watcher: kept (checked first, and only if
/// this machine allows `watch`), or forgotten if Bottleship says to stop. A
/// refused copy also removes the old one. Why not, if refused.
pub fn set(data: &Path, allowed: &[String], request: &WatchRequest) -> Result<(), String> {
    if request.to.is_empty() {
        forget(data);
        return Ok(());
    }
    if !allowed.iter().any(|word| word == "watch") {
        forget(data);
        return Err("this machine doesn't allow \"watch\"".to_string());
    }
    if !request_ok(request) {
        forget(data);
        return Err("the watcher's alerts weren't safe to keep".to_string());
    }
    let _guard = locked();
    let told = load(data).is_some_and(|watching| watching.told);
    save(
        data,
        &Watching {
            down: request.down.clone(),
            back: request.back.clone(),
            to: request.to.clone(),
            told,
            reached_at: crate::link::now(),
        },
    );
    Ok(())
}

/// One prepared request: the service's address, path, headers and body.
struct Outgoing {
    base: String,
    path: String,
    headers: Vec<(&'static str, String)>,
    body: String,
}

/// The request for one service, built here (as Bottleship builds its own).
fn outgoing(to: &WatchTo, words: &WatchWords) -> Outgoing {
    match to {
        WatchTo::Ntfy { base, topic, token } => {
            let mut headers = vec![
                // Header values are ASCII: anything else becomes "?".
                (
                    "Title",
                    words
                        .title
                        .chars()
                        .map(|c| if c.is_ascii() { c } else { '?' })
                        .collect(),
                ),
                ("Tags", "bottleship".to_string()),
                ("Content-Type", "text/plain; charset=utf-8".to_string()),
            ];
            if let Some(token) = token {
                headers.push(("Authorization", ["Bearer ", token].concat()));
            }
            Outgoing {
                base: base.clone(),
                path: ["/", topic].concat(),
                headers,
                body: words.message.clone(),
            }
        }
        WatchTo::Gotify { base, token } => Outgoing {
            base: base.clone(),
            path: "/message".to_string(),
            headers: vec![
                ("X-Gotify-Key", token.clone()),
                ("Content-Type", "application/json".to_string()),
            ],
            body:
                serde_json::json!({"title": words.title, "message": words.message, "priority": 5})
                    .to_string(),
        },
        WatchTo::Discord { id, token } => Outgoing {
            base: "https://discord.com".to_string(),
            path: ["/api/webhooks/", id, "/", token].concat(),
            headers: vec![("Content-Type", "application/json".to_string())],
            body: {
                let content = ["**", words.title.as_str(), "**\n", words.message.as_str()].concat();
                serde_json::json!({ "content": content, "allowed_mentions": { "parse": [] } })
                    .to_string()
            },
        },
    }
}

/// The TLS set-up, made once: the system's certificate authorities.
pub(crate) fn tls() -> Arc<rustls::ClientConfig> {
    static TLS: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    if let Some(made) = TLS.get() {
        return made.clone();
    }
    let mut roots = rustls::RootCertStore::empty();
    for certificate in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(certificate);
    }
    let found = !roots.is_empty();
    let made = Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    // None found: tried again next time rather than kept.
    if found {
        let _ = TLS.set(made.clone());
    }
    made
}

/// One request (`GET` without a body, else `POST`): its status, or why not.
/// The whole exchange is limited in time; the answer's body isn't read.
async fn request(
    base: &str,
    path: &str,
    headers: &[(&'static str, String)],
    body: Option<&str>,
) -> Result<u16, String> {
    use http_body_util::Full;
    use hyper::body::Bytes;
    // Checked again here, as sent: plain http only to a home address, and
    // nothing but a host and port (#217).
    if !ghostship_proto::watch_address_ok(base) {
        return Err("an address the watcher doesn't send to".to_string());
    }
    let uri: hyper::Uri = base.parse().map_err(|_| "a bad address".to_string())?;
    if uri.authority().is_some_and(|a| a.as_str().contains('@'))
        || uri.query().is_some()
        || !matches!(uri.path(), "" | "/")
    {
        return Err("an address the watcher doesn't send to".to_string());
    }
    let bracketed = uri.host().ok_or("no host")?;
    let host = unbracketed(bracketed).to_string();
    let https = uri.scheme_str() == Some("https");
    let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
    // From the checked host and port, never the text as typed.
    let authority = match uri.port_u16() {
        Some(port) => format!("{bracketed}:{port}"),
        None => bracketed.to_string(),
    };
    let work = async {
        let tcp = tokio::net::TcpStream::connect((host.as_str(), port))
            .await
            .map_err(|e| format!("can't connect: {e}"))?;
        let mut builder = hyper::Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(path)
            .header("Host", authority.as_str())
            .header("User-Agent", "Ghostship");
        for (name, value) in headers {
            builder = builder.header(*name, value.as_str());
        }
        let request = builder
            .body(Full::new(Bytes::from(body.unwrap_or_default().to_string())))
            .map_err(|e| e.to_string())?;
        if https {
            let name = rustls::pki_types::ServerName::try_from(host.clone())
                .map_err(|_| "a bad host name".to_string())?;
            let tls = tokio_rustls::TlsConnector::from(tls())
                .connect(name, tcp)
                .await
                .map_err(|e| format!("TLS: {e}"))?;
            send_on(hyper_util::rt::TokioIo::new(tls), request).await
        } else {
            send_on(hyper_util::rt::TokioIo::new(tcp), request).await
        }
    };
    tokio::time::timeout(Duration::from_secs(REQUEST_SECONDS), work)
        .await
        .map_err(|_| "no answer in time".to_string())?
}

/// A `GET` of an address the machine's owner listed for a network check:
/// the status, or why not. Redirects aren't followed and the body isn't read.
/// Unlike [`request`] any host is allowed, because only the host's own
/// `GHOSTSHIP_CHECKS` can name one.
pub(crate) async fn status_of(address: &str) -> Result<u16, String> {
    use http_body_util::Full;
    use hyper::body::Bytes;
    let uri: hyper::Uri = address.parse().map_err(|_| "a bad address".to_string())?;
    let bracketed = uri.host().ok_or("no host")?;
    let host = unbracketed(bracketed).to_string();
    let https = uri.scheme_str() == Some("https");
    let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
    let target = uri
        .path_and_query()
        .map_or("/", hyper::http::uri::PathAndQuery::as_str)
        .to_string();
    let authority = match uri.port_u16() {
        Some(port) => format!("{bracketed}:{port}"),
        None => bracketed.to_string(),
    };
    let tcp = tokio::net::TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| format!("can't connect: {e}"))?;
    let request = hyper::Request::builder()
        .method("GET")
        .uri(target)
        .header("Host", authority.as_str())
        .header("User-Agent", "Ghostship")
        .body(Full::new(Bytes::new()))
        .map_err(|e| e.to_string())?;
    if https {
        let name = rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|_| "a bad host name".to_string())?;
        let tls = tokio_rustls::TlsConnector::from(tls())
            .connect(name, tcp)
            .await
            .map_err(|e| format!("TLS: {e}"))?;
        send_on(hyper_util::rt::TokioIo::new(tls), request).await
    } else {
        send_on(hyper_util::rt::TokioIo::new(tcp), request).await
    }
}

/// Sends on one connection and drops it once the answer's head is in.
async fn send_on<T>(
    io: T,
    request: hyper::Request<http_body_util::Full<hyper::body::Bytes>>,
) -> Result<u16, String>
where
    T: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| e.to_string())?;
    // Stopped however this ends (also when the time limit drops it).
    struct Abort(tokio::task::JoinHandle<Result<(), hyper::Error>>);
    impl Drop for Abort {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _driving = Abort(tokio::spawn(connection));
    let answer = sender.send_request(request).await;
    Ok(answer.map_err(|e| e.to_string())?.status().as_u16())
}

/// Whether Bottleship's address answers at all (anything but a gateway
/// error: Caddy's "ship is down" page is a 503).
async fn bottleship_answers(address: &str) -> bool {
    let Ok(uri) = address.parse::<hyper::Uri>() else {
        return false;
    };
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return false;
    };
    let base = [scheme, "://", authority.as_str()].concat();
    matches!(request(&base, "/", &[], None).await, Ok(status) if !(502..=504).contains(&status))
}

/// Sends the words to every place. Whether at least one took it.
async fn send_all(to: &[WatchTo], words: &WatchWords) -> bool {
    let mut any = false;
    for place in to.iter().take(MAX_WATCH_PLACES) {
        if !place_ok(place) {
            continue;
        }
        let out = outgoing(place, words);
        let shown = match place {
            WatchTo::Discord { .. } => "Discord",
            WatchTo::Ntfy { base, .. } | WatchTo::Gotify { base, .. } => base.as_str(),
        };
        match request(&out.base, &out.path, &out.headers, Some(&out.body)).await {
            Ok(status) if (200..300).contains(&status) => any = true,
            Ok(status) => eprintln!("The watcher's alert to {shown} was refused ({status})."),
            Err(why) => eprintln!("The watcher's alert to {shown} didn't go: {why}"),
        }
    }
    any
}

/// Watches Bottleship for as long as Ghostship runs (doing nothing unless
/// this machine keeps a copy).
pub async fn watch(settings: crate::config::Settings) {
    let mut every = tokio::time::interval(Duration::from_secs(LOOK_SECONDS));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut away_since: Option<i64> = None;
    loop {
        every.tick().await;
        let Some(watching) = load(&settings.data) else {
            away_since = None;
            continue;
        };
        let Some(paired) = crate::config::Paired::load(&settings.state_file()) else {
            forget(&settings.data);
            continue;
        };
        if !paired.allowed(&settings).iter().any(|word| word == "watch") {
            forget(&settings.data);
            eprintln!("This machine no longer allows \"watch\": it stopped watching Bottleship.");
            continue;
        }
        let now = crate::link::now();
        if crate::away::reached(now) {
            away_since = None;
            if watching.told {
                send_all(&watching.to, &watching.back).await;
                change(&settings.data, |kept| kept.told = false);
                eprintln!("Bottleship answers again: the watcher said so.");
            }
            if now - watching.reached_at >= REACHED_EVERY {
                change(&settings.data, |kept| kept.reached_at = now);
            }
            continue;
        }
        if now - watching.reached_at > FORGET_SECONDS {
            forget(&settings.data);
            eprintln!("Bottleship hasn't been reached for a week: the watcher's copy was removed.");
            continue;
        }
        let since = *away_since.get_or_insert(now);
        if watching.told || now - since < DOWN_SECONDS {
            continue;
        }
        if bottleship_answers(&paired.bottleship).await {
            continue;
        }
        // Not marked told if nothing went (the internet may be down too):
        // tried again at the next look.
        if send_all(&watching.to, &watching.down).await {
            change(&settings.data, |kept| kept.told = true);
            eprintln!(
                "Bottleship hasn't answered for {DOWN_SECONDS} seconds: the watcher told the owner."
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn words() -> WatchWords {
        WatchWords {
            title: "Bottleship isn't answering".into(),
            message: "dev-box can't reach it.".into(),
        }
    }

    fn ntfy(base: &str) -> WatchTo {
        WatchTo::Ntfy {
            base: base.into(),
            topic: "alerts".into(),
            token: Some("tk_abc".into()),
        }
    }

    fn request(to: Vec<WatchTo>) -> WatchRequest {
        WatchRequest {
            at: 1,
            down: words(),
            back: words(),
            to,
        }
    }

    #[test]
    fn only_safe_places_are_kept() {
        assert!(address_ok("https://ntfy.sh"));
        assert!(address_ok("http://192.168.1.5:8080"));
        assert!(address_ok("http://ntfy.lan"));
        assert!(address_ok("http://nas"));
        assert!(!address_ok("http://ntfy.sh"), "plain HTTP only at home");
        assert!(!address_ok("http://134744072"), "an address in disguise");
        assert!(!address_ok("http://0x08080808"));
        assert!(!address_ok("https://ntfy.sh/x?y=1"));
        assert!(!address_ok("ftp://x"));
        assert!(place_ok(&ntfy("https://ntfy.sh")));
        let bad = WatchTo::Ntfy {
            base: "https://ntfy.sh".into(),
            topic: "a/../b".into(),
            token: None,
        };
        assert!(!place_ok(&bad), "a topic is one plain word");
        let bad = WatchTo::Gotify {
            base: "https://g.example".into(),
            token: "a\r\nInjected: yes".into(),
        };
        assert!(!place_ok(&bad), "no line breaks");
        let bad = WatchTo::Discord {
            id: "../x".into(),
            token: "t".into(),
        };
        assert!(!place_ok(&bad));
        let mut two_lines = words();
        two_lines.title = "a\nb".into();
        assert!(!words_ok(&two_lines), "a title is one line");
    }

    #[test]
    fn requests_have_fixed_paths_and_headers() {
        let out = outgoing(&ntfy("https://ntfy.sh"), &words());
        assert_eq!(out.path, "/alerts");
        assert!(
            out.headers
                .iter()
                .any(|(n, v)| *n == "Authorization" && v == "Bearer tk_abc")
        );
        let out = outgoing(
            &WatchTo::Discord {
                id: "123".into(),
                token: "tok".into(),
            },
            &words(),
        );
        assert_eq!(out.base, "https://discord.com");
        assert_eq!(out.path, "/api/webhooks/123/tok");
        assert!(out.body.contains("\"allowed_mentions\":{\"parse\":[]}"));
    }

    #[test]
    fn a_copy_is_kept_only_when_allowed_and_safe() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!("ghostship-watch-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let watch = vec!["watch".to_string()];
        assert!(set(&data, &[], &request(vec![ntfy("https://ntfy.sh")])).is_err());
        assert!(load(&data).is_none(), "not allowed: nothing kept");
        set(&data, &watch, &request(vec![ntfy("https://ntfy.sh")])).unwrap();
        assert!(load(&data).is_some());
        let mode = std::fs::metadata(path(&data)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "owner-only");
        assert!(set(&data, &watch, &request(vec![ntfy("http://ntfy.sh")])).is_err());
        assert!(
            load(&data).is_none(),
            "a refused copy removes the old one too"
        );
        set(&data, &watch, &request(vec![ntfy("https://ntfy.sh")])).unwrap();
        set(&data, &watch, &request(vec![])).unwrap();
        assert!(load(&data).is_none(), "no places: no longer watching");
        change(&data, |kept| kept.told = true);
        assert!(
            load(&data).is_none(),
            "a change never brings a removed copy back"
        );
        std::fs::remove_dir_all(&data).unwrap();
    }
}
