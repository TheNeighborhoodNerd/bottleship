//! The machines view (#323), from a browser's side: `/machines` and
//! `/machines/one`: admins only (a password is enough), health only.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tower::ServiceExt;

const BOTTLESHIP: &str = "bottleship.lan:8585";
const ONLINE: &str = "example.com";
const BLOG_ONLINE: &str = "blog.example.com";
const PASSWORD: &str = "correct horse battery";
const ROBIN_PASSWORD: &str = "robins own password";
const ADDRESS: &str = "192.168.1.20:50000";
const BOUNDARY: &str = "----bottleship-test-boundary";
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
    bytes: Vec<u8>,
}

impl Answer {
    fn location(&self) -> &str {
        self.headers["location"].to_str().unwrap()
    }

    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map(|value| value.to_str().unwrap())
            .unwrap_or("")
    }
}

#[derive(Default)]
struct Browser {
    cookies: HashMap<String, String>,
}

struct Server {
    app: Router,
    auth: Auth,
    db: bottleship::db::Db,
    caddy: bottleship::caddy::Caddy,
    mail: bottleship::mail::Mail,
    mailbox: std::sync::Arc<bottleship::mail::Mailbox>,
    /// Set once Bottleship is online: every request then arrives the way Caddy
    /// passes it on.
    proxy_key: Mutex<Option<String>>,
    _folder: TempDir,
}

enum Part<'a> {
    Text(&'a str, &'a str),
    File(&'a str, &'a str, &'a [u8]),
}

fn multipart(parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match part {
            Part::Text(name, value) => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                    .as_bytes(),
            ),
            Part::File(name, file_name, data) => {
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(data);
                body.extend_from_slice(b"\r\n");
            }
        }
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// A plain (unpacked) zip, written here so the test doesn't trust Bottleship's
/// own reader to check Bottleship's own reader.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let header = |signature: u32, is_central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&signature.to_le_bytes());
            if is_central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&[0; 2]);
            h.extend_from_slice(&[0; 2]);
            h.extend_from_slice(&[0; 4]);
            h.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&[0; 2]);
            if is_central {
                h.extend_from_slice(&[0; 10]);
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name.as_bytes());
            h
        };
        out.extend(header(0x0403_4b50, false));
        out.extend_from_slice(data);
        central.extend(header(0x0201_4b50, true));
    }
    let directory = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&directory.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

fn now() -> i64 {
    bottleship::web::now()
}

fn encoded(text: &str) -> String {
    text.replace(' ', "+")
}

impl Server {
    async fn new() -> Self {
        Self::with_fetch(std::sync::Arc::new(|_: &str| None)).await
    }

    /// A server whose icon downloads come from `fetch` (no network).
    async fn with_fetch(fetch: std::sync::Arc<bottleship::icons::FakeFetch>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(folder.path().to_path_buf());
        let db = bottleship::db::open(&config).await.unwrap();
        // These tests use the optional features; they start switched on (#301).
        db.call(|db| bottleship::features::Features::ALL.write(db))
            .await
            .unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let caddy = bottleship::caddy::Caddy::new(db.clone(), Default::default());
        let mailbox = std::sync::Arc::new(bottleship::mail::Mailbox::default());
        let mail = bottleship::mail::Mail::new(db.clone(), auth.mail_sealer(), mailbox.clone());
        let app = router(AppState {
            backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
            mail: mail.clone(),
            jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
            plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
            oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
            visits: bottleship::visits::Visits::new(),
            updates: bottleship::updates::Updates::new(db.clone()),
            icons: bottleship::icons::Icons::for_tests(db.clone(), fetch),
            caddy: caddy.clone(),
            events: bottleship::events::Events::new(db.clone()),
            library: None,
            db: db.clone(),
            auth: auth.clone(),
            home_networks: Vec::new().into(),
        });
        auth.create_first_admin("Sam", PASSWORD, now())
            .await
            .unwrap();
        Self {
            app,
            auth,
            db,
            caddy,
            mail,
            mailbox,
            proxy_key: Mutex::new(None),
            _folder: folder,
        }
    }

    /// Puts Bottleship online at example.com (the settings written straight to the
    /// database, as going online through the Caddy page does), so later
    /// requests arrive through Caddy.
    async fn go_online(&self) {
        let key = self.caddy.proxy_key().await.unwrap().unwrap();
        self.db
            .call(|db| {
                for (name, value) in [
                    ("exposure", "online"),
                    ("caddy_domain", ONLINE),
                    ("bottleship_address", ONLINE),
                ] {
                    db.execute(
                        "INSERT INTO settings (key, value) VALUES (?1, ?2)
                         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                        (name, value),
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();
        *self.proxy_key.lock().unwrap() = Some(key);
    }

    async fn send(
        &self,
        browser: &mut Browser,
        method: Method,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Answer {
        let key = self.proxy_key.lock().unwrap().clone();
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        let mut peer: SocketAddr = ADDRESS.parse().unwrap();
        if let Some(key) = &key {
            request = request
                .header("x-bottleship-proxy-key", key.as_str())
                .header("x-bottleship-client-ip", "203.0.113.9")
                .header("x-bottleship-scheme", "https");
            peer = "127.0.0.1:40000".parse().unwrap();
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(cookie) = browser.cookies.get(host) {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(body)).unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        for set in headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            let pair = set.split(';').next().unwrap().to_string();
            let name = pair.split('=').next().unwrap().to_string();
            let kept = browser.cookies.remove(host).unwrap_or_default();
            let mut pairs: Vec<String> = kept
                .split("; ")
                .filter(|kept| !kept.is_empty() && kept.split('=').next() != Some(name.as_str()))
                .map(str::to_string)
                .collect();
            if !set.contains("Max-Age=0") {
                pairs.push(pair);
            }
            if !pairs.is_empty() {
                browser.cookies.insert(host.to_string(), pairs.join("; "));
            }
        }
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
            bytes: bytes.to_vec(),
        }
    }

    fn home_or_online(&self) -> &'static str {
        if self.proxy_key.lock().unwrap().is_some() {
            ONLINE
        } else {
            BOTTLESHIP
        }
    }

    async fn get(&self, browser: &mut Browser, path: &str) -> Answer {
        let host = self.home_or_online();
        self.get_at(browser, host, path).await
    }

    async fn get_at(&self, browser: &mut Browser, host: &str, path: &str) -> Answer {
        self.send(browser, Method::GET, host, path, &[], Vec::new())
            .await
    }

    async fn post(&self, browser: &mut Browser, path: &str, form: &str) -> Answer {
        let host = self.home_or_online();
        self.send(
            browser,
            Method::POST,
            host,
            path,
            &[("sec-fetch-site", "same-origin")],
            form.as_bytes().to_vec(),
        )
        .await
    }

    async fn upload(&self, browser: &mut Browser, path: &str, parts: &[Part<'_>]) -> Answer {
        let kind = format!("multipart/form-data; boundary={BOUNDARY}");
        let host = self.home_or_online();
        self.send(
            browser,
            Method::POST,
            host,
            path,
            &[
                ("sec-fetch-site", "same-origin"),
                ("content-type", kind.as_str()),
            ],
            multipart(parts),
        )
        .await
    }

    async fn signed_in(&self, username: &str, password: &str) -> Browser {
        let mut browser = Browser::default();
        let answer = self
            .post(
                &mut browser,
                "/login",
                &format!("username={username}&password={}", encoded(password)),
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
        browser
    }

    /// A member with their own password, signed in.
    async fn member(&self, admin: &mut Browser, name: &str) -> Browser {
        let made = self
            .post(
                admin,
                "/admin/users/new",
                &format!(
                    "username={name}&password=a+starting+password&password_again=a+starting+password&role=member"
                ),
            )
            .await;
        assert_eq!(made.location(), "/admin/users?notice=created");
        let mut browser = self.signed_in(name, "a starting password").await;
        let chosen = self
            .post(
                &mut browser,
                "/account/password",
                &format!(
                    "current_password=a+starting+password&new_password={0}&new_password_again={0}",
                    encoded(ROBIN_PASSWORD)
                ),
            )
            .await;
        assert_eq!(chosen.location(), "/account?notice=password_changed");
        browser
    }
}

const MACHINE: &str = "machine-0001";

/// A paired machine with a reading, a disk, and one warning of every kind
/// (some of which nobody may see here), as Ghostship would have stored them.
async fn seed(server: &Server) {
    let at = now();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at, paired_at, last_seen)
                 VALUES (?1, 'Basement box', 'secret-hostname', '9.9.9-secret', 'Debian', 'x86_64', 'containers,units,logs', ?2, ?2, ?2)",
                (MACHINE, at),
            )?;
            for offset in [120, 60, 0] {
                db.execute(
                    "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures, gpus, drives)
                     VALUES (?1, ?2, 12.5, 4000000000, 8000000000, 0.5, 90000,
                             '[{\"name\":\"/mnt/photos-folder\",\"used\":50,\"total\":100}]', '[]', '[]', '[]')",
                    (MACHINE, at - offset),
                )?;
            }
            for (kind, subject, detail) in [
                ("disk", "/mnt/photos-folder", "Disk /mnt/photos-folder is nearly full"),
                ("offline", "machine", "Machine went quiet"),
                ("container", "secret-container", "Container secret-container stopped"),
                ("host", "port:2222", "Host sees secret-host-finding"),
                ("unit", "secret-unit.service", "Service secret-unit.service failed"),
            ] {
                db.execute(
                    "INSERT INTO machine_conditions (machine_id, kind, subject, level, detail, first_seen, last_seen)
                     VALUES (?1, ?2, ?3, 'warning', ?4, ?5, ?5)",
                    (MACHINE, kind, subject, detail, at),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
}

fn assert_health_only(body: &str) {
    for hidden in [
        "secret-container",
        "secret-host-finding",
        "secret-unit",
        "secret-hostname",
        "9.9.9-secret",
        "containers,units",
        "/admin/machines/logs",
        "Containers",
        "System services",
    ] {
        assert!(!body.contains(hidden), "{hidden}: {body}");
    }
}

#[tokio::test]
async fn a_password_only_admin_opens_the_view_and_sees_health_only() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    let list = server.get(&mut admin, "/machines").await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert!(list.body.contains("Basement box"));
    assert!(list.body.contains("12 %"), "{}", list.body);
    // The list is the table now: one row, its columns sortable.
    assert!(list.body.contains("<table"), "{}", list.body);
    assert!(list.body.contains("sort=cpu"), "{}", list.body);
    assert!(list.body.contains("href=\"/machines/one?id=machine-0001\""));
    assert_health_only(&list.body);

    // The stand-in page for a second machine: one file, nothing private.
    let page = server
        .get(&mut admin, "/admin/machines/ship-down.html")
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("The ship is down"));
    assert!(!page.body.contains("Basement box"));
    assert!(
        page.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("ship-down.html")
    );

    let one = server
        .get(&mut admin, "/machines/one?id=machine-0001")
        .await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert!(one.body.contains("Basement box"));
    assert!(one.body.contains("/mnt/photos-folder"));
    assert!(one.body.contains("nearly full"));
    assert!(one.body.contains("Machine went quiet"));
    assert!(one.body.contains("machine-graph"), "{}", one.body);
    assert!(
        one.body.contains("href=\"/admin/machine?id=machine-0001\""),
        "{}",
        one.body
    );
    assert_health_only(&one.body);

    // The admin menu leads to the view.
    assert!(list.body.contains("href=\"/machines\""));
}

#[tokio::test]
async fn unknown_machines_are_404_and_members_never_get_the_view() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;

    let unknown = server
        .get(&mut admin, "/machines/one?id=nothing-here")
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let none = server.get(&mut admin, "/machines/one").await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);

    // Members never get it (2026-11-28), whatever the machine.
    for path in [
        "/machines",
        "/machines/one?id=machine-0001",
        "/machines/one?id=nothing-here",
    ] {
        let refused = server.get(&mut robin, path).await;
        assert_ne!(refused.status, StatusCode::OK, "{path}");
        assert!(!refused.body.contains("Basement box"), "{path}");
    }

    // Signed out: sent to sign in.
    let mut visitor = Browser::default();
    let away = server.get(&mut visitor, "/machines").await;
    assert_eq!(away.status, StatusCode::UNAUTHORIZED, "{}", away.body);
    assert!(away.body.contains("Sign in first"));
    let away = server
        .get(&mut visitor, "/machines/one?id=machine-0001")
        .await;
    assert_eq!(away.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn with_no_machine_ghostships_pages_are_greyed_and_say_why() {
    // 2026-11-28: what needs Ghostship is greyed until a machine is added.
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let home = server.get(&mut admin, "/").await;
    assert!(
        home.body
            .contains("class=\"side-waits\" href=\"/machines\""),
        "{}",
        home.body
    );
    assert!(home.body.contains("needs a machine with Ghostship"));
    // Members are never offered these pages, so nothing greys for them.
    let mut member = server.member(&mut admin, "kim").await;
    let theirs = server.get(&mut member, "/").await;
    assert!(!theirs.body.contains("side-waits"), "{}", theirs.body);
    assert!(!theirs.body.contains("Ghostship"), "{}", theirs.body);
    let alerts = server.get(&mut admin, "/admin/notifications").await;
    assert_eq!(alerts.status, StatusCode::OK);
    assert!(
        alerts.body.contains("quiet until a machine with Ghostship"),
        "{}",
        alerts.body
    );

    // On its own page the item is current, not greyed.
    let page = server.get(&mut admin, "/machines").await;
    assert!(
        page.body
            .contains("class=\"side-waits\" href=\"/machines\" title=\"Machines, needs a machine with Ghostship\" aria-current=\"page\""),
        "{}",
        page.body
    );

    seed(&server).await;
    let home = server.get(&mut admin, "/").await;
    assert!(!home.body.contains("side-waits"), "{}", home.body);
    assert!(home.body.contains("href=\"/machines\""));
    let alerts = server.get(&mut admin, "/admin/notifications").await;
    assert!(!alerts.body.contains("quiet until a machine with Ghostship"));
}
