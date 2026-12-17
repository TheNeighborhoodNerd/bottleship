//! Talking to Caddy's admin API, to ask it to reload.
//!
//! Caddy listens for these requests on `localhost:2019` unless told
//! otherwise, or on a socket file (`admin unix//run/caddy/admin.sock` in the
//! Caddyfile's global options), which is how a Bottleship container reaches a Caddy
//! in another container. Only two requests are ever sent:
//!
//! - `GET /config/`: is Caddy there?
//! - `POST /load` with the Caddyfile: reload. Caddy checks the whole new
//!   configuration first and keeps running the old one if anything is wrong.
//!
//! One request per connection, over `hyper`'s HTTP/1.1 client (see
//! [`crate::fetch::exchange`]; a hand-written one was replaced after the
//! first professional review, issue #9).

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{CONNECTION, CONTENT_TYPE, HOST};
use tokio::net::{TcpStream, UnixStream};

use crate::fetch::exchange;

/// The longest Bottleship waits for Caddy. A reload that gets certificates can take
/// a while, but Caddy answers `/load` before fetching them.
const WAIT: Duration = Duration::from_secs(30);
/// How long the Caddy page waits to see if Caddy is there, so the page
/// itself never hangs on a Caddy that doesn't answer.
const PING_WAIT: Duration = Duration::from_secs(5);
/// The most of Caddy's answer Bottleship reads. Its error answers are short JSON;
/// a longer answer (the whole adapted configuration, from `/adapt`) is
/// only judged by its status.
const MAX_ANSWER_BYTES: usize = 256 * 1024;

/// Where Caddy's admin API is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminAddress {
    /// `http://host:port`, written to `BOTTLESHIP_CADDY_ADMIN` without a path.
    Tcp { host: String, port: u16 },
    /// `unix:/path/to/admin.sock`.
    Unix(PathBuf),
}

impl AdminAddress {
    /// Reads `http://localhost:2019` or `unix:/run/caddy/admin.sock`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(path) = text
            .strip_prefix("unix:")
            .or_else(|| text.strip_prefix("unix"))
        {
            let path = path.trim_start_matches('/');
            return (!path.is_empty()).then(|| Self::Unix(PathBuf::from(format!("/{path}"))));
        }
        let authority = text.strip_prefix("http://")?.trim_end_matches('/');
        if authority.is_empty() || authority.contains(['/', '?', '#', '@']) {
            return None;
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if !host.ends_with(':') => (host, port.parse().ok()?),
            _ => (authority, 2019),
        };
        let host_ok = !host.is_empty()
            && host.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'[' | b']' | b':')
            });
        host_ok.then(|| Self::Tcp {
            host: host.to_string(),
            port,
        })
    }
}

impl fmt::Display for AdminAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tcp { host, port } => write!(f, "http://{host}:{port}"),
            Self::Unix(path) => write!(f, "unix:{}", path.display()),
        }
    }
}

/// Why Caddy couldn't be reached, as far as Bottleship can tell: each has its
/// own fix (#513).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// No socket file there.
    NoSocket,
    /// Something there, but Bottleship may not use it.
    NotAllowed,
    /// Nothing listens there.
    NothingThere,
    /// No answer in time.
    Slow,
    Other,
}

impl AdminError {
    fn unreachable(error: &std::io::Error) -> Self {
        use std::io::ErrorKind;
        Self::Unreachable {
            why: match error.kind() {
                ErrorKind::NotFound => Why::NoSocket,
                ErrorKind::PermissionDenied => Why::NotAllowed,
                ErrorKind::ConnectionRefused => Why::NothingThere,
                ErrorKind::TimedOut => Why::Slow,
                _ => Why::Other,
            },
            detail: error.to_string(),
        }
    }
}

/// Why talking to Caddy didn't work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminError {
    /// Nothing answered at that address (Caddy stopped, wrong address, or
    /// Bottleship's container can't see the socket).
    Unreachable { why: Why, detail: String },
    /// Caddy answered, and said no. Holds Caddy's own words.
    Refused(String),
}

impl fmt::Display for AdminError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { detail, .. } => write!(f, "Caddy could not be reached: {detail}"),
            Self::Refused(detail) => write!(f, "Caddy said no: {detail}"),
        }
    }
}

/// Is Caddy's admin API there?
pub async fn ping(address: &AdminAddress) -> Result<(), AdminError> {
    let (status, body) = send(address, "GET", "/config/", None, PING_WAIT).await?;
    if status == 200 {
        Ok(())
    } else {
        Err(AdminError::Refused(caddy_words(&body)))
    }
}

/// Asks Caddy to load this Caddyfile. Caddy checks it before switching, and
/// keeps the old configuration running if it refuses.
pub async fn load_caddyfile(address: &AdminAddress, caddyfile: &str) -> Result<(), AdminError> {
    let (status, body) = send(address, "POST", "/load", Some(caddyfile), WAIT).await?;
    if status == 200 {
        Ok(())
    } else {
        Err(AdminError::Refused(caddy_words(&body)))
    }
}

/// Asks Caddy to read this Caddyfile (with the files it imports) without
/// loading it: `POST /adapt`. Catches what would stop Caddy from starting
/// on its next restart (a typo, a clash), without touching what it runs. It
/// doesn't start plugins, so it works where a reload can't.
pub async fn check_caddyfile(address: &AdminAddress, caddyfile: &str) -> Result<(), AdminError> {
    let (status, body) = send(address, "POST", "/adapt", Some(caddyfile), WAIT).await?;
    if status == 200 {
        Ok(())
    } else {
        Err(AdminError::Refused(caddy_words(&body)))
    }
}

/// Caddy's error answers are `{"error":"..."}`. Pull the words out; anything
/// else is shown as it came, cut short.
fn caddy_words(body: &str) -> String {
    #[derive(serde::Deserialize)]
    struct CaddyError {
        error: String,
    }
    let words = serde_json::from_str::<CaddyError>(body)
        .map(|answer| answer.error.replace(['\n', '\t'], " "))
        .unwrap_or_else(|_| body.trim().to_string());
    words.chars().take(1000).collect()
}

/// What Caddy makes of this Caddyfile, as JSON, without loading it.
pub async fn adapt(
    address: &AdminAddress,
    caddyfile: &str,
) -> Result<serde_json::Value, AdminError> {
    let (status, body) = send_with_limit(
        address,
        "POST",
        "/adapt",
        Some(caddyfile),
        WAIT,
        MAX_CONFIG_BYTES,
    )
    .await?;
    let answer = serde_json::from_str::<serde_json::Value>(&body).ok();
    match answer.and_then(|mut answer| answer.get_mut("result").map(serde_json::Value::take)) {
        Some(result) if status == 200 => Ok(result),
        _ => Err(AdminError::Refused(caddy_words(&body))),
    }
}

/// The setup Caddy is running, as JSON (step 28's self-test checks Bottleship's
/// parts are still in it). Up to 8 MB: each app's block carries its own copy
/// of the "Back soon" page.
pub async fn running_config(address: &AdminAddress) -> Result<String, AdminError> {
    let (status, body) =
        send_with_limit(address, "GET", "/config/", None, WAIT, MAX_CONFIG_BYTES).await?;
    if status == 200 && !body.is_empty() {
        Ok(body)
    } else {
        Err(AdminError::Refused(caddy_words(&body)))
    }
}

const MAX_CONFIG_BYTES: usize = 8 * 1024 * 1024;

async fn send(
    address: &AdminAddress,
    method: &str,
    path: &str,
    caddyfile: Option<&str>,
    wait: Duration,
) -> Result<(u16, String), AdminError> {
    send_with_limit(address, method, path, caddyfile, wait, MAX_ANSWER_BYTES).await
}

async fn send_with_limit(
    address: &AdminAddress,
    method: &str,
    path: &str,
    caddyfile: Option<&str>,
    wait: Duration,
    max: usize,
) -> Result<(u16, String), AdminError> {
    let host = match address {
        AdminAddress::Tcp { host, port } => format!("{host}:{port}"),
        // Older Caddy (2.8) refuses any other name over its socket; newer ones
        // take any (both tried 2026-12-11).
        AdminAddress::Unix(_) => "127.0.0.1".to_string(),
    };
    let not_caddy = |detail: String| AdminError::Unreachable {
        why: Why::Other,
        detail,
    };
    let mut request = hyper::Request::builder()
        .method(method)
        .uri(path)
        .header(HOST, host)
        .header(CONNECTION, "close");
    if caddyfile.is_some() {
        request = request.header(CONTENT_TYPE, "text/caddyfile");
    }
    let body = Bytes::copy_from_slice(caddyfile.unwrap_or("").as_bytes());
    let request = request
        .body(Full::new(body))
        .map_err(|error| not_caddy(error.to_string()))?;

    let asked = async {
        let answer = match address {
            AdminAddress::Tcp { host, port } => {
                let host = host.trim_start_matches('[').trim_end_matches(']');
                let stream = TcpStream::connect((host, *port))
                    .await
                    .map_err(|error| AdminError::unreachable(&error))?;
                exchange(stream, request, max).await
            }
            AdminAddress::Unix(path) => {
                let stream = UnixStream::connect(path)
                    .await
                    .map_err(|error| AdminError::unreachable(&error))?;
                exchange(stream, request, max).await
            }
        };
        let (status, body) =
            answer.map_err(|_| not_caddy("the answer was not one Caddy would give".to_string()))?;
        let body = body.map(|body| String::from_utf8_lossy(&body).into_owned());
        Ok((status, body.unwrap_or_default()))
    };
    tokio::time::timeout(wait, asked)
        .await
        .map_err(|_| AdminError::Unreachable {
            why: Why::Slow,
            detail: format!("no answer within {} seconds", wait.as_secs()),
        })?
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;

    /// Each way of not reaching Caddy is told apart (#513).
    #[tokio::test]
    async fn not_reaching_caddy_says_why() {
        async fn why(address: AdminAddress, wait: u64) -> Why {
            match send(&address, "GET", "/config/", None, Duration::from_secs(wait)).await {
                Err(AdminError::Unreachable { why, .. }) => why,
                other => panic!("{other:?}"),
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("admin.sock");
        let unix = || AdminAddress::Unix(socket.clone());
        assert_eq!(why(unix(), 1).await, Why::NoSocket);
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(why(unix(), 1).await, Why::Slow);
        drop(listener);
        assert_eq!(why(unix(), 1).await, Why::NothingThere);
        assert_eq!(
            AdminError::unreachable(&std::io::ErrorKind::PermissionDenied.into()),
            AdminError::Unreachable {
                why: Why::NotAllowed,
                detail: "permission denied".to_string()
            }
        );
    }

    #[test]
    fn admin_addresses_are_read() {
        assert_eq!(
            AdminAddress::parse("http://localhost:2019"),
            Some(AdminAddress::Tcp {
                host: "localhost".into(),
                port: 2019
            })
        );
        assert_eq!(
            AdminAddress::parse("http://caddy/"),
            Some(AdminAddress::Tcp {
                host: "caddy".into(),
                port: 2019
            })
        );
        assert_eq!(
            AdminAddress::parse("unix:/run/caddy/admin.sock"),
            Some(AdminAddress::Unix("/run/caddy/admin.sock".into()))
        );
        // Written the way Caddy's own setting is written.
        assert_eq!(
            AdminAddress::parse("unix//run/caddy/admin.sock"),
            Some(AdminAddress::Unix("/run/caddy/admin.sock".into()))
        );
        for bad in [
            "",
            "localhost:2019",
            "https://localhost:2019",
            "http://a/b",
            "http://x:y",
            "unix:",
        ] {
            assert_eq!(AdminAddress::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn caddys_error_words_are_read() {
        assert_eq!(
            caddy_words(
                "{\"error\":\"adapting config: Caddyfile:3: unrecognized directive: \\\"oops\\\"\"}\n"
            ),
            "adapting config: Caddyfile:3: unrecognized directive: \"oops\""
        );
        assert_eq!(caddy_words("  not json\n"), "not json");
    }

    #[tokio::test]
    async fn caddys_answers_are_read_over_a_socket_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("admin.sock");
        let Ok(listener) = tokio::net::UnixListener::bind(&path) else {
            return;
        };
        let server = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = vec![0; 4096];
            let read = socket.read(&mut seen).await.unwrap();
            socket
                .write_all(b"HTTP/1.1 400 Bad Request\r\nTransfer-Encoding: chunked\r\n\r\nf\r\n{\"error\":\"bad\"}\r\n0\r\n\r\n")
                .await
                .unwrap();
            String::from_utf8_lossy(&seen[..read]).into_owned()
        });
        let address = AdminAddress::Unix(path);
        assert_eq!(
            load_caddyfile(&address, ":80 {\n}\n").await,
            Err(AdminError::Refused("bad".to_string()))
        );
        let seen = server.await.unwrap().to_ascii_lowercase();
        assert!(seen.starts_with("post /load http/1.1\r\n"));
        assert!(seen.contains("content-type: text/caddyfile\r\n"));
        assert!(seen.ends_with(":80 {\n}\n"));
    }
}
