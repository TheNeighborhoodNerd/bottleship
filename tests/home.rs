//! Home (the homepage plan, 2026-11-17), from a browser's side: what `/`
//! shows each kind of person, Bottleship Home, the admin's own sandboxed Home,
//! and Settings -> Homepage.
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
/// A whole picture, 1 by 1: its header is read before it is kept.
const PNG: &[u8] =
    b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x01\
    \x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0b\x49\x44\x41\
    \x54\x78\x9c\x63\x60\x00\x02\x00\x00\x05\x00\x01\x7a\x5e\xab\x3f\x00\x00\x00\x00\
    \x49\x45\x4e\x44\xae\x42\x60\x82";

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
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let caddy = bottleship::caddy::Caddy::new(db.clone(), Default::default());
        let mailbox = std::sync::Arc::new(bottleship::mail::Mailbox::default());
        let mail = bottleship::mail::Mail::new(db.clone(), auth.mail_sealer(), mailbox.clone());
        let app = router(AppState {
            traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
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
            themes: None,
            pictures: Default::default(),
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

    /// Back to the home network only, as before [`Self::go_online`].
    async fn go_offline(&self) {
        self.db
            .call(|db| {
                db.execute(
                    "DELETE FROM settings WHERE key IN ('exposure', 'caddy_domain', 'bottleship_address')",
                    [],
                )
            })
            .await
            .unwrap();
        *self.proxy_key.lock().unwrap() = None;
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

    /// Waits (up to 5 seconds) for `count` emails to reach the mailbox.
    async fn wait_for_mail(&self, count: usize) -> Vec<bottleship::mail::Sent> {
        for _ in 0..50 {
            let sent = self.mailbox.sent();
            if sent.len() >= count {
                return sent;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        self.mailbox.sent()
    }

    async fn make_page(&self, admin: &mut Browser, template: &str, title: &str) -> String {
        let made = self
            .post(
                admin,
                "/admin/pages",
                &format!("template={template}&title={title}"),
            )
            .await;
        let location = made.location().to_string();
        assert!(location.ends_with("&notice=made"), "{location}");
        location
            .trim_start_matches("/admin/page?id=")
            .trim_end_matches("&notice=made")
            .to_string()
    }

    /// Saves a page for the access word (and an optional description).
    async fn page(
        &self,
        admin: &mut Browser,
        title: &str,
        slug: &str,
        access: &str,
        draft: bool,
        description: &str,
    ) -> String {
        let id = self.make_page(admin, "blank", title).await;
        let mut parts = vec![
            Part::Text("id", &id),
            Part::Text("title", title),
            Part::Text("slug", slug),
            Part::Text("layout", "plain"),
            Part::Text("body", "Some words."),
            Part::Text("access", access),
            Part::Text("description", description),
        ];
        if draft {
            parts.push(Part::Text("draft", "1"));
        }
        parts.push(Part::File("picture", "", b""));
        let saved = self.upload(admin, "/admin/page", &parts).await;
        assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
        id
    }

    async fn add_blog(
        &self,
        admin: &mut Browser,
        address: &str,
        files: &[(&str, &[u8])],
    ) -> String {
        let site = zip(files);
        let added = self
            .upload(
                admin,
                "/admin/pages/subdomains/website/add",
                &[
                    Part::Text("address", address),
                    Part::File("site_file", "blog.zip", &site),
                ],
            )
            .await;
        assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
        added
            .location()
            .trim_start_matches("/admin/pages/subdomains/website?id=")
            .trim_end_matches("&notice=added")
            .to_string()
    }

    async fn set_site_access(&self, admin: &mut Browser, id: &str, access: &str) {
        let saved = self
            .post(
                admin,
                "/admin/pages/subdomains/website/access",
                &format!("id={id}&access={access}"),
            )
            .await;
        assert!(saved.location().ends_with("notice=access_saved"));
    }

    async fn settings(&self, admin: &mut Browser, name: &str, description: &str) -> Answer {
        self.post(
            admin,
            "/admin/settings",
            &format!(
                "site_name={}&site_description={}&activity_days=30&time_zone=UTC",
                encoded(name),
                encoded(description)
            ),
        )
        .await
    }
}

// ----- helpers for Home -----------------------------------------------------

impl Server {
    /// Sets a Home setting straight in the database.
    async fn set(&self, key: &'static str, value: &str) {
        let value = value.to_string();
        self.db
            .call(move |db| {
                // The Home choices belong to a site (the main one, number 1).
                db.execute(
                    "INSERT INTO hub_site_settings (hub_site_id, key, value) VALUES (1, ?1, ?2)
                     ON CONFLICT (hub_site_id, key) DO UPDATE SET value = excluded.value",
                    (key, value),
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Adds an app straight in the database (online, adding one needs an admin
    /// with two-factor); returns its number.
    async fn app(&self, name: &'static str, address: &'static str, access: &'static str) -> i64 {
        self.db
            .call(move |db| {
                db.execute(
                    "INSERT INTO apps (name, address, upstream, visibility, created_at)
                     VALUES (?1, ?2, 'localhost:8096', ?3, 1)",
                    (name, address, access),
                )?;
                Ok(db.last_insert_rowid())
            })
            .await
            .unwrap()
    }

    async fn rank(&self, admin: &mut Browser, id: u32, rank: &str) {
        let done = self
            .post(admin, "/admin/users", &format!("id={id}&rank={rank}"))
            .await;
        assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    }

    async fn add_dashboard(&self, admin: &mut Browser, name: &str, access: &str) -> String {
        let added = self
            .post(admin, "/admin/dashboards", &format!("add=1&name={name}"))
            .await;
        let id = added
            .location()
            .trim_start_matches("/admin/dashboard?id=")
            .trim_end_matches("&notice=added")
            .to_string();
        let saved = self
            .post(
                admin,
                "/admin/dashboards",
                &format!("id={id}&name={name}&access={access}"),
            )
            .await;
        assert_eq!(saved.location(), "/admin/dashboards?notice=saved");
        id
    }

    async fn add_site(&self, admin: &mut Browser, address: &str, access: &str) -> String {
        let id = self
            .add_blog(admin, address, &[("index.html", b"hello from the blog")])
            .await;
        self.set_site_access(admin, &id, access).await;
        id
    }
}

/// The text between the page's `<main ...>` and `</main>`.
fn main_of(body: &str) -> &str {
    let start = body.find("<main").unwrap_or(0);
    let rest = &body[start..];
    let end = rest.find("</main>").unwrap_or(rest.len());
    &rest[..end]
}

// ----- the front door (task 2) ----------------------------------------------

#[tokio::test]
async fn visitors_get_the_sign_in_screen_and_signed_in_people_get_bottleship_home() {
    let server = Server::new().await;
    let mut visitor = Browser::default();
    let seen = server.get(&mut visitor, "/").await;
    assert_eq!(seen.status, StatusCode::SEE_OTHER);
    assert_eq!(seen.location(), "/login");

    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let home = server.get(&mut admin, "/").await;
    assert_eq!(home.status, StatusCode::OK);
    assert!(home.body.contains("class=\"home-hello\""), "{}", home.body);
    assert!(home.body.contains(", Sam</h1>"), "{}", home.body);
}

#[tokio::test]
async fn home_for_someone_signed_in_never_says_to_ask_for_an_invite_and_points_to_a_waiting_app_password()
 {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let home = server.get(&mut admin, "/").await;
    assert_eq!(home.status, StatusCode::OK);
    assert!(
        !home
            .body
            .contains("ask the person who runs this site for an invite link")
    );
    assert!(!home.body.contains("Your Jellyfin account is ready"));
    // An account was made for them in an app, and they have not seen its
    // password yet: Home says so and points to the account page.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('Jellyfin', 'jellyfin', 'http://192.0.2.5:8096', 0)",
                [],
            )?;
            let connection = db.last_insert_rowid();
            db.execute(
                "INSERT INTO app_requests
                    (account_id, connection_id, asked_at, state, password_sealed)
                 VALUES ((SELECT id FROM accounts WHERE username = 'Sam'), ?1, 0, 'made', x'00')",
                [connection],
            )
        })
        .await
        .unwrap();
    let home = server.get(&mut admin, "/").await;
    assert!(
        home.body.contains("Your Jellyfin account is ready."),
        "{}",
        home.body
    );
    assert!(
        home.body.contains("href=\"/account#apps\""),
        "{}",
        home.body
    );
    // Once the password was shown, the notice is gone.
    server
        .db
        .call(|db| db.execute("UPDATE app_requests SET password_sealed = NULL", []))
        .await
        .unwrap();
    let home = server.get(&mut admin, "/").await;
    assert!(!home.body.contains("Your Jellyfin account is ready"));
}

/// Home is a landing page for people, never a place for management
/// information (2026-11-26: a landing page for people, not a
/// place with management information for admins; the dashboard is for that).
/// Not for an admin at home who passed a second step, not for a member, in
/// no theme.
#[tokio::test]
async fn home_shows_no_status_or_management_information_to_anyone() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.app("Seerr", "seerr.example.com", "signed_in").await;
    // Something for every old box and dot: a machine's reading, a checked
    // service that is down, and today's activity (signing in).
    server
        .db
        .call(|db| {
            let at = now();
            db.execute(
                "INSERT INTO machines (id, name, made_at, paired_at, last_seen)
                 VALUES ('abcdef1234', 'Basement box', ?1, ?1, ?1)",
                [at],
            )?;
            db.execute(
                "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures)
                 VALUES ('abcdef1234', ?1, 34.0, 61, 100, 0.5, 90000, '[]', '[]')",
                [at],
            )?;
            db.execute(
                "INSERT INTO monitors (address, name, up, seen_at) VALUES ('https://seerr.example.com', 'Seerr', 0, ?1)",
                [at],
            )?;
            db.execute(
                "INSERT INTO uptime_days (address, day, checks, ups, total_ms) VALUES ('https://seerr.example.com', ?1, 100, 60, 2000)",
                [at / 86_400],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    // Offline, where the old boxes showed too. That apps still show on
    // Home (online) is a_member_sees_only_their_own_apps_on_home.
    let never = [
        "home-activity",
        "home-uptime",
        "home-machine",
        "home-boxes",
        "service-dot",
        "Basement box",
        "is-down",
        "services",
    ];
    let seen = server.get(&mut admin, "/").await;
    assert_eq!(seen.status, StatusCode::OK);
    let main = main_of(&seen.body);
    // Still greeted.
    assert!(main.contains(", Sam</h1>"), "{main}");
    for kept in never {
        assert!(!main.contains(kept), "{kept}: {main}");
    }

    let mut robin = server.member(&mut admin, "Robin").await;
    let theirs = server.get(&mut robin, "/").await;
    assert_eq!(theirs.status, StatusCode::OK);
    let main = main_of(&theirs.body);
    for kept in never {
        assert!(!main.contains(kept), "{kept}: {main}");
    }
}

/// A member's Home has their own apps and nothing they may not open.
#[tokio::test]
async fn a_member_sees_only_their_own_apps_on_home() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.app("Seerr", "seerr.example.com", "signed_in").await;
    server.app("Secret", "secret.example.com", "admins").await;
    server.app("Open", "open.example.com", "everyone").await;
    server.member(&mut admin, "robin").await;
    server.go_online().await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let home = server.get(&mut robin, "/").await;
    let main = main_of(&home.body);
    assert!(main.contains("seerr.example.com"), "{main}");
    assert!(main.contains("open.example.com"), "{main}");
    assert!(!main.contains("secret.example.com"), "{main}");
    assert!(main.contains("letter-icon"), "{main}");

    server.set("home_visitors", "builtin").await;
    let mut visitor = Browser::default();
    let seen = server.get(&mut visitor, "/").await;
    assert_eq!(seen.status, StatusCode::OK);
    let main = main_of(&seen.body);
    assert!(main.contains("open.example.com"), "{main}");
    assert!(!main.contains("seerr.example.com"), "{main}");
}

/// Until an admin writes a welcome, Home shows an example landing page, so
/// new people get an idea what the site is for (2026-11-26: an example
/// page, so new people get an idea what the site is for).
/// Only admins are told it is an example, and where to change it.
#[tokio::test]
async fn home_shows_an_example_welcome_until_an_admin_writes_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.member(&mut admin, "robin").await;
    server.set("home_visitors", "builtin").await;

    let mut visitor = Browser::default();
    let seen = server.get(&mut visitor, "/").await;
    assert_eq!(seen.status, StatusCode::OK);
    let main = main_of(&seen.body);
    assert!(main.contains("Welcome to Bottleship."), "{main}");
    assert!(main.contains("ask the person who runs this site"), "{main}");
    assert!(!main.contains("home-example-note"), "{main}");

    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let theirs = server.get(&mut robin, "/").await;
    let main = main_of(&theirs.body);
    assert!(main.contains("Welcome to Bottleship."), "{main}");
    assert!(!main.contains("home-example-note"), "{main}");

    let own = server.get(&mut admin, "/").await;
    let main = main_of(&own.body);
    assert!(main.contains("Welcome to Bottleship."), "{main}");
    assert!(main.contains("class=\"home-example-note\""), "{main}");
    assert!(main.contains("href=\"/admin/landing\""), "{main}");

    // The admin's own words replace the example, for everyone.
    server
        .set("home_welcome", "Our family's films and photos.")
        .await;
    for browser in [&mut visitor, &mut robin, &mut admin] {
        let home = server.get(browser, "/").await;
        let main = main_of(&home.body);
        assert!(
            main.contains("Our family&#39;s films and photos.")
                || main.contains("Our family's films and photos."),
            "{main}"
        );
        assert!(!main.contains("Welcome to Bottleship."), "{main}");
        assert!(!main.contains("home-example-note"), "{main}");
    }
}

/// The Homepage screen shows the example in the empty welcome box, so the
/// admin sees what Home says until they write their own.
#[tokio::test]
async fn the_homepage_screen_shows_the_example_in_the_empty_welcome_box() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let screen = server.get(&mut admin, "/admin/landing").await;
    assert_eq!(screen.status, StatusCode::OK);
    let textarea = screen
        .body
        .split("id=\"home_welcome\"")
        .nth(1)
        .and_then(|rest| rest.split('>').next())
        .unwrap_or_default()
        .to_string();
    assert!(
        textarea.contains("placeholder=\"Welcome to Bottleship."),
        "{textarea}"
    );
}

#[tokio::test]
async fn a_fresh_install_still_sets_up_its_first_admin_at_the_front_door() {
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let caddy = bottleship::caddy::Caddy::new(db.clone(), Default::default());
    let mailbox = std::sync::Arc::new(bottleship::mail::Mailbox::default());
    let mail = bottleship::mail::Mail::new(db.clone(), auth.mail_sealer(), mailbox);
    let app = router(AppState {
        traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
        backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
        mail,
        jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
        plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
        oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits: bottleship::visits::Visits::new(),
        updates: bottleship::updates::Updates::new(db.clone()),
        icons: bottleship::icons::Icons::for_tests(db.clone(), std::sync::Arc::new(|_: &str| None)),
        caddy,
        events: bottleship::events::Events::new(db.clone()),
        library: None,
        themes: None,
        pictures: Default::default(),
        db,
        auth,
        home_networks: Vec::new().into(),
    });
    let mut request = Request::builder()
        .uri("/")
        .header("host", BOTTLESHIP)
        .body(Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(ADDRESS.parse::<SocketAddr>().unwrap()));
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.headers()["location"], "/setup");
}

#[tokio::test]
async fn visitors_may_be_given_bottleship_home_and_see_only_what_is_open_to_everyone() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.set("home_visitors", "builtin").await;
    let mut visitor = Browser::default();
    let home = server.get(&mut visitor, "/").await;
    assert_eq!(home.status, StatusCode::OK);
    assert!(home.body.contains("<div class=\"home\">"));
    // No settings, no sidebar for a visitor.
    assert!(!home.body.contains("/admin"), "{}", home.body);
    let _ = &mut admin;
}

#[tokio::test]
async fn a_page_is_shown_to_those_it_is_open_to_and_everyone_else_falls_back() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let open = server
        .page(&mut admin, "Welcome", "welcome", "everyone", false, "")
        .await;
    let private = server
        .page(&mut admin, "Staff", "staff", "admins", false, "")
        .await;
    let draft = server
        .page(&mut admin, "Soon", "soon", "everyone", true, "")
        .await;
    server.member(&mut admin, "robin").await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let mut visitor = Browser::default();

    // A page open to everyone is the visitors' Home.
    server.set("home_visitors", &format!("page:{open}")).await;
    let seen = server.get(&mut visitor, "/").await;
    assert_eq!(seen.status, StatusCode::OK);
    assert!(main_of(&seen.body).contains("<h1>Welcome</h1>"));

    // A private page or a draft is not: visitors get the sign-in screen.
    for id in [&private, &draft] {
        server.set("home_visitors", &format!("page:{id}")).await;
        let seen = server.get(&mut visitor, "/").await;
        assert_eq!(seen.location(), "/login", "page {id}");
    }

    // The same for people signed in: Bottleship Home instead.
    server.set("home_users", &format!("page:{private}")).await;
    let seen = server.get(&mut robin, "/").await;
    assert_eq!(seen.status, StatusCode::OK);
    assert!(main_of(&seen.body).contains("<div class=\"home\">"));
    assert!(!seen.body.contains("Staff"), "{}", seen.body);
    // An admin may open any page.
    server.set("home_admins", &format!("page:{private}")).await;
    let seen = server.get(&mut admin, "/").await;
    assert!(main_of(&seen.body).contains("<h1>Staff</h1>"));
}

#[tokio::test]
async fn a_dashboard_is_sent_to_only_those_it_is_for() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let family = server
        .add_dashboard(&mut admin, "Family", "signed_in")
        .await;
    let secret = server.add_dashboard(&mut admin, "Secret", "admins").await;
    server.member(&mut admin, "robin").await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;

    server
        .set("home_users", &format!("dashboard:{family}"))
        .await;
    let sent = server.get(&mut robin, "/").await;
    assert_eq!(sent.location(), format!("/dashboard?id={family}"));

    server
        .set("home_users", &format!("dashboard:{secret}"))
        .await;
    let sent = server.get(&mut robin, "/").await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    assert!(main_of(&sent.body).contains("<div class=\"home\">"));

    // Dashboards are not for visitors: it is read as the sign-in screen.
    server
        .set("home_visitors", &format!("dashboard:{family}"))
        .await;
    let mut visitor = Browser::default();
    assert_eq!(server.get(&mut visitor, "/").await.location(), "/login");
    // And the sign-in screen is not for people who are signed in.
    server.set("home_users", "signin").await;
    let seen = server.get(&mut robin, "/").await;
    assert_eq!(seen.status, StatusCode::OK);
}

#[tokio::test]
async fn each_rank_gets_its_own_choice() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let one = server.add_dashboard(&mut admin, "One", "signed_in").await;
    let two = server.add_dashboard(&mut admin, "Two", "signed_in").await;
    let three = server.add_dashboard(&mut admin, "Three", "signed_in").await;
    let four = server.add_dashboard(&mut admin, "Four", "signed_in").await;
    let mut browsers = Vec::new();
    for name in ["robin", "pat", "kim"] {
        browsers.push(server.member(&mut admin, name).await);
    }
    server.rank(&mut admin, 3, "power_user").await;
    server.rank(&mut admin, 4, "super_user").await;
    server.set("home_users", &format!("dashboard:{one}")).await;
    server
        .set("home_power_users", &format!("dashboard:{two}"))
        .await;
    server
        .set("home_super_users", &format!("dashboard:{three}"))
        .await;
    server
        .set("home_admins", &format!("dashboard:{four}"))
        .await;
    let mut expected = vec![one.clone(), two, three].into_iter();
    for browser in &mut browsers {
        let sent = server.get(browser, "/").await;
        assert_eq!(
            sent.location(),
            format!("/dashboard?id={}", expected.next().unwrap())
        );
    }
    let sent = server.get(&mut admin, "/").await;
    assert_eq!(sent.location(), format!("/dashboard?id={four}"));
}

#[tokio::test]
async fn a_website_is_opened_only_for_those_it_is_open_to() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let open = server
        .add_site(&mut admin, "open.bottleship.lan", "everyone")
        .await;
    let closed = server
        .add_site(&mut admin, "closed.bottleship.lan", "admins")
        .await;
    server.member(&mut admin, "robin").await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let mut visitor = Browser::default();

    server.set("home_visitors", &format!("site:{open}")).await;
    server.set("home_users", &format!("site:{closed}")).await;
    let sent = server.get(&mut visitor, "/").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER);
    assert_eq!(sent.location(), "http://open.bottleship.lan:8585/");
    // Not open to Robin: Bottleship Home, and the site's address is not given away.
    let home = server.get(&mut robin, "/").await;
    assert_eq!(home.status, StatusCode::OK);
    assert!(!home.body.contains("closed.bottleship.lan"));
    server.set("home_visitors", &format!("site:{closed}")).await;
    assert_eq!(server.get(&mut visitor, "/").await.location(), "/login");
    // A site left out of the menu can still be chosen.
    server.set("home_admins", &format!("site:{closed}")).await;
    assert_eq!(
        server.get(&mut admin, "/").await.location(),
        "http://closed.bottleship.lan:8585/"
    );
}

#[tokio::test]
async fn an_app_opens_only_online_and_only_for_those_it_is_open_to() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let seerr = server.app("Seerr", "seerr.example.com", "signed_in").await;
    let secret = server.app("Secret", "secret.example.com", "admins").await;
    server.member(&mut admin, "robin").await;
    server.set("home_users", &format!("app:{seerr}")).await;

    // Offline apps have no address to open: Bottleship Home.
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let home = server.get(&mut robin, "/").await;
    assert_eq!(home.status, StatusCode::OK);

    server.go_online().await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let sent = server.get(&mut robin, "/").await;
    assert_eq!(sent.location(), "https://seerr.example.com/");
    server.set("home_users", &format!("app:{secret}")).await;
    let home = server.get(&mut robin, "/").await;
    assert_eq!(home.status, StatusCode::OK);
    assert!(!home.body.contains("secret.example.com"));
    // Visitors are only sent to apps open to everyone.
    server.set("home_visitors", &format!("app:{seerr}")).await;
    let mut visitor = Browser::default();
    assert_eq!(server.get(&mut visitor, "/").await.location(), "/login");
}

#[tokio::test]
async fn words_that_point_nowhere_fall_back() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    for word in [
        "https://evil.example",
        "page:999",
        "dashboard:999",
        "site:999",
        "app:999",
        "custom",
        "nonsense",
        "",
    ] {
        server.set("home_visitors", word).await;
        server.set("home_admins", word).await;
        assert_eq!(
            server.get(&mut visitor, "/").await.location(),
            "/login",
            "{word}"
        );
        let home = server.get(&mut admin, "/").await;
        assert_eq!(home.status, StatusCode::OK, "{word}");
        assert!(
            main_of(&home.body).contains("<div class=\"home\">"),
            "{word}"
        );
    }
}

#[tokio::test]
async fn bottleship_home_is_always_at_home_for_people_signed_in() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let family = server
        .add_dashboard(&mut admin, "Family", "signed_in")
        .await;
    server
        .set("home_admins", &format!("dashboard:{family}"))
        .await;
    assert_eq!(
        server.get(&mut admin, "/").await.location(),
        format!("/dashboard?id={family}")
    );
    let built_in = server.get(&mut admin, "/home").await;
    assert_eq!(built_in.status, StatusCode::OK);
    assert!(main_of(&built_in.body).contains("<div class=\"home\">"));
    // A visitor is sent to sign in, and brought back.
    let mut visitor = Browser::default();
    let sent = server.get(&mut visitor, "/home").await;
    assert_eq!(sent.location(), "/login?next=/home");
}

// ----- Bottleship Home (task 3) ---------------------------------------------

#[tokio::test]
async fn bottleship_home_shows_tiles_for_only_what_each_person_may_open() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(
            &mut admin,
            "Open notes",
            "open-notes",
            "everyone",
            false,
            "",
        )
        .await;
    server
        .page(
            &mut admin,
            "Admin notes",
            "admin-notes",
            "admins",
            false,
            "",
        )
        .await;
    server
        .page(
            &mut admin,
            "Draft notes",
            "draft-notes",
            "everyone",
            true,
            "",
        )
        .await;
    server
        .add_site(&mut admin, "open.bottleship.lan", "everyone")
        .await;
    server
        .add_site(&mut admin, "closed.bottleship.lan", "admins")
        .await;
    server
        .add_dashboard(&mut admin, "Family", "signed_in")
        .await;
    server.member(&mut admin, "robin").await;
    server.set("home_visitors", "builtin").await;

    let everything = server.get(&mut admin, "/").await;
    let main = main_of(&everything.body);
    for seen in [
        "Open notes",
        "Admin notes",
        "open.bottleship.lan",
        "closed.bottleship.lan",
        "Family",
        "<h2 id=\"home-pages\">Pages</h2>",
        "<h2 id=\"home-sites\">Subdomains</h2>",
        "<h2 id=\"home-dashboards\">Dashboards</h2>",
    ] {
        assert!(main.contains(seen), "admin should see {seen}: {main}");
    }
    assert!(!main.contains("Draft notes"), "{main}");
    assert!(!main.contains("Nothing here yet"), "{main}");

    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let robins = server.get(&mut robin, "/").await;
    let main = main_of(&robins.body);
    assert!(
        main.contains("Open notes") && main.contains("Family"),
        "{main}"
    );
    assert!(main.contains("open.bottleship.lan"), "{main}");
    assert!(!main.contains("Admin notes"), "{main}");
    assert!(!main.contains("closed.bottleship.lan"), "{main}");

    let mut visitor = Browser::default();
    let visitors = server.get(&mut visitor, "/").await;
    let main = main_of(&visitors.body);
    assert!(main.contains("Open notes"), "{main}");
    assert!(main.contains("open.bottleship.lan"), "{main}");
    assert!(!main.contains("Family"), "signed-in dashboard: {main}");
    assert!(!main.contains("Admin notes") && !main.contains("closed.bottleship.lan"));
}

#[tokio::test]
async fn tile_groups_can_be_switched_off() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(
            &mut admin,
            "Open notes",
            "open-notes",
            "everyone",
            false,
            "",
        )
        .await;
    server
        .add_dashboard(&mut admin, "Family", "signed_in")
        .await;
    server.set("home_tiles", "dashboards").await;
    let home = server.get(&mut admin, "/").await;
    let main = main_of(&home.body);
    assert!(main.contains("Family"), "{main}");
    assert!(!main.contains("Open notes"), "{main}");
    assert!(!main.contains("home-pages"), "{main}");
}

#[tokio::test]
async fn an_empty_home_says_so_and_points_only_admins_to_settings() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.member(&mut admin, "robin").await;
    let home = server.get(&mut admin, "/").await;
    let main = main_of(&home.body);
    assert!(main.contains("Nothing here yet"), "{main}");
    assert!(main.contains("href=\"/admin\""), "{main}");

    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let home = server.get(&mut robin, "/").await;
    let main = main_of(&home.body);
    assert!(main.contains("Nothing here yet"), "{main}");
    assert!(!main.contains("href=\"/admin\""), "{main}");
}

#[tokio::test]
async fn the_welcome_message_is_plain_text_with_its_line_breaks() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .set(
            "home_welcome",
            "Hello <b>family</b>\r\nsecond line\r\n\r\nNew paragraph",
        )
        .await;
    let home = server.get(&mut admin, "/").await;
    let main = main_of(&home.body);
    assert!(
        main.contains("<p>Hello &lt;b&gt;family&lt;/b&gt;<br>second line</p><p>New paragraph</p>"),
        "{main}"
    );
}

// ----- your own HTML at / (task 4; a page since #464) ------------------------

const OWN_HOME: &str = "<!doctype html><html><head><title>Mine</title><link rel=\"stylesheet\" href=\"css/home.css\"></head><body><h1>My own Home</h1><script>document.title = document.cookie;</script></body></html>";

impl Server {
    /// A page called Home (`/p/home`), open to everyone, that will show its
    /// own HTML full screen: what "Your own Home" is since #464. Its id.
    async fn home_page(&self, admin: &mut Browser) -> String {
        self.page(admin, "Home", "home", "everyone", false, "")
            .await
    }

    /// A new version of the page's HTML, shown full screen.
    async fn upload_home(&self, admin: &mut Browser, id: &str, name: &str, file: &[u8]) -> Answer {
        self.upload(
            admin,
            "/admin/page/html",
            &[
                Part::Text("id", id),
                Part::Text("shows", "full"),
                Part::Text("html", ""),
                Part::File("html_file", name, file),
            ],
        )
        .await
    }

    /// The folder the live version's files are served from, as `/` hands
    /// it to `browser`.
    async fn home_files(&self, browser: &mut Browser) -> String {
        let home = self.get(browser, "/").await;
        format!("/p-files/{}/", files_secret(&home.body))
    }
}

/// The sandbox every answer for a page's own HTML must carry: scripts
/// allowed, but never as Bottleship's own address.
fn assert_sandboxed(answer: &Answer) {
    let policy = answer.header("content-security-policy");
    let sandbox = policy.split(';').next().unwrap_or_default();
    assert!(sandbox.starts_with("sandbox "), "{policy}");
    assert!(sandbox.contains("allow-scripts"), "{policy}");
    assert!(!policy.contains("allow-same-origin"), "{policy}");
    assert_eq!(
        answer
            .headers
            .get_all("content-security-policy")
            .iter()
            .count(),
        1
    );
}

#[tokio::test]
async fn a_page_chosen_as_home_is_shown_full_page_and_sandboxed() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let site = zip(&[
        ("index.html", OWN_HOME.as_bytes()),
        ("css/home.css", b"h1 { color: teal; }"),
        (
            "picture.svg",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>",
        ),
    ]);
    let id = server.home_page(&mut admin).await;
    let uploaded = server.upload_home(&mut admin, &id, "home.zip", &site).await;
    assert!(
        uploaded.location().contains("notice=html_saved"),
        "{}",
        uploaded.body
    );
    server.set("home_admins", &format!("page:{id}")).await;
    server.set("home_visitors", &format!("page:{id}")).await;

    for browser in [&mut admin, &mut Browser::default()] {
        let home = server.get(browser, "/").await;
        assert_eq!(home.status, StatusCode::OK);
        assert_sandboxed(&home);
        assert!(home.body.contains("<h1>My own Home</h1>"), "{}", home.body);
        // Their page, with no Bottleship frame around it.
        assert!(!home.body.contains("site-header"), "{}", home.body);
        assert!(!home.body.contains("/static/bottleship.css"));
        // Its relative links find its files.
        assert!(home.body.contains("<head><base href=\"/p-files/"));
        assert_eq!(home.header("cache-control"), "no-store");
    }

    let mut visitor = Browser::default();
    let files = server.home_files(&mut visitor).await;
    let css_path = format!("{files}css/home.css");
    let css = server.get(&mut visitor, &css_path).await;
    assert_eq!(css.status, StatusCode::OK);
    assert_eq!(css.body, "h1 { color: teal; }");
    assert!(css.header("content-type").starts_with("text/css"));
    // Only the sandbox's own requests (Origin null) may read it from a script.
    assert_eq!(css.header("access-control-allow-origin"), "");
    let from_sandbox = server
        .send(
            &mut visitor,
            Method::GET,
            BOTTLESHIP,
            &css_path,
            &[("origin", "null"), ("sec-fetch-site", "cross-site")],
            Vec::new(),
        )
        .await;
    assert_eq!(from_sandbox.status, StatusCode::OK);
    assert_eq!(from_sandbox.header("access-control-allow-origin"), "null");
    let from_elsewhere = server
        .send(
            &mut visitor,
            Method::GET,
            BOTTLESHIP,
            &css_path,
            &[
                ("origin", "https://evil.example"),
                ("sec-fetch-site", "cross-site"),
            ],
            Vec::new(),
        )
        .await;
    assert_eq!(from_elsewhere.header("access-control-allow-origin"), "");
    // Bottleship's own pages never load them: refused, so a slipped-in
    // script tag could never run one as Bottleship.
    let from_bottleship = server
        .send(
            &mut visitor,
            Method::GET,
            BOTTLESHIP,
            &css_path,
            &[("sec-fetch-site", "same-origin")],
            Vec::new(),
        )
        .await;
    assert_ne!(from_bottleship.status, StatusCode::OK);
    assert_sandboxed(&from_bottleship);
    assert_sandboxed(&css);
    // An SVG opened on its own would run its script as Bottleship: sandboxed too.
    let svg = server
        .get(&mut visitor, &format!("{files}picture.svg"))
        .await;
    assert_eq!(svg.status, StatusCode::OK);
    assert_sandboxed(&svg);
    let front = server.get(&mut visitor, &files).await;
    assert!(front.body.contains("<h1>My own Home</h1>"));
    assert_sandboxed(&front);
}

#[tokio::test]
async fn page_files_refuse_tricks_and_every_answer_is_sandboxed() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    // A folder that was never handed out.
    let none = server
        .get(
            &mut visitor,
            "/p-files/00000000000000000000000000000000/index.html",
        )
        .await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);
    assert_sandboxed(&none);

    let id = server.home_page(&mut admin).await;
    server
        .upload_home(&mut admin, &id, "home.html", OWN_HOME.as_bytes())
        .await;
    server.set("home_visitors", &format!("page:{id}")).await;
    let files = server.home_files(&mut visitor).await;
    for trick in [
        "../admin",
        "%2e%2e/admin",
        "a/%2E%2E/index.html",
        "./index.html",
        "%zz",
        "missing.css",
        "index.html/",
    ] {
        let path = format!("{files}{trick}");
        let answer = server.get(&mut visitor, &path).await;
        assert_ne!(answer.status, StatusCode::OK, "{path}");
        assert!(!answer.body.contains("My own Home"), "{path}");
        assert_sandboxed(&answer);
    }
    let file = server
        .get(&mut visitor, &format!("{files}index.html"))
        .await;
    assert_eq!(file.status, StatusCode::OK);
    assert_sandboxed(&file);
    // Even a form sent to a file address is sandboxed (and refused).
    let posted = server
        .send(
            &mut visitor,
            Method::POST,
            BOTTLESHIP,
            &format!("{files}index.html"),
            &[("origin", "null")],
            Vec::new(),
        )
        .await;
    assert_ne!(posted.status, StatusCode::OK);
    assert_sandboxed(&posted);
}

#[tokio::test]
async fn forms_from_a_pages_own_html_are_refused() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server.home_page(&mut admin).await;
    server
        .upload_home(&mut admin, &id, "home.html", OWN_HOME.as_bytes())
        .await;
    server.set("home_admins", &format!("page:{id}")).await;
    // What a browser sends for a form on a sandboxed page: Origin null, or
    // Sec-Fetch-Site cross-site. Neither may change anything.
    for headers in [
        vec![("origin", "null")],
        vec![("sec-fetch-site", "cross-site"), ("origin", "null")],
    ] {
        let mut with_type = headers.clone();
        with_type.push(("content-type", "application/x-www-form-urlencoded"));
        let sent = server
            .send(
                &mut admin,
                Method::POST,
                BOTTLESHIP,
                "/admin/landing",
                &with_type,
                b"home_admins=".to_vec(),
            )
            .await;
        assert_eq!(
            sent.status,
            StatusCode::FORBIDDEN,
            "{headers:?}: {}",
            sent.body
        );
    }
    // The setting is unchanged.
    let home = server.get(&mut admin, "/").await;
    assert!(home.body.contains("My own Home"));
}

#[tokio::test]
async fn a_pages_html_keeps_versions_and_goes_back_with_one_button() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server.home_page(&mut admin).await;
    server.set("home_admins", &format!("page:{id}")).await;
    // No HTML yet: the page's text.
    let home = server.get(&mut admin, "/").await;
    assert!(home.body.contains("Some words."), "{}", home.body);

    server
        .upload_home(&mut admin, &id, "first.html", b"<p>first</p>")
        .await;
    server
        .upload_home(&mut admin, &id, "second.html", b"<p>second</p>")
        .await;
    assert!(server.get(&mut admin, "/").await.body.contains("second"));

    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(editor.body.contains("first.html") && editor.body.contains("second.html"));
    let first: i64 = server
        .db
        .call(|db| {
            db.query_row("SELECT id FROM page_versions WHERE number = 1", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    let back = server
        .post(
            &mut admin,
            "/admin/page/html/version",
            &format!("id={id}&version={first}"),
        )
        .await;
    assert!(
        back.location().contains("notice=html_switched"),
        "{}",
        back.body
    );
    let home = server.get(&mut admin, "/").await;
    assert!(home.body.contains("first") && !home.body.contains("second"));

    // Only the newest five are kept.
    for number in 3..=8 {
        server
            .upload_home(
                &mut admin,
                &id,
                &format!("v{number}.html"),
                format!("<p>v{number}</p>").as_bytes(),
            )
            .await;
    }
    let kept: i64 = server
        .db
        .call(|db| db.query_row("SELECT COUNT(*) FROM page_versions", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(kept, 5);

    // A file that isn't a page or a zip is turned down, and nothing changes.
    let refused = server
        .upload_home(&mut admin, &id, "notes.txt", b"just words")
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.body.contains("html_file"), "{}", refused.body);
    assert!(server.get(&mut admin, "/").await.body.contains("v8"));
}

#[tokio::test]
async fn deleting_a_website_keeps_files_a_page_shares_with_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let same = b"<p>shared words</p>";
    let site = server
        .add_blog(&mut admin, "blog.bottleship.lan", &[("index.html", same)])
        .await;
    let id = server.home_page(&mut admin).await;
    server.upload_home(&mut admin, &id, "home.html", same).await;
    server.set("home_visitors", &format!("page:{id}")).await;
    let deleted = server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/delete",
            &format!("id={site}"),
        )
        .await;
    assert_eq!(deleted.status, StatusCode::SEE_OTHER, "{}", deleted.body);
    let mut visitor = Browser::default();
    let files = server.home_files(&mut visitor).await;
    let file = server
        .get(&mut visitor, &format!("{files}index.html"))
        .await;
    assert_eq!(file.status, StatusCode::OK);
    assert_eq!(file.body, "<p>shared words</p>");
}

#[tokio::test]
async fn only_admins_may_upload_a_pages_html() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server.home_page(&mut admin).await;
    server.member(&mut admin, "robin").await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let tried = server
        .upload_home(&mut robin, &id, "home.html", OWN_HOME.as_bytes())
        .await;
    assert!(
        tried
            .headers
            .get("location")
            .is_none_or(|to| !to.to_str().unwrap().contains("html_saved")),
        "{:?}",
        tried.status
    );
    let versions: i64 = server
        .db
        .call(|db| db.query_row("SELECT COUNT(*) FROM page_versions", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(versions, 0);
}

#[tokio::test]
async fn an_uploaded_own_home_moves_over_as_a_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    // A page already called "home": the moved one gets the next name.
    server
        .page(&mut admin, "Old", "home", "everyone", false, "")
        .await;
    // An own Home as 0.0.1 kept it: two versions, the first live, chosen
    // for visitors and admins; its file is in the store.
    let page = b"<!doctype html><title>Mine</title><link rel=stylesheet href=https://cdn.example.net/a.css><h1>Moved over</h1>";
    let upload = server
        .add_blog(&mut admin, "blog.bottleship.lan", &[("index.html", page)])
        .await;
    server
        .db
        .call(move |db| {
            let hash: Vec<u8> = db.query_row(
                "SELECT f.hash FROM site_files f JOIN sites s ON s.live_version = f.version_id
                 WHERE s.id = ?1",
                [upload.parse::<i64>().unwrap()],
                |row| row.get(0),
            )?;
            db.execute_batch(
                "INSERT INTO home_versions (id, hub_site_id, number, uploaded_at, uploaded_by,
                                            file_name, file_count, total_bytes)
                 VALUES (1, 1, 1, 100, 'Sam', 'home.html', 1, 10),
                        (2, 1, 2, 200, 'Sam', 'newer.html', 1, 10);
                 INSERT OR REPLACE INTO home_live (hub_site_id, version_id) VALUES (1, 1);",
            )?;
            for version in [1, 2] {
                db.execute(
                    "INSERT INTO home_files (version_id, path, hash) VALUES (?1, 'index.html', ?2)",
                    (version, &hash),
                )?;
            }
            db.execute("UPDATE outside_upgrade SET done_at = NULL WHERE id = 1", [])?;
            Ok(())
        })
        .await
        .unwrap();
    server.set("home_visitors", "custom").await;
    server.set("home_admins", "custom").await;
    server.set("home_users", "builtin").await;

    let sites = bottleship::sites::Sites::new(server.db.clone());
    let moved = sites.move_own_homes_to_pages(now()).await.unwrap();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].slug, "own-home");
    assert_eq!(sites.allow_what_uploads_use(now()).await.unwrap(), 2);
    // Nothing left to move the second time.
    assert!(
        sites
            .move_own_homes_to_pages(now())
            .await
            .unwrap()
            .is_empty()
    );

    // `/` shows it, full screen and sandboxed, to visitors (it was theirs,
    // so the page is open to everyone).
    let home = server.get(&mut visitor, "/").await;
    assert_sandboxed(&home);
    assert!(home.body.contains("<h1>Moved over</h1>"), "{}", home.body);
    assert!(
        home.header("content-security-policy")
            .contains("https://cdn.example.net")
    );
    let page_view = server.get(&mut visitor, "/p/own-home").await;
    assert!(page_view.body.contains("<h1>Moved over</h1>"));
    // Its versions came along, the first still live.
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={}", moved[0].page))
        .await;
    assert!(editor.body.contains("newer.html") && editor.body.contains("home.html"));
    assert!(
        editor.body.contains("value=\"full\" checked"),
        "{}",
        editor.body
    );
    // The Homepage screen picks the page; nobody is told about an upload
    // that isn't there any more.
    let screen = server.get(&mut admin, "/admin/landing").await;
    assert!(
        screen
            .body
            .contains(&format!("value=\"page:{}\" selected", moved[0].page)),
        "{}",
        screen.body
    );
    assert!(!screen.body.contains("home_file"));
    let told: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM notifications WHERE kind = 'own_home_moved'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert!(told >= 1);
}

// ----- Settings -> Homepage (task 5) ----------------------------------------

#[tokio::test]
async fn the_homepage_screen_saves_a_choice_for_each_audience() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let family = server
        .add_dashboard(&mut admin, "Family", "signed_in")
        .await;
    let open = server
        .page(
            &mut admin,
            "Open notes",
            "open-notes",
            "everyone",
            false,
            "",
        )
        .await;
    let screen = server.get(&mut admin, "/admin/landing").await;
    assert_eq!(screen.status, StatusCode::OK);
    let main = main_of(&screen.body);
    for name in [
        "home_visitors",
        "home_users",
        "home_power_users",
        "home_super_users",
        "home_admins",
    ] {
        assert!(main.contains(&format!("name=\"{name}\"")), "{name}: {main}");
    }
    // No landing page yet: visitors get the sign-in screen.
    assert!(
        main.contains("name=\"landing\" value=\"off\" checked"),
        "{main}"
    );
    // Your own HTML is on the page itself: no go-to-Pages sentence (#524).
    assert!(!main.contains("Your own Home"));
    assert!(main.contains("id=\"build-your-own\"") && main.contains("name=\"html_file\""));
    assert!(main.contains("href=\"/admin/landing/ai-rules\""));

    let saved = server
        .post(
            &mut admin,
            "/admin/landing",
            &format!(
                "home_visitors=page%3A{open}&home_users=dashboard%3A{family}&home_power_users=builtin\
                 &home_super_users=builtin&home_admins=builtin\
                 &home_welcome=Hello+there&home_tiles=pages&home_tiles=apps"
            ),
        )
        .await;
    assert_eq!(
        saved.location(),
        "/admin/landing?notice=saved",
        "{}",
        saved.body
    );
    let settings = server.auth.home_settings().await.unwrap();
    assert_eq!(settings.visitors, format!("page:{open}"));
    assert_eq!(settings.users, format!("dashboard:{family}"));
    assert_eq!(settings.welcome, "Hello there");
    assert_eq!(settings.tiles, "apps,pages");

    // Tampered and wrong-audience values become each audience's default.
    let saved = server
        .post(
            &mut admin,
            "/admin/landing",
            &format!(
                "home_visitors=dashboard%3A{family}&home_users=signin&home_power_users=page%3A99999\
                 &home_super_users=https%3A%2F%2Fevil.example&home_admins=site%3A-1&home_welcome="
            ),
        )
        .await;
    assert_eq!(saved.location(), "/admin/landing?notice=saved");
    let settings = server.auth.home_settings().await.unwrap();
    assert_eq!(settings.visitors, "signin");
    for word in [
        &settings.users,
        &settings.power_users,
        &settings.super_users,
        &settings.admins,
    ] {
        assert_eq!(word, "builtin");
    }
    assert_eq!(settings.tiles, "");
}

#[tokio::test]
async fn each_part_of_the_screen_changes_only_its_own_choices() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let family = server
        .add_dashboard(&mut admin, "Family", "signed_in")
        .await;
    server.set("home_welcome", "Kept words").await;
    let homepage = format!(
        "part=homepage&home_users=dashboard%3A{family}&home_power_users=builtin\
         &home_super_users=builtin&home_admins=builtin&home_visitors=builtin"
    );
    let saved = server.post(&mut admin, "/admin/landing", &homepage).await;
    assert_eq!(saved.location(), "/admin/landing?notice=saved");
    let settings = server.auth.home_settings().await.unwrap();
    assert_eq!(settings.users, format!("dashboard:{family}"));
    assert_eq!(settings.visitors, "signin", "not the homepage's to change");
    assert_eq!(settings.welcome, "Kept words");

    // Landing page on, then off: nobody's homepage moves.
    for (sent, visitors) in [
        ("part=landing&landing=on&home_visitors=builtin", "builtin"),
        ("part=landing&landing=on&home_visitors=signin", "builtin"),
        ("part=landing&landing=off&home_visitors=builtin", "signin"),
    ] {
        server.post(&mut admin, "/admin/landing", sent).await;
        let settings = server.auth.home_settings().await.unwrap();
        assert_eq!(settings.visitors, visitors, "{sent}");
        assert_eq!(settings.users, format!("dashboard:{family}"), "{sent}");
    }

    server
        .post(
            &mut admin,
            "/admin/landing",
            "part=builtin&home_welcome=New+words&home_tiles=apps",
        )
        .await;
    let settings = server.auth.home_settings().await.unwrap();
    assert_eq!(settings.welcome, "New words");
    assert_eq!(settings.tiles, "apps");
    assert_eq!(settings.users, format!("dashboard:{family}"));
}

#[tokio::test]
async fn home_asks_an_admin_for_a_homepage_until_one_is_saved() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.member(&mut admin, "robin").await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;

    let own = server.get(&mut admin, "/").await;
    assert!(own.body.contains("This is your homepage"), "{}", own.body);
    // No dashboard yet: the button leads to where one is made.
    assert!(own.body.contains("Make a dashboard first"), "{}", own.body);
    let theirs = server.get(&mut robin, "/").await;
    assert!(!theirs.body.contains("This is your homepage"));
    server
        .add_dashboard(&mut admin, "Family", "signed_in")
        .await;
    let own = server.get(&mut admin, "/").await;
    assert!(own.body.contains("Choose a dashboard"), "{}", own.body);
    assert!(!own.body.contains("Make a dashboard first"), "{}", own.body);

    // A site that wrote its welcome before has chosen already.
    server.set("home_welcome", "Ours.").await;
    let own = server.get(&mut admin, "/").await;
    assert!(!own.body.contains("This is your homepage"), "{}", own.body);
    server.set("home_welcome", "").await;

    // Saving the landing page is not a homepage choice.
    server
        .post(&mut admin, "/admin/landing", "part=landing&landing=off")
        .await;
    let own = server.get(&mut admin, "/").await;
    assert!(own.body.contains("This is your homepage"), "{}", own.body);

    // Keeping what is there is one.
    server
        .post(
            &mut admin,
            "/admin/landing",
            "part=homepage&home_users=builtin&home_power_users=builtin\
             &home_super_users=builtin&home_admins=builtin",
        )
        .await;
    let own = server.get(&mut admin, "/").await;
    assert!(!own.body.contains("This is your homepage"), "{}", own.body);
}

#[tokio::test]
async fn a_ready_made_landing_page_is_made_chosen_and_does_not_list_itself() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let made = server
        .post(&mut admin, "/admin/landing/make", "page=information")
        .await;
    assert_eq!(
        made.location(),
        "/admin/landing?notice=page_made#landing",
        "{}",
        made.body
    );
    let settings = server.auth.home_settings().await.unwrap();
    let id: i64 = settings
        .visitors
        .strip_prefix("page:")
        .unwrap()
        .parse()
        .unwrap();
    let slug: String = server
        .db
        .call(move |db| {
            db.query_row("SELECT slug FROM pages WHERE id = ?1", [id], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    let mut visitor = Browser::default();
    let files = server.home_files(&mut visitor).await;
    let shown = server
        .get(&mut visitor, &format!("{files}index.html"))
        .await;
    assert_eq!(shown.status, StatusCode::OK);
    assert!(
        !shown.body.contains(&format!("href=\"/p/{slug}\"")),
        "{}",
        shown.body
    );

    // Anything else makes nothing.
    let other = server
        .post(&mut admin, "/admin/landing/make", "page=other")
        .await;
    assert_eq!(other.location(), "/admin/landing");
}

#[tokio::test]
async fn a_second_ready_made_page_does_not_list_the_first() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for _ in 0..2 {
        let made = server
            .post(&mut admin, "/admin/landing/make", "page=information")
            .await;
        assert_eq!(made.location(), "/admin/landing?notice=page_made#landing");
    }
    let first: String = server
        .db
        .call(|db| {
            db.query_row("SELECT slug FROM pages ORDER BY id LIMIT 1", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    let mut visitor = Browser::default();
    let files = server.home_files(&mut visitor).await;
    let shown = server
        .get(&mut visitor, &format!("{files}index.html"))
        .await;
    assert_eq!(shown.status, StatusCode::OK);
    assert!(
        !shown.body.contains(&format!("href=\"/p/{first}\"")),
        "{}",
        shown.body
    );
}

#[tokio::test]
async fn a_refused_file_leaves_no_page_and_says_so_in_its_part() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for (audience, location, part, next) in [
        (
            "home_visitors",
            "/admin/landing?notice=html_refused&at=landing#landing",
            "id=\"landing\"",
            "id=\"homepage\"",
        ),
        (
            "home_signed_in",
            "/admin/landing?notice=html_refused#build-your-own",
            "id=\"build-your-own\"",
            "id=\"group-homes\"",
        ),
    ] {
        let refused = server
            .upload(
                &mut admin,
                "/admin/landing/html",
                &[
                    Part::Text("audience", audience),
                    Part::File("html_file", "pages.zip", b"not a zip"),
                ],
            )
            .await;
        assert_eq!(refused.location(), location, "{}", refused.body);
        let pages: i64 = server
            .db
            .call(|db| db.query_row("SELECT COUNT(*) FROM pages", [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(pages, 0);
        let screen = server
            .get(&mut admin, location.split('#').next().unwrap())
            .await;
        let main = main_of(&screen.body);
        let said = main.find("That file couldn't be used").unwrap();
        assert!(main.find(part).unwrap() < said, "{main}");
        assert!(said < main.find(next).unwrap(), "{main}");
    }
}

#[tokio::test]
async fn one_upload_can_be_everyones_homepage() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let made = server
        .upload(
            &mut admin,
            "/admin/landing/html",
            &[
                Part::Text("audience", "home_signed_in"),
                Part::File("html_file", "index.html", b"<!doctype html><h1>Ours</h1>"),
            ],
        )
        .await;
    assert_eq!(
        made.location(),
        "/admin/landing?notice=html_made#build-your-own",
        "{}",
        made.body
    );
    let settings = server.auth.home_settings().await.unwrap();
    for word in [
        &settings.users,
        &settings.power_users,
        &settings.super_users,
        &settings.admins,
    ] {
        assert_eq!(*word, settings.users);
        assert!(word.starts_with("page:"), "{word}");
    }
    assert_eq!(settings.visitors, "signin");
}

#[tokio::test]
async fn the_homepage_screen_offers_visitors_only_what_is_open_to_everyone_and_warns() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let open = server
        .page(
            &mut admin,
            "Open notes",
            "open-notes",
            "everyone",
            false,
            "",
        )
        .await;
    let closed = server
        .page(
            &mut admin,
            "Admin notes",
            "admin-notes",
            "admins",
            false,
            "",
        )
        .await;
    let screen = server.get(&mut admin, "/admin/landing").await;
    let main = main_of(&screen.body);
    let visitors = &main[main.find("name=\"home_visitors\"").unwrap()..];
    let visitors = &visitors[..visitors.find("</select>").unwrap()];
    assert!(visitors.contains(&format!("page:{open}")), "{visitors}");
    assert!(!visitors.contains(&format!("page:{closed}")), "{visitors}");
    assert!(!visitors.contains("dashboard:"), "{visitors}");
    let admins = &main[main.find("name=\"home_admins\"").unwrap()..];
    let admins = &admins[..admins.find("</select>").unwrap()];
    assert!(admins.contains(&format!("page:{closed}")), "{admins}");
    assert!(!admins.contains("value=\"signin\""), "{admins}");
    assert!(!main.contains("Can't be shown"), "{main}");

    // A page that is gone: a warning for that row.
    server.set("home_admins", "page:999").await;
    let screen = server.get(&mut admin, "/admin/landing").await;
    let main = main_of(&screen.body);
    assert!(main.contains("home_admins-warning"), "{main}");
    assert!(
        main.contains("Until then they get Bottleship Home"),
        "{main}"
    );
}

#[tokio::test]
async fn a_welcome_message_too_long_is_turned_down_and_kept_in_the_box() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let long = "a".repeat(2001);
    let sent = server
        .post(
            &mut admin,
            "/admin/landing",
            &format!("home_admins=builtin&home_welcome={long}&home_tiles=apps"),
        )
        .await;
    assert_eq!(sent.status, StatusCode::OK);
    assert!(sent.body.contains("too long"), "{}", sent.body);
    assert!(sent.body.contains(&long));
    assert_eq!(server.auth.home_settings().await.unwrap().welcome, "");
}

#[tokio::test]
async fn a_full_screen_page_never_learns_the_address_someone_came_from() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server.home_page(&mut admin).await;
    server
        .upload_home(&mut admin, &id, "home.html", OWN_HOME.as_bytes())
        .await;
    server.set("home_visitors", &format!("page:{id}")).await;
    let mut visitor = Browser::default();
    let files = server.home_files(&mut visitor).await;
    let file = format!("{files}index.html");
    // Pages with a code in their address pass on only Bottleship's address.
    for page in [
        "/join?code=ABCD",
        "/login/reset?code=abc",
        "/email/confirm?code=abc",
    ] {
        let answer = server.get(&mut visitor, page).await;
        assert_eq!(answer.header("referrer-policy"), "strict-origin", "{page}");
    }
    // Every other page: only ever to Bottleship itself.
    assert_eq!(
        server
            .get(&mut visitor, "/login")
            .await
            .header("referrer-policy"),
        "same-origin"
    );
    // A browser that still says where it came from is sent on once, with
    // "no referrer", before the page is shown.
    for (path, to) in [
        ("/", "/"),
        ("/p/home", "/p/home"),
        (file.as_str(), file.as_str()),
    ] {
        let came = server
            .send(
                &mut visitor,
                Method::GET,
                BOTTLESHIP,
                path,
                &[("referer", "http://bottleship.lan:8585/login/reset?code=abc")],
                Vec::new(),
            )
            .await;
        assert_eq!(came.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(came.location(), to);
        assert_eq!(came.header("referrer-policy"), "no-referrer");
        assert!(!came.body.contains("My own Home"));
        if path.starts_with("/p-files/") {
            assert_sandboxed(&came);
        }
    }
    // Only an address, or nothing: shown straight away.
    for referer in ["http://bottleship.lan:8585/", "https://search.example"] {
        let came = server
            .send(
                &mut visitor,
                Method::GET,
                BOTTLESHIP,
                "/",
                &[("referer", referer)],
                Vec::new(),
            )
            .await;
        assert_eq!(came.status, StatusCode::OK, "{referer}");
        assert!(came.body.contains("My own Home"));
    }
}

// ----- deleted choices (2026-11-12 build review) ----------------------------

#[tokio::test]
async fn a_deleted_page_is_forgotten_so_a_new_one_with_its_number_never_becomes_home() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let old = server
        .page(&mut admin, "Old notes", "old-notes", "everyone", false, "")
        .await;
    server.set("home_visitors", &format!("page:{old}")).await;
    server.set("home_admins", &format!("page:{old}")).await;
    let deleted = server
        .post(&mut admin, "/admin/pages/delete", &format!("id={old}"))
        .await;
    assert_eq!(deleted.status, StatusCode::SEE_OTHER, "{}", deleted.body);
    let settings = server.auth.home_settings().await.unwrap();
    assert_eq!(settings.visitors, "signin");
    assert_eq!(settings.admins, "builtin");
    // The next page gets the same number, and is nobody's Home.
    let new = server
        .page(&mut admin, "New notes", "new-notes", "everyone", false, "")
        .await;
    assert_eq!(new, old);
    let mut visitor = Browser::default();
    assert_eq!(server.get(&mut visitor, "/").await.location(), "/login");
}

#[tokio::test]
async fn the_account_page_shows_the_rank_people_know() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;
    server.rank(&mut admin, 2, "power_user").await;
    let page = server.get(&mut robin, "/account").await;
    assert!(
        main_of(&page.body).contains("<dd>Power User</dd>"),
        "{}",
        main_of(&page.body)
    );
    let page = server.get(&mut admin, "/account").await;
    assert!(main_of(&page.body).contains("<dd>Admin</dd>"));
    // Home network: the admin may turn two-factor off (when it is on).
}

/// Every theme draws apps with no picture as a coloured letter, and a
/// well-known app has its own colour (#323; 2026-11-26). High contrast
/// keeps the plain icon.
#[tokio::test]
async fn apps_get_their_colour_in_every_theme_but_high_contrast() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .app("Jellyfin", "jellyfin.example.com", "signed_in")
        .await;
    server
        .app("Home Assistant", "ha.example.com", "signed_in")
        .await;
    server.member(&mut admin, "robin").await;
    // The admin applies Default offline (online needs two-factor); Home
    // lists apps only online, where Robin, a member, looks at it.
    let theme = "standard";
    let applied = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", theme),
                Part::Text("accent", ""),
                Part::Text("font", "theme"),
                Part::Text("corners", "theme"),
            ],
        )
        .await;
    assert_eq!(
        applied
            .headers
            .get("location")
            .and_then(|v| v.to_str().ok()),
        Some("/admin/look?notice=applied"),
        "{theme} {}: {}",
        applied.status,
        applied
            .body
            .split("<main")
            .nth(1)
            .unwrap_or("")
            .chars()
            .take(900)
            .collect::<String>()
    );
    server.go_online().await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let home = server.get(&mut robin, "/").await;
    assert_eq!(home.status, StatusCode::OK, "{theme}");
    assert!(
        home.body.contains("letter-icon tint-violet"),
        "{theme}: {}",
        home.body
    );
    assert!(home.body.contains("letter-icon tint-sky"), "{theme}");
    server.go_offline().await;
    // High contrast is Robin's own switch: plain icons, in any theme.
    server.go_online().await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let saved = server
        .post(&mut robin, "/account/look", "look=high_contrast")
        .await;
    assert_eq!(saved.location(), "/account?notice=look_saved#look-heading");
    let home = server.get(&mut robin, "/").await;
    assert!(home.body.contains("jellyfin.example.com"), "{}", home.body);
    assert!(!home.body.contains("letter-icon"), "{}", home.body);
}

/// The admin's overview (#323): Home is for everyone, the overview with the
/// server, uptime and activity is for admins, on Dashboards (2026-11-26:
/// the dashboard is for that, and for admins only).
#[tokio::test]
async fn the_overview_on_dashboards_is_for_admins_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .app("Jellyfin", "jelly.example.com", "signed_in")
        .await;
    server
        .app("Immich", "photos.example.com", "signed_in")
        .await;
    server
        .db
        .call(|db| {
            let at = now();
            db.execute(
                "INSERT INTO machines (id, name, made_at, paired_at, last_seen)
                 VALUES ('abcdef1234', 'Basement box', ?1, ?1, ?1)",
                [at],
            )?;
            db.execute(
                "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures)
                 VALUES ('abcdef1234', ?1, 34.0, 61, 100, 0.5, 90000, '[]', '[]')",
                [at],
            )?;
            db.execute(
                "INSERT INTO monitors (address, name, up, seen_at) VALUES ('https://jelly.example.com', 'Jellyfin', 0, ?1)",
                [at],
            )?;
            db.execute(
                "INSERT INTO monitors (address, name, up, seen_at) VALUES ('https://photos.example.com', 'Immich', 1, ?1)",
                [at],
            )?;
            db.execute(
                "INSERT INTO uptime_days (address, day, checks, ups, total_ms) VALUES ('https://jelly.example.com', ?1, 100, 60, 2000)",
                [at / 86_400],
            )?;
            db.execute("UPDATE sessions SET passed_second_step = 1", [])
        })
        .await
        .unwrap();

    let seen = server.get(&mut admin, "/dashboards").await;
    assert_eq!(seen.status, StatusCode::OK);
    let main = main_of(&seen.body);
    for card in [
        "id=\"overview-title\"",
        "id=\"home-machine\"",
        "id=\"home-uptime\"",
        "id=\"home-activity\"",
        "Basement box",
        "Jellyfin",
        "Immich",
    ] {
        assert!(main.contains(card), "{card}: {main}");
    }
    // Something down is said in words, red, with the way to see which.
    assert!(main.contains("overview-line is-problem"), "{main}");
    assert!(main.contains("1 not answering"), "{main}");
    assert!(main.contains("href=\"/admin/monitor\""), "{main}");
    // Each box's title opens its page.
    for page in ["/admin/machines", "/admin/activity"] {
        assert!(main.contains(&format!("href=\"{page}\"")), "{page}");
    }

    // Everything answering: the line says so, in no problem colour.
    server
        .db
        .call(|db| db.execute("UPDATE monitors SET up = 1", []))
        .await
        .unwrap();
    let fine = server.get(&mut admin, "/dashboards").await;
    assert!(fine.body.contains("all reachable"), "{}", fine.body);
    assert!(!fine.body.contains("is-problem"));

    // Members never see it, in any form.
    let mut robin = server.member(&mut admin, "Robin").await;
    let theirs = server.get(&mut robin, "/dashboards").await;
    assert_eq!(theirs.status, StatusCode::OK);
    for kept in [
        "overview-title",
        "home-machine",
        "home-uptime",
        "home-activity",
        "Basement box",
        "Make a dashboard",
    ] {
        assert!(!theirs.body.contains(kept), "{kept}");
    }

    // Nor do visitors.
    let mut visitor = Browser::default();
    let theirs = server.get(&mut visitor, "/dashboards").await;
    assert!(!theirs.body.contains("overview-title"));
}

/// With nothing set up, each box says what to set up and links there.
#[tokio::test]
async fn the_overview_leads_somewhere_when_nothing_is_set_up() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    // A password alone: the server box says why it is empty, as the
    // Hosts page would ask for a second step.
    let plain = server.get(&mut admin, "/dashboards").await;
    let main = main_of(&plain.body);
    assert!(main.contains("id=\"overview-title\""), "{main}");
    assert!(main.contains("Sign in with two-factor"), "{main}");
    assert!(main.contains("Add a status check"), "{main}");
    assert!(main.contains("href=\"/admin/uptime\""), "{main}");
    assert!(main.contains("Make a dashboard"), "{main}");
    assert!(main.contains("href=\"/admin/dashboards\""), "{main}");
    // No services watched: no line claiming all is well.
    assert!(!main.contains("all reachable"), "{main}");

    server
        .db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 1", []))
        .await
        .unwrap();
    let full = server.get(&mut admin, "/dashboards").await;
    let main = main_of(&full.body);
    assert!(main.contains("Pair a host"), "{main}");
    assert!(main.contains("href=\"/admin/machines#add\""), "{main}");

    // A machine that went quiet is said to be quiet, not shown as fine.
    server
        .db
        .call(|db| {
            let at = now() - 3600;
            db.execute(
                "INSERT INTO machines (id, name, made_at, paired_at, last_seen, ghostship_key)
                 VALUES ('abcdef1234', 'Basement box', ?1, ?1, ?1, randomblob(32))",
                [at],
            )?;
            db.execute(
                "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures)
                 VALUES ('abcdef1234', ?1, 34.0, 61, 100, 0.5, 90000, '[]', '[]')",
                [at],
            )
        })
        .await
        .unwrap();
    let quiet = server.get(&mut admin, "/dashboards").await;
    let main = main_of(&quiet.body);
    assert!(main.contains("No host has sent a reading"), "{main}");
    assert!(!main.contains("Basement box"), "{main}");
    assert!(!main.contains("Pair a host"), "{main}");
}

/// Stage 3: the "Pair a host" card on Overview, once, with "Not now" that
/// puts it away for that admin for good; Settings → Host settings keeps it while
/// nothing is paired, a machine added but never paired included.
#[tokio::test]
async fn overview_shows_the_card_with_not_now_and_it_never_returns() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 1", []))
        .await
        .unwrap();
    let card = "Manage your hosts and containers";
    let seen = server.get(&mut admin, "/dashboards").await;
    let main = main_of(&seen.body);
    assert!(main.contains(card), "{main}");
    assert!(main.contains("Not now"), "{main}");
    assert!(
        main.contains("aria-labelledby=\"pair-card-heading\""),
        "{main}"
    );
    let settings = server.get(&mut admin, "/admin/machines").await;
    assert!(settings.body.contains(card));
    assert!(!main_of(&settings.body).contains("Not now"));

    let hidden = server
        .post(&mut admin, "/admin/machines/card/hide", "")
        .await;
    assert_eq!(hidden.location(), "/dashboards?all=1");
    let seen = server.get(&mut admin, "/dashboards").await;
    assert!(!seen.body.contains(card), "{}", seen.body);
    // Settings → Host settings keeps it while nothing is paired.
    let settings = server.get(&mut admin, "/admin/machines").await;
    assert!(settings.body.contains(card));

    // Paired, then removed again: still away on Overview.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO machines (id, name, made_at, paired_at, ghostship_key)
                 VALUES ('abcdef1234', 'Basement box', 1, 1, randomblob(32))",
                [],
            )?;
            db.execute("DELETE FROM machines", [])
        })
        .await
        .unwrap();
    let seen = server.get(&mut admin, "/dashboards").await;
    assert!(!seen.body.contains(card));
    // Added but never paired: the card stays on Settings → Host settings.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO machines (id, name, made_at) VALUES ('abcdef5678', 'New box', 1)",
                [],
            )
        })
        .await
        .unwrap();
    let settings = server.get(&mut admin, "/admin/machines").await;
    assert!(settings.body.contains(card));
    assert!(settings.body.contains("New box"));
}

// ----- a page's own HTML (#464) ---------------------------------------------

impl Server {
    async fn page_html(&self, admin: &mut Browser, id: &str, parts: &[Part<'_>]) -> Answer {
        let mut all = vec![Part::Text("id", id)];
        for part in parts {
            all.push(match part {
                Part::Text(name, value) => Part::Text(name, value),
                Part::File(name, file_name, data) => Part::File(name, file_name, data),
            });
        }
        self.upload(admin, "/admin/page/html", &all).await
    }
}

/// The secret folder a page's frame or base line points at.
fn files_secret(body: &str) -> String {
    let at = body.find("/p-files/").expect("a /p-files/ address") + "/p-files/".len();
    body[at..at + 32].to_string()
}

#[tokio::test]
async fn a_page_shows_its_own_html_framed_or_full_screen_and_always_sandboxed() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    let id = server
        .page(&mut admin, "Mine", "mine", "everyone", false, "")
        .await;

    // Nothing pasted yet: it can't show HTML, and says so.
    let refused = server
        .page_html(&mut admin, &id, &[Part::Text("shows", "framed")])
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(
        refused.body.contains("Paste or upload your HTML first"),
        "{}",
        refused.body
    );
    assert!(
        server
            .get(&mut visitor, "/p/mine")
            .await
            .body
            .contains("Some words.")
    );

    // Pasted, inside the site's menu: a sandboxed frame.
    let saved = server
        .page_html(
            &mut admin,
            &id,
            &[Part::Text("shows", "framed"), Part::Text("html", OWN_HOME)],
        )
        .await;
    assert_eq!(
        saved.location(),
        format!("/admin/page?id={id}&notice=html_saved#page-html"),
        "{}",
        saved.body
    );
    let framed = server.get(&mut visitor, "/p/mine").await;
    assert_eq!(framed.status, StatusCode::OK);
    assert!(!framed.body.contains("Some words."));
    assert!(
        framed.body.contains("<iframe class=\"page-html\""),
        "{}",
        framed.body
    );
    assert!(
        framed.body.contains("sandbox=\"allow-scripts"),
        "{}",
        framed.body
    );
    assert!(!framed.body.contains("allow-same-origin"));
    let policy = framed.header("content-security-policy");
    assert!(policy.contains("frame-src 'self'"), "{policy}");
    assert!(!policy.starts_with("sandbox"), "{policy}");
    let secret = files_secret(&framed.body);

    // Its files: sandboxed, framed by Bottleship only, nothing from outside.
    let file = server
        .send(
            &mut visitor,
            Method::GET,
            BOTTLESHIP,
            &format!("/p-files/{secret}/"),
            &[
                ("sec-fetch-site", "same-origin"),
                ("sec-fetch-dest", "iframe"),
            ],
            Vec::new(),
        )
        .await;
    assert_eq!(file.status, StatusCode::OK, "{}", file.body);
    assert!(file.body.contains("<h1>My own Home</h1>"));
    assert_sandboxed(&file);
    assert_eq!(file.header("x-frame-options"), "SAMEORIGIN");
    let policy = file.header("content-security-policy");
    assert!(policy.contains("frame-ancestors 'self'"), "{policy}");
    assert!(
        !policy
            .replace("form-action 'self' https:", "")
            .contains("https:"),
        "{policy}"
    );
    // Loaded by Bottleship's own page as anything but a frame: refused.
    let script = server
        .send(
            &mut visitor,
            Method::GET,
            BOTTLESHIP,
            &format!("/p-files/{secret}/index.html"),
            &[
                ("sec-fetch-site", "same-origin"),
                ("sec-fetch-dest", "script"),
            ],
            Vec::new(),
        )
        .await;
    assert_eq!(script.status, StatusCode::NOT_FOUND);
    assert_sandboxed(&script);
    for path in [
        format!("/p-files/{secret}/../admin"),
        format!("/p-files/{secret}/%2e%2e/admin"),
        "/p-files/00000000000000000000000000000000/".to_string(),
        "/p-files/short/".to_string(),
    ] {
        let answer = server.get(&mut visitor, &path).await;
        assert_ne!(answer.status, StatusCode::OK, "{path}");
        assert_sandboxed(&answer);
    }

    // Full screen: the HTML alone at the page's address, sandboxed, and
    // saving gave it a new secret folder (the old one stops working).
    server
        .page_html(&mut admin, &id, &[Part::Text("shows", "full")])
        .await;
    let full = server.get(&mut visitor, "/p/mine").await;
    assert_eq!(full.status, StatusCode::OK);
    assert_sandboxed(&full);
    assert!(full.body.contains("<h1>My own Home</h1>"), "{}", full.body);
    assert!(!full.body.contains("Some words."));
    let fresh = files_secret(&full.body);
    assert_ne!(fresh, secret);
    assert!(
        full.body
            .contains(&format!("<base href=\"/p-files/{fresh}/\">"))
    );
    let old = server
        .get(&mut visitor, &format!("/p-files/{secret}/"))
        .await;
    assert_eq!(old.status, StatusCode::NOT_FOUND);

    // A zip is the next version; the editor lists both, and back to text
    // shows the words again.
    let site = zip(&[
        (
            "index.html",
            b"<h1>Zipped</h1><link rel=stylesheet href=\"a.css\">",
        ),
        ("a.css", b"h1 { color: teal; }"),
    ]);
    server
        .page_html(
            &mut admin,
            &id,
            &[Part::File("html_file", "page.zip", &site)],
        )
        .await;
    let zipped = server.get(&mut visitor, "/p/mine").await;
    assert!(zipped.body.contains("<h1>Zipped</h1>"), "{}", zipped.body);
    let css = server
        .get(
            &mut visitor,
            &format!("/p-files/{}/a.css", files_secret(&zipped.body)),
        )
        .await;
    assert_eq!(css.status, StatusCode::OK);
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        editor.body.contains("Versions of your HTML"),
        "{}",
        editor.body
    );
    assert!(editor.body.contains("Version 2"), "{}", editor.body);
    server
        .page_html(&mut admin, &id, &[Part::Text("shows", "text")])
        .await;
    assert!(
        server
            .get(&mut visitor, "/p/mine")
            .await
            .body
            .contains("Some words.")
    );
}

#[tokio::test]
async fn a_private_pages_html_is_never_handed_to_visitors() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    let id = server
        .page(&mut admin, "Staff", "staff", "admins", false, "")
        .await;
    server
        .page_html(
            &mut admin,
            &id,
            &[Part::Text("shows", "full"), Part::Text("html", OWN_HOME)],
        )
        .await;
    let seen = server.get(&mut admin, "/p/staff").await;
    assert!(seen.body.contains("My own Home"));
    let hidden = server.get(&mut visitor, "/p/staff").await;
    assert_ne!(hidden.status, StatusCode::OK);
    assert!(!hidden.body.contains("/p-files/"), "{}", hidden.body);
    assert!(!hidden.body.contains("My own Home"));
}

#[tokio::test]
async fn the_editor_lists_the_outside_files_a_pages_html_asks_for() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server
        .page(&mut admin, "Made", "made", "everyone", false, "")
        .await;
    server
        .page_html(
            &mut admin,
            &id,
            &[Part::Text("shows", "framed"), Part::Text("html", OWN_HOME)],
        )
        .await;
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        !editor.body.contains("Bottleship blocks them"),
        "{}",
        editor.body
    );

    let made_with_ai = "<!doctype html><html><head>\
        <link href=\"https://fonts.googleapis.com/css2?family=Inter\" rel=\"stylesheet\">\
        <script src=\"https://cdn.tailwindcss.com\"></script></head>\
        <body><h1 class=\"text-3xl\">Hi</h1></body></html>";
    server
        .page_html(
            &mut admin,
            &id,
            &[
                Part::Text("shows", "framed"),
                Part::Text("html", made_with_ai),
            ],
        )
        .await;
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        editor.body.contains("Bottleship blocks them"),
        "{}",
        editor.body
    );
    assert!(
        editor
            .body
            .contains("<dt><code>fonts.googleapis.com</code></dt><dd>styles<"),
        "{}",
        editor.body
    );
    assert!(
        editor
            .body
            .contains("<dt><code>cdn.tailwindcss.com</code></dt><dd>scripts<"),
        "{}",
        editor.body
    );
    // The browser is told the same: nothing from those sites.
    let shown = server.get(&mut admin, "/p/made").await;
    let file = server
        .get(
            &mut admin,
            &format!("/p-files/{}/", files_secret(&shown.body)),
        )
        .await;
    let policy = file.header("content-security-policy");
    assert!(!policy.contains("googleapis"), "{policy}");
    assert!(!policy.contains("tailwindcss"), "{policy}");
    // A known tracker gets the stronger warning.
    assert!(
        editor
            .body
            .contains("We recommend against allowing this: Google is known"),
        "{}",
        editor.body
    );

    // Allowed, one site: the page's rule names it (and only it), still
    // sandboxed, and the editor lists it as allowed.
    let place = format!("place=page%3A{id}");
    let allowed = server
        .post(
            &mut admin,
            "/admin/outside/allow",
            &format!("{place}&host=cdn.tailwindcss.com"),
        )
        .await;
    assert_eq!(
        allowed.location(),
        format!("/admin/page?id={id}&notice=outside_allowed#outside")
    );
    let shown = server.get(&mut admin, "/p/made").await;
    let file = server
        .get(
            &mut admin,
            &format!("/p-files/{}/", files_secret(&shown.body)),
        )
        .await;
    assert_sandboxed(&file);
    let policy = file.header("content-security-policy");
    assert!(policy.contains("https://cdn.tailwindcss.com"), "{policy}");
    assert!(!policy.contains("googleapis"), "{policy}");
    let editor = server
        .get(
            &mut admin,
            &format!("/admin/page?id={id}&notice=outside_allowed"),
        )
        .await;
    assert!(editor.body.contains("Allowed. Visitors"), "{}", editor.body);
    assert!(editor.body.contains("Allowed sites"), "{}", editor.body);

    // Only plain site names, never anything that could change the rule.
    for bad in ["*", "example.com%3B+script-src+*", "https%3A", "localhost"] {
        let refused = server
            .post(
                &mut admin,
                "/admin/outside/allow",
                &format!("{place}&host={bad}"),
            )
            .await;
        assert_eq!(
            refused.location(),
            format!("/admin/page?id={id}&notice=outside_bad_name#outside"),
            "{bad}"
        );
    }

    // Stopped: blocked again.
    server
        .post(
            &mut admin,
            "/admin/outside/stop",
            &format!("{place}&host=cdn.tailwindcss.com"),
        )
        .await;
    let shown = server.get(&mut admin, "/p/made").await;
    let file = server
        .get(
            &mut admin,
            &format!("/p-files/{}/", files_secret(&shown.body)),
        )
        .await;
    let policy = file.header("content-security-policy");
    assert!(!policy.contains("tailwindcss"), "{policy}");
}

#[tokio::test]
async fn existing_uploads_keep_the_outside_sites_they_used_and_admins_are_told() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    let home = "<!doctype html><html><head>\
        <link rel=\"stylesheet\" href=\"https://cdn.example.net/site.css\"></head>\
        <body><h1>Mine</h1></body></html>";
    let id = server.home_page(&mut admin).await;
    server
        .upload_home(&mut admin, &id, "home.html", home.as_bytes())
        .await;
    server
        .db
        .call(|db| db.execute("UPDATE outside_upgrade SET done_at = NULL WHERE id = 1", []))
        .await
        .unwrap();
    server.set("home_visitors", &format!("page:{id}")).await;
    let files = server.home_files(&mut visitor).await;
    let index = format!("{files}index.html");
    // Before the upgrade has run, nothing outside is allowed.
    let file = server.get(&mut visitor, &index).await;
    assert_sandboxed(&file);
    assert!(
        !file
            .header("content-security-policy")
            .contains("cdn.example.net")
    );

    let sites = bottleship::sites::Sites::new(server.db.clone());
    assert_eq!(sites.allow_what_uploads_use(now()).await.unwrap(), 1);
    let file = server.get(&mut visitor, &index).await;
    assert_sandboxed(&file);
    assert!(
        file.header("content-security-policy")
            .contains("https://cdn.example.net"),
        "{}",
        file.header("content-security-policy")
    );
    // Only once.
    assert_eq!(sites.allow_what_uploads_use(now()).await.unwrap(), 0);
    // The admin was told, and the page's editor lists it as allowed.
    let inbox = server.get(&mut admin, "/home?bell=all").await;
    assert!(
        inbox
            .body
            .contains("Outside files are now blocked unless you allow them"),
        "{}",
        inbox.body
    );
    let screen = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        screen
            .body
            .contains("<dt><code>cdn.example.net</code></dt>"),
        "{}",
        screen.body
    );
}

impl Server {
    /// Sam's admin session, for calling the back end directly.
    async fn sam(&self, browser: &Browser) -> bottleship::auth::AdminSession {
        use bottleship::auth::Session;
        let cookies = browser.cookies.get(BOTTLESHIP).unwrap();
        let token = cookies
            .split("; ")
            .find_map(|pair| pair.strip_prefix("bottleship_session="))
            .unwrap();
        match self.auth.session_for_token(token, now()).await.unwrap() {
            Some(Session::Admin(admin)) => admin,
            Some(Session::TwoStepAdmin(admin)) => admin.as_admin(),
            other => panic!("expected an admin, got {other:?}"),
        }
    }
}

fn fake_internet(url: url::Url) -> bottleship::sites::keep_local::Download<'static> {
    Box::pin(async move {
        match url.as_str() {
            "https://cdn.example.net/style.css" => Some(
                b"h1 { font-family: X; } @font-face { font-family: X; src: url(x.woff2); }"
                    .to_vec(),
            ),
            "https://cdn.example.net/x.woff2" => Some(b"wOF2".to_vec()),
            _ => None,
        }
    })
}

#[tokio::test]
async fn keep_it_local_stores_the_blocked_files_as_a_new_version() {
    use bottleship::sites::allowed::{KeptLocal, Place};
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    let id = server
        .page(&mut admin, "Made", "made", "everyone", false, "")
        .await;
    let page = "<!doctype html><html><head>\
        <link rel=\"stylesheet\" href=\"https://cdn.example.net/style.css\">\
        </head><body><h1>Hi</h1><img src=\"https://gone.example.com/a.png\"></body></html>";
    server
        .page_html(
            &mut admin,
            &id,
            &[Part::Text("shows", "framed"), Part::Text("html", page)],
        )
        .await;
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        editor.body.contains(">Keep it local</button>"),
        "{}",
        editor.body
    );

    let sam = server.sam(&admin).await;
    let page_id: i64 = id.parse().unwrap();
    let kept = bottleship::sites::Sites::new(server.db.clone())
        .keep_local(
            &sam,
            Place::Page(page_id),
            "Made".to_string(),
            fake_internet,
            ADDRESS.parse::<std::net::SocketAddr>().unwrap().ip(),
            now(),
        )
        .await
        .unwrap();
    let KeptLocal::Kept(report) = kept else {
        panic!("{kept:?}");
    };
    assert_eq!(report.kept, 2);
    assert_eq!(
        report.failed,
        vec!["https://gone.example.com/a.png".to_string()]
    );

    // The new version is live and points at its copies, served by
    // Bottleship under the page's files.
    let shown = server.get(&mut visitor, "/p/made").await;
    let secret = files_secret(&shown.body);
    let html = server
        .get(&mut visitor, &format!("/p-files/{secret}/"))
        .await;
    assert!(
        !html.body.contains("cdn.example.net/style.css\""),
        "{}",
        html.body
    );
    let at = html.body.find("href=\"outside/").expect("a copy") + "href=\"".len();
    let css_path = &html.body[at..at + html.body[at..].find('"').unwrap()];
    let css = server
        .get(&mut visitor, &format!("/p-files/{secret}/{css_path}"))
        .await;
    assert_eq!(css.status, StatusCode::OK);
    assert!(
        css.body.contains("url(../../outside/cdn.example.net/"),
        "{}",
        css.body
    );
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(editor.body.contains("Version 2"), "{}", editor.body);
    // Only what couldn't be downloaded is still listed as blocked.
    assert!(
        editor
            .body
            .contains("<dt><code>gone.example.com</code></dt>")
    );
    assert!(
        !editor
            .body
            .contains("<dt><code>cdn.example.net</code></dt>")
    );

    // Nothing more to keep that can be downloaded: nothing changes.
    let again = bottleship::sites::Sites::new(server.db.clone())
        .keep_local(
            &sam,
            Place::Page(page_id),
            "Made".to_string(),
            fake_internet,
            ADDRESS.parse::<std::net::SocketAddr>().unwrap().ip(),
            now(),
        )
        .await
        .unwrap();
    assert!(matches!(again, KeptLocal::NoneDownloaded(_)), "{again:?}");
}

#[tokio::test]
async fn embeds_from_an_allowed_site_wait_for_a_click() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    let id = server
        .page(&mut admin, "Video", "video", "everyone", false, "")
        .await;
    let page = "<!doctype html><h1>Watch</h1>\
        <iframe src=\"https://video.example.com/embed/1\" allowfullscreen></iframe>";
    server
        .page_html(
            &mut admin,
            &id,
            &[Part::Text("shows", "full"), Part::Text("html", page)],
        )
        .await;
    // Blocked: shown as it is (the browser refuses to load it).
    let shown = server.get(&mut visitor, "/p/video").await;
    assert!(
        shown
            .body
            .contains("src=\"https://video.example.com/embed/1\"")
    );

    server
        .post(
            &mut admin,
            "/admin/outside/allow",
            &format!("place=page%3A{id}&host=video.example.com"),
        )
        .await;
    let shown = server.get(&mut visitor, "/p/video").await;
    assert_sandboxed(&shown);
    assert!(shown.body.contains("<h1>Watch</h1>"));
    assert!(
        !shown.body.contains("src=\"https://video.example.com"),
        "{}",
        shown.body
    );
    assert!(
        shown.body.contains("src=\"about:blank\" srcdoc=\""),
        "{}",
        shown.body
    );
    assert!(
        shown
            .body
            .contains("Load what video.example.com shows here"),
        "{}",
        shown.body
    );
    let file = server
        .get(
            &mut visitor,
            &format!("/p-files/{}/", files_secret(&shown.body)),
        )
        .await;
    assert!(
        file.body
            .contains("data-bottleship-embed=\"https://video.example.com/embed/1\"")
    );
    assert!(
        file.header("content-security-policy")
            .contains("https://video.example.com")
    );
}

#[tokio::test]
async fn the_privacy_page_lists_the_outside_sites_the_site_allows() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    // The template carries the mark.
    let template = server.make_page(&mut admin, "privacy", "").await;
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={template}"))
        .await;
    assert!(
        editor.body.contains("{{outside services}}"),
        "{}",
        editor.body
    );

    let id = server
        .page(
            &mut admin,
            "Privacy two",
            "privacy-two",
            "everyone",
            false,
            "",
        )
        .await;
    let body = "# Files from other sites\n{{outside services}}";
    let saved = server
        .upload(
            &mut admin,
            "/admin/page",
            &[
                Part::Text("id", &id),
                Part::Text("title", "Privacy two"),
                Part::Text("slug", "privacy-two"),
                Part::Text("layout", "plain"),
                Part::Text("body", body),
                Part::Text("access", "everyone"),
                Part::Text("description", ""),
                Part::File("picture", "", b""),
            ],
        )
        .await;
    assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
    let shown = server.get(&mut visitor, "/p/privacy-two").await;
    assert!(
        shown.body.contains("loads its files from this site only"),
        "{}",
        shown.body
    );
    assert!(!shown.body.contains("{{outside services}}"));

    // Allowed on another page and on the own Home: both listed, once each,
    // with the company behind a known tracker.
    let other = server
        .page(&mut admin, "Video", "video", "everyone", false, "")
        .await;
    for (place, host) in [
        (format!("page%3A{other}"), "fonts.example-cdn.com"),
        (format!("page%3A{other}"), "www.youtube-nocookie.com"),
        ("home".to_string(), "fonts.example-cdn.com"),
    ] {
        server
            .post(
                &mut admin,
                "/admin/outside/allow",
                &format!("place={place}&host={host}"),
            )
            .await;
    }
    let shown = server.get(&mut visitor, "/p/privacy-two").await;
    assert!(shown.body.contains("these other sites"), "{}", shown.body);
    assert_eq!(
        shown
            .body
            .matches("<code>fonts.example-cdn.com</code>")
            .count(),
        1
    );
    assert!(shown.body.contains("<code>www.youtube-nocookie.com</code>"));
    assert!(shown.body.contains("(run by Google)"));
}

#[tokio::test]
async fn help_for_making_a_page_with_ai() {
    use std::io::Read;
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();

    // The site's look as variables, for anyone, from any origin.
    let theme = server.get(&mut visitor, "/theme.css").await;
    assert_eq!(theme.status, StatusCode::OK);
    assert!(theme.header("content-type").starts_with("text/css"));
    assert_eq!(theme.header("access-control-allow-origin"), "*");
    assert!(theme.body.contains("--background: #"), "{}", theme.body);
    assert!(!theme.body.contains("data-mode"), "{}", theme.body);
    assert!(
        !theme.body.contains("body {") && !theme.body.contains("body."),
        "{}",
        theme.body
    );

    let id = server
        .page(
            &mut admin,
            "Menu",
            "menu",
            "everyone",
            false,
            "What we cook this week",
        )
        .await;
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        editor.body.contains("<summary>Make this with AI</summary>"),
        "{}",
        editor.body
    );
    assert!(
        editor.body.contains("The page is called &quot;Menu&quot;"),
        "{}",
        editor.body
    );
    assert!(
        editor
            .body
            .contains("What it is for: What we cook this week")
    );
    assert!(editor.body.contains("--background: #"));
    assert!(editor.body.contains("# Rules for this Bottleship page"));
    assert!(editor.body.contains("data-copy=\"ai-make\""));

    // Blocked files: the repair prompt names them.
    let page = "<!doctype html><html lang=en><head>\
        <link rel=\"stylesheet\" href=\"/theme.css\">\
        <link rel=\"stylesheet\" href=\"https://cdn.example.net/kit.css\">\
        </head><body><h1>Menu</h1></body></html>";
    server
        .page_html(
            &mut admin,
            &id,
            &[Part::Text("shows", "full"), Part::Text("html", page)],
        )
        .await;
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(editor.body.contains("<summary>Fix this with AI</summary>"));
    assert!(
        editor.body.contains("- cdn.example.net (styles)"),
        "{}",
        editor.body
    );
    // /theme.css is the page's own: never listed as outside.
    assert!(!editor.body.contains("<code>theme.css"));

    // Download version 1: its files and the rules.
    let start = editor
        .body
        .find("/admin/page/html/download?")
        .expect("a download link");
    let link = &editor.body[start..start + editor.body[start..].find('"').unwrap()];
    let zip = server.get(&mut admin, &link.replace("&amp;", "&")).await;
    assert_eq!(zip.status, StatusCode::OK);
    assert_eq!(zip.header("content-type"), "application/zip");
    assert!(
        zip.header("content-disposition")
            .contains("menu-version-1.zip")
    );
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip.bytes.clone())).unwrap();
    let mut rules = String::new();
    archive
        .by_name("AGENTS.md")
        .unwrap()
        .read_to_string(&mut rules)
        .unwrap();
    assert!(rules.starts_with("# Rules for this Bottleship page"));
    assert!(archive.by_name("index.html").is_ok());

    // Uploaded again, the rules are left out.
    let upload = server
        .upload(
            &mut admin,
            "/admin/page/html",
            &[
                Part::Text("id", &id),
                Part::Text("shows", "full"),
                Part::Text("html", ""),
                Part::File("html_file", "menu-version-1.zip", &zip.bytes),
            ],
        )
        .await;
    assert!(
        upload.location().contains("notice=html_saved"),
        "{}",
        upload.body
    );
    let shown = server.get(&mut visitor, "/p/menu").await;
    let secret = files_secret(&shown.body);
    assert_eq!(
        server
            .get(&mut visitor, &format!("/p-files/{secret}/AGENTS.md"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Someone else's page: no download.
    let refused = server
        .get(&mut admin, "/admin/page/html/download?id=999&version=1")
        .await;
    assert_eq!(refused.status, StatusCode::SEE_OTHER);
}

// Home templates (#461) ---------------------------------------------------

/// A pretend Jellyfin on a free port: one library ("Movies", id `lib1`),
/// two films with backdrops, a PNG for each. Answers only with `key`.
/// Returns its address and the requests it saw.
async fn fake_jellyfin(key: &'static str) -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
    let log = std::sync::Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = vec![0; 8192];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            log.lock().unwrap().push(request.clone());
            let line = request.lines().next().unwrap_or_default().to_string();
            let signed = request
                .to_ascii_lowercase()
                .contains(&format!("authorization: mediabrowser token=\"{key}\""));
            let (kind, body): (&str, Vec<u8>) = if !signed {
                ("", Vec::new())
            } else if line.starts_with("GET /Library/MediaFolders ") {
                (
                    "application/json",
                    br#"{"Items":[{"Id":"lib1","Name":"Movies","CollectionType":"movies"},{"Id":"lib2","Name":"Empty","CollectionType":"movies"}]}"#
                        .to_vec(),
                )
            } else if line.starts_with("GET /Items?ParentId=lib1&") {
                (
                    "application/json",
                    br#"{"Items":[{"Id":"film1"},{"Id":"film2"},{"Id":"../x"}]}"#.to_vec(),
                )
            } else if line.starts_with("GET /Items/film1/Images/Backdrop/0?maxWidth=1920")
                || line.starts_with("GET /Items/film2/Images/Backdrop/0?maxWidth=1920")
            {
                ("image/png", PNG.to_vec())
            } else {
                ("", Vec::new())
            };
            let head = if kind.is_empty() {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string()
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                )
            };
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(&body).await;
        }
    });
    (address, seen)
}

#[tokio::test]
async fn the_sign_in_template_puts_bottleships_own_box_over_the_page_for_visitors() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server.make_page(&mut admin, "sign-in", "").await;
    // Open to everyone and full screen from the start.
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        editor.body.contains("value=\"full\" checked"),
        "{}",
        editor.body
    );
    server.set("home_visitors", &format!("page:{id}")).await;

    let mut visitor = Browser::default();
    let home = server.get(&mut visitor, "/").await;
    assert_eq!(home.status, StatusCode::OK);
    // Bottleship's own page: its sign-in form, the page behind it in its
    // sandboxed frame.
    assert!(
        home.body.contains("class=\"sign-in-over\""),
        "{}",
        home.body
    );
    assert!(home.body.contains("action=\"/login\""), "{}", home.body);
    assert!(
        home.body
            .contains("iframe class=\"page-behind\" src=\"/p-files/")
    );
    assert!(home.body.contains("sandbox=\"allow-scripts"));
    let policy = home.header("content-security-policy");
    assert!(policy.contains("frame-src 'self'"), "{policy}");
    assert!(!policy.starts_with("sandbox"), "{policy}");
    assert_eq!(home.header("cache-control"), "no-store");

    // The page itself: the slideshow, Bottleship's addresses only.
    let files = format!("/p-files/{}/", files_secret(&home.body));
    let page = server.get(&mut visitor, &files).await;
    assert!(
        page.body.contains("url(/home-backdrops/1)"),
        "{}",
        page.body
    );
    assert!(page.body.contains("<bottleship-sign-in"));
    assert!(!page.body.contains("http"), "{}", page.body);
    // A sandboxed page has no origin of its own: what it loads says so,
    // or Caddy's same-origin rule would block it.
    assert_eq!(page.header("cross-origin-resource-policy"), "cross-origin");
    let theme = server.get(&mut visitor, "/theme.css").await;
    assert_eq!(theme.header("cross-origin-resource-policy"), "cross-origin");
    // Bottleship's own pages keep their default.
    assert_eq!(home.header("cross-origin-resource-policy"), "");

    // Someone signed in gets the page alone, without a box.
    server.set("home_admins", &format!("page:{id}")).await;
    let own = server.get(&mut admin, "/").await;
    assert_sandboxed(&own);
    assert!(!own.body.contains("sign-in-over"));
}

#[tokio::test]
async fn the_welcome_template_holds_what_the_admin_writes_about_the_site() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .settings(&mut admin, "Lab", "Films and photos for the family.")
        .await;
    // "About your site" starts with the site's description.
    let list = server.get(&mut admin, "/admin/pages").await;
    assert!(list.body.contains("name=\"about\""), "{}", list.body);
    assert!(
        list.body
            .contains("Films and photos for the family.</textarea>")
    );

    let made = server
        .post(
            &mut admin,
            "/admin/pages",
            "template=welcome&title=&about=We+share+films+%3Cb%3Ehere%3C%2Fb%3E.",
        )
        .await;
    assert!(made.location().ends_with("&notice=made"), "{}", made.body);
    let page = server.get(&mut Browser::default(), "/p/welcome").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_sandboxed(&page);
    assert!(page.body.contains("<h1>Lab</h1>"), "{}", page.body);
    assert!(
        page.body
            .contains("<p>We share films &lt;b&gt;here&lt;/b&gt;.</p>")
    );
    assert!(page.body.contains("href=\"/login\" target=\"_top\""));
    assert!(page.body.contains("href=\"/join\" target=\"_top\""));

    // Left empty: a note for the admin, never shown to visitors.
    server
        .post(
            &mut admin,
            "/admin/pages",
            "template=welcome&title=Hello&about=",
        )
        .await;
    let empty = server.get(&mut Browser::default(), "/p/hello").await;
    assert!(
        empty
            .body
            .contains("<section class=\"about\"><!-- Write about your site here"),
        "{}",
        empty.body
    );
}

#[tokio::test]
async fn backdrops_come_from_the_ticked_libraries_and_bottleship_serves_them() {
    const KEY: &str = "5d0c3a7e9b1f4e2a8c6d0b3f7a9e1c24";
    let (jellyfin, seen) = fake_jellyfin(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // A connection with its key, as Settings -> Connections saves it.
    let sealed = server.auth.widget_sealer().seal_connection(7, KEY).unwrap();
    let address = jellyfin.clone();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_connections (id, name, kind, address, secret, secret_for, created_at)
                 VALUES (7, 'Media', 'jellyfin', ?1, ?2, ?1, 0)",
                rusqlite::params![address, sealed],
            )
        })
        .await
        .unwrap();
    let connection = 7;

    // None ticked at first; the library is offered.
    let screen = server.get(&mut admin, "/admin/landing").await;
    let value = format!("value=\"{connection}:lib1\"");
    assert!(screen.body.contains(&value), "{}", screen.body);
    assert!(screen.body.contains("Movies (Media)"));
    assert!(!screen.body.contains(&format!("{value} checked")));
    assert_eq!(
        server
            .get(&mut Browser::default(), "/home-backdrops/1")
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Only libraries on offer are kept.
    let saved = server
        .post(
            &mut admin,
            "/admin/landing/backdrops",
            &format!("library={connection}%3Alib1&library={connection}%3Aother"),
        )
        .await;
    assert!(
        saved.location().contains("notice=backdrops"),
        "{}",
        saved.body
    );
    let ticked: Vec<String> = server
        .db
        .read(|db| {
            db.prepare("SELECT library FROM home_backdrop_sources")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(ticked, ["lib1"]);

    // Fetched in the background: wait for both films' pictures.
    let mut kept = 0;
    for _ in 0..50 {
        kept = server
            .db
            .read(|db| {
                db.query_row("SELECT count(*) FROM home_backdrops", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .await
            .unwrap();
        if kept == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(kept, 2);
    let mut visitor = Browser::default();
    let first = server.get(&mut visitor, "/home-backdrops/1").await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.header("content-type"), "image/png");
    assert_eq!(first.header("cross-origin-resource-policy"), "cross-origin");
    // Fewer pictures than slots: the slots take turns over them.
    let third = server.get(&mut visitor, "/home-backdrops/3").await;
    assert_eq!(third.status, StatusCode::OK);
    assert_eq!(third.body.as_bytes(), first.body.as_bytes());
    assert_eq!(
        server.get(&mut visitor, "/home-backdrops/9").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server.get(&mut visitor, "/home-backdrops/x").await.status,
        StatusCode::NOT_FOUND
    );
    // The odd id was never asked for; every request carried the key.
    let requests = seen.lock().unwrap().clone();
    assert!(requests.iter().all(|request| !request.contains("../x")));
    let screen = server.get(&mut admin, "/admin/landing").await;
    assert!(screen.body.contains("2 of 6 pictures"), "{}", screen.body);
    assert!(!screen.body.contains(KEY));

    // Another library ticked instead, one with no pictures: the old
    // library's pictures aren't shown any more (review, 2026-12-04).
    server
        .post(
            &mut admin,
            "/admin/landing/backdrops",
            &format!("library={connection}%3Alib2"),
        )
        .await;
    assert_eq!(
        server.get(&mut visitor, "/home-backdrops/1").await.status,
        StatusCode::NOT_FOUND
    );

    // Nothing ticked: the pictures go.
    server
        .post(&mut admin, "/admin/landing/backdrops", "")
        .await;
    assert_eq!(
        server.get(&mut visitor, "/home-backdrops/1").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn an_uploaded_homepage_opens_only_for_those_it_was_uploaded_for() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;
    let mut pat = server.member(&mut admin, "pat").await;
    server.rank(&mut admin, 3, "power_user").await;
    // The pages get the addresses home, home-2 and so on, in this order.
    for audience in [
        "home_users",
        "home_power_users",
        "home_super_users",
        "home_admins",
        "home_signed_in",
    ] {
        let page = b"<!doctype html><title>Mine</title><h1>Inside only</h1>";
        let made = server
            .upload(
                &mut admin,
                "/admin/landing/html",
                &[
                    Part::Text("audience", audience),
                    Part::File("html_file", "index.html", page),
                ],
            )
            .await;
        assert_eq!(
            made.location(),
            "/admin/landing?notice=html_made#build-your-own",
            "{}",
            made.body
        );
    }
    let addresses = [
        "/p/home",
        "/p/home-2",
        "/p/home-3",
        "/p/home-4",
        "/p/home-5",
    ];
    let mut visitor = Browser::default();
    for address in addresses {
        let got = server.get(&mut visitor, address).await;
        assert_ne!(got.status, StatusCode::OK, "{address}");
        for body in [&got.body, &server.get(&mut visitor, "/pages").await.body] {
            assert!(!body.contains("p-files/"), "{address}");
            assert!(!body.contains("Inside only"), "{address}");
        }
    }
    for listing in ["/pages", "/sitemap.xml"] {
        let got = server.get(&mut visitor, listing).await;
        assert!(!got.body.contains("/p/home"), "{listing}: {}", got.body);
    }
    // Robin is a User, Pat a Power User: each rank and those above, and the
    // one uploaded for everyone signed in.
    for (browser, open) in [
        (&mut robin, [true, false, false, false, true]),
        (&mut pat, [true, true, false, false, true]),
        (&mut admin, [true; 5]),
    ] {
        for (address, open) in addresses.iter().zip(open) {
            let got = server.get(browser, address).await;
            assert_eq!(
                got.status == StatusCode::OK,
                open,
                "{address}: {}",
                got.status
            );
        }
    }
}

#[tokio::test]
async fn a_chosen_page_that_is_open_to_more_people_says_so() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let upload = async |admin: &mut Browser, audience: &'static str| {
        let page = b"<!doctype html><title>Mine</title><h1>Mine</h1>";
        server
            .upload(
                admin,
                "/admin/landing/html",
                &[
                    Part::Text("audience", audience),
                    Part::File("html_file", "index.html", page),
                ],
            )
            .await;
    };
    let says = "Open to everyone, also without signing in.";
    // For visitors, and for admins with a page of their own: nothing to say.
    upload(&mut admin, "home_visitors").await;
    upload(&mut admin, "home_admins").await;
    let screen = server.get(&mut admin, "/admin/landing").await;
    assert!(!screen.body.contains(says), "{}", screen.body);
    // The visitors' page chosen for Users too.
    let public = server.auth.home_settings().await.unwrap().visitors;
    server.set("home_users", &public).await;
    let screen = server.get(&mut admin, "/admin/landing").await;
    assert_eq!(screen.body.matches(says).count(), 1, "{}", screen.body);
    let number = public.trim_start_matches("page:");
    assert!(
        screen
            .body
            .contains(&format!("href=\"/admin/page?id={number}\"")),
        "{}",
        screen.body
    );
}

#[tokio::test]
async fn one_upload_makes_a_full_screen_page_and_chooses_it_for_that_audience() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = b"<!doctype html><title>Mine</title><h1>My own front door</h1>";
    let made = server
        .upload(
            &mut admin,
            "/admin/landing/html",
            &[
                Part::Text("audience", "home_visitors"),
                Part::File("html_file", "index.html", page),
            ],
        )
        .await;
    assert_eq!(
        made.location(),
        "/admin/landing?notice=html_made&at=landing#landing",
        "{}",
        made.body
    );
    let settings = server.auth.home_settings().await.unwrap();
    assert!(
        settings.visitors.starts_with("page:"),
        "{}",
        settings.visitors
    );
    assert_eq!(
        settings.admins, "builtin",
        "other audiences stay as they were"
    );
    // A visitor sees the uploaded page at the front door, sandboxed.
    let mut visitor = Browser::default();
    let front = server.get(&mut visitor, "/").await;
    assert_eq!(front.status, StatusCode::OK, "{}", front.body);
    // No file: told so, nothing made.
    let none = server
        .upload(
            &mut admin,
            "/admin/landing/html",
            &[Part::Text("audience", "home_users")],
        )
        .await;
    assert_eq!(
        none.location(),
        "/admin/landing?notice=html_missing#build-your-own"
    );
    // The rule sheet downloads as AGENTS.md.
    let rules = server.get(&mut admin, "/admin/landing/ai-rules").await;
    assert!(rules.header("content-disposition").contains("AGENTS.md"));
    assert!(rules.body.starts_with("# Rules for this Bottleship page"));
}
