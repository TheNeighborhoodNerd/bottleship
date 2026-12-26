//! Bottleship's own connection loop, with time limits.
//!
//! `axum::serve` sets no time limits, so a visitor could open hundreds of
//! connections and send a request one byte a minute, tying Bottleship up (a
//! "slowloris" attack). Once Bottleship is online that is anyone on the internet.
//! This loop is the same as axum's, plus:
//!
//! - [`HEADER_WAIT`]: a request's opening lines must arrive within this
//!   time, or the connection is closed. This also closes idle kept-alive
//!   connections.
//! - [`request_time_limit`]: the whole request, body included, must be
//!   answered within a time limit, generous for uploads.
//!
//! Each request is told the real connection's address, which the gate needs.

use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::StatusCode;
use axum::http::header::CONTENT_LENGTH;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hyper::body::Incoming;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tower_service::Service;

/// How long a browser has to send a request's opening lines.
pub const HEADER_WAIT: Duration = Duration::from_secs(15);
/// How long an ordinary request may take, start to answer.
pub const REQUEST_WAIT: Duration = Duration::from_secs(60);
/// How long a big form (a page with its picture, say) may take to send.
pub const UPLOAD_WAIT: Duration = Duration::from_secs(15 * 60);
/// How long a website upload may take. Websites have no size limit
/// (2026-11-13), and 20 GB over Wi-Fi at 50 Mbit/s takes about an hour, so
/// this is long. Only an admin gets this far: the sign-in check runs before
/// any of the upload is read.
pub const WEBSITE_UPLOAD_WAIT: Duration = Duration::from_secs(12 * 60 * 60);
/// How long getting a theme may take: Bottleship fetches it while the admin
/// waits ([`crate::theme::downloads::THEME_WAIT`], after the list). Only an
/// admin gets this far.
pub const THEME_GET_WAIT: Duration = Duration::from_secs(7 * 60);
/// How long the answer may take when a host first has to copy a file: an
/// app's database for an import (up to 512 MB, and again if the app wrote to
/// it meanwhile), or an image it saves for a download. Only an admin gets
/// this far.
pub const HOST_COPY_WAIT: Duration = Duration::from_secs(60 * 60);
/// The most connections Bottleship keeps open at once. A home server's real
/// visitors never come close; past this, new connections are closed at once
/// so one visitor opening thousands can't use up the server's memory.
pub const MAX_CONNECTIONS: usize = 1024;
/// How long Bottleship waits for open requests to finish when told to stop.
const STOP_WAIT: Duration = Duration::from_secs(10);

/// The time limit for one request: [`UPLOAD_WAIT`] when it says it carries
/// more than an ordinary form, [`REQUEST_WAIT`] otherwise. Script addresses
/// (the API, webhooks, Ghostship, heartbeats) are open to strangers and
/// never get the longer wait, except a build job's website upload, whose
/// token is checked before any of it is read (#131): otherwise anyone could
/// hold a connection for 15 minutes by sending a big body slowly.
pub fn request_time_limit(request: &Request) -> Duration {
    let length = request
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let path = request.uri().path();
    // A build job's upload (step 34): its token is checked before any of it
    // is read, and it may be sent without a length.
    if path.starts_with(super::SCRIPT_API_PREFIX) && path.ends_with("/upload") {
        return WEBSITE_UPLOAD_WAIT;
    }
    if super::is_script_path(path) {
        return REQUEST_WAIT;
    }
    if path == super::pages::common::ADMIN_LOOK_MORE_GET && length <= super::MAX_FORM_BYTES {
        return THEME_GET_WAIT;
    }
    let from_host = path == super::pages::common::ADMIN_IMPORT_HOST
        || path == super::pages::common::ADMIN_MACHINES_IMAGE_EXPORT
        // Its list of files, a GET, waits no longer than other pages.
        || (path == super::pages::common::ADMIN_IMPORT_KNOWN
            && request.method() == axum::http::Method::POST);
    if from_host && length <= super::MAX_FORM_BYTES {
        return HOST_COPY_WAIT;
    }
    let website = path == super::pages::common::ADMIN_SITE_ADD
        || path == super::pages::common::ADMIN_SITE_UPLOAD
        || path == super::pages::common::SETUP_RESTORE;
    match (length > super::MAX_FORM_BYTES, website) {
        (true, true) => WEBSITE_UPLOAD_WAIT,
        (true, false) => UPLOAD_WAIT,
        (false, _) => REQUEST_WAIT,
    }
}

/// The outermost layer: answers "took too long" when a request runs past its
/// time limit.
pub async fn time_limit(request: Request, next: Next) -> Response {
    let limit = request_time_limit(&request);
    match tokio::time::timeout(limit, next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::REQUEST_TIMEOUT,
            "This took too long, so Bottleship stopped waiting. Try again.",
        )
            .into_response(),
    }
}

/// Serves `app` on `listener` until `stop` resolves, then lets open requests
/// finish (up to ten seconds).
pub async fn serve(
    listener: TcpListener,
    app: Router,
    stop: impl Future<Output = ()>,
) -> std::io::Result<()> {
    serve_with(listener, app, stop, HEADER_WAIT).await
}

async fn serve_with(
    listener: TcpListener,
    app: Router,
    stop: impl Future<Output = ()>,
    header_wait: Duration,
) -> std::io::Result<()> {
    let (stopping, stop_seen) = watch::channel(false);
    let mut connections = JoinSet::new();
    let mut stop = std::pin::pin!(stop);
    loop {
        let (stream, peer) = tokio::select! {
            () = &mut stop => break,
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) => {
                    // Usually "too many open files": wait a moment, go on.
                    eprintln!("Bottleship could not accept a connection: {error}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        // Short messages (a Ghostship's, a live page's) go out at once.
        let _ = stream.set_nodelay(true);
        // Finished connections are tidied away as new ones arrive.
        while connections.try_join_next().is_some() {}
        if connections.len() >= MAX_CONNECTIONS {
            drop(stream);
            continue;
        }
        let app = app.clone();
        let mut stop_seen = stop_seen.clone();
        connections.spawn(async move {
            let service = hyper::service::service_fn(move |request: hyper::Request<Incoming>| {
                let mut app = app.clone();
                let mut request = request.map(Body::new);
                request
                    .extensions_mut()
                    .insert(ConnectInfo::<SocketAddr>(peer));
                async move { Ok::<_, Infallible>(app.call(request).await.into_response()) }
            });
            let mut builder = hyper::server::conn::http1::Builder::new();
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(header_wait)
                .keep_alive(true);
            // With upgrades: Ghostship's WebSocket (step 44a) takes the
            // connection over after the 101 answer.
            let connection = builder
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades();
            let mut connection = std::pin::pin!(connection);
            let stopped = async move {
                // Only "has it changed to true" is kept, not the guard.
                let _ = stop_seen.wait_for(|stopping| *stopping).await.map(|_| ());
            };
            tokio::select! {
                _ = connection.as_mut() => {}
                () = stopped => {
                    connection.as_mut().graceful_shutdown();
                    let _ = connection.await;
                }
            }
        });
    }
    drop(listener);
    let _ = stopping.send(true);
    let _ = tokio::time::timeout(STOP_WAIT, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    connections.abort_all();
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn uploads_get_longer_than_forms() {
        let form = Request::post("/")
            .header(CONTENT_LENGTH, "500")
            .body(Body::empty())
            .unwrap();
        assert_eq!(request_time_limit(&form), REQUEST_WAIT);
        let upload = Request::post("/")
            .header(CONTENT_LENGTH, "50000000")
            .body(Body::empty())
            .unwrap();
        assert_eq!(request_time_limit(&upload), UPLOAD_WAIT);
        let page = Request::get("/").body(Body::empty()).unwrap();
        assert_eq!(request_time_limit(&page), REQUEST_WAIT);
        // A host may be copying for a while.
        for path in [
            "/admin/import/from-host",
            "/admin/import/known",
            "/admin/machines/image/export",
        ] {
            let copy = Request::post(path)
                .header(CONTENT_LENGTH, "120")
                .body(Body::empty())
                .unwrap();
            assert_eq!(request_time_limit(&copy), HOST_COPY_WAIT, "{path}");
        }
        let list = Request::get("/admin/import/known?for=kuma")
            .body(Body::empty())
            .unwrap();
        assert_eq!(request_time_limit(&list), REQUEST_WAIT);
        // Getting a theme waits for the themes site.
        let get = Request::post("/admin/look/more/get")
            .header(CONTENT_LENGTH, "20")
            .body(Body::empty())
            .unwrap();
        assert_eq!(request_time_limit(&get), THEME_GET_WAIT);
        assert!(THEME_GET_WAIT > crate::theme::downloads::THEME_WAIT + Duration::from_secs(60));
        // Websites and backups have no size limit, so their uploads get far
        // longer.
        for path in [
            "/admin/pages/subdomains/website/add",
            "/admin/pages/subdomains/website/upload",
            "/setup/restore",
        ] {
            let website = Request::post(path)
                .header(CONTENT_LENGTH, "50000000")
                .body(Body::empty())
                .unwrap();
            assert_eq!(request_time_limit(&website), WEBSITE_UPLOAD_WAIT, "{path}");
        }
        // #131: script addresses strangers may reach never wait long, however big
        // the body says it is; a build job's website upload still does.
        for path in [
            "/api/v1/collections/books/rows",
            "/api/v1/collections/books/rows/3",
            "/hooks/git/1",
        ] {
            let big = Request::post(path)
                .header(CONTENT_LENGTH, "60000")
                .body(Body::empty())
                .unwrap();
            assert_eq!(request_time_limit(&big), REQUEST_WAIT, "{path}");
        }
        let built = Request::post("/api/sites/blog/upload")
            .header(CONTENT_LENGTH, "50000000")
            .body(Body::empty())
            .unwrap();
        assert_eq!(request_time_limit(&built), WEBSITE_UPLOAD_WAIT);
    }

    #[tokio::test]
    async fn a_slow_visitor_is_cut_off() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let wait = Duration::from_millis(300);
        let server = tokio::spawn(serve_with(
            listener,
            Router::new(),
            async {
                let _ = stopped.await;
            },
            wait,
        ));
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n")
            .await
            .unwrap();
        // ...and never finishes the request.
        let mut answer = Vec::new();
        let read =
            tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut answer)).await;
        assert!(read.is_ok(), "the connection was left open");
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    }
}
