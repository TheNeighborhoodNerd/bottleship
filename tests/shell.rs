//! Step 24 (s47), the Organizr-style layout, from a browser's side: the
//! sidebar and who sees what in it, the Settings menu, the light/dark and
//! fold switches, Branding, and sidebar icons.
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

const WEBP: &[u8] = b"RIFF\x10\0\0\0WEBPVP8 \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";

/// The words of the sidebar's own `<nav>`, so a test can't be fooled by the
/// same text elsewhere on the page.
fn sidebar_of(body: &str) -> &str {
    // The menu is `<nav class="sidebar" id="sidebar" …>`; other navs (the
    // top tabs, the bell's tabs) come before it.
    let start = body
        .find("id=\"sidebar\"")
        .and_then(|at| body[..at].rfind("<nav"))
        .unwrap_or(0);
    let rest = &body[start..];
    let end = rest.find("</nav>").map_or(rest.len(), |at| at + 6);
    &rest[..end]
}

fn has_sidebar(body: &str) -> bool {
    body.contains("id=\"sidebar\"")
}

fn settings_menu_of(body: &str) -> &str {
    let start = body.find("<nav class=\"settings-menu\"").unwrap_or(0);
    let rest = &body[start..];
    let end = rest.find("</nav>").map_or(rest.len(), |at| at + 6);
    &rest[..end]
}

#[tokio::test]
async fn a_fresh_install_has_only_home_and_dashboards_in_the_sidebar() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin").await;
    assert_eq!(page.status, StatusCode::OK);
    let bar = sidebar_of(&page.body);
    assert!(bar.contains("href=\"/\""), "{bar}");
    assert!(bar.contains("href=\"/dashboards\""), "{bar}");
    assert!(!bar.contains("side-items"), "{bar}");
    // Admins have Settings at the bottom.
    assert!(bar.contains("href=\"/admin\""), "{bar}");
}

#[tokio::test]
async fn a_visitor_gets_a_top_bar_and_no_sidebar() {
    let server = Server::new().await;
    let mut visitor = Browser::default();
    let page = server.get(&mut visitor, "/login").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!has_sidebar(&page.body));
    assert!(page.body.contains("class=\"site-header\""));
    assert!(page.body.contains("Sign in"));
    // The page's own button leads: the top bar doesn't repeat it.
    let bar = page.body.split("site-header").nth(1).unwrap();
    let bar = bar.split("</header>").next().unwrap();
    assert!(!bar.contains("href=\"/login"), "{bar}");
    assert!(!page.body.contains("menu-open"));
}

#[tokio::test]
async fn items_appear_when_added_and_go_when_hidden_or_deleted() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(
        sidebar_of(&page.body).contains("href=\"/p/help\""),
        "{}",
        page.body
    );
    assert!(sidebar_of(&page.body).contains(">Help<"));

    // Hide it in the Sidebar editor.
    let editor = server.get(&mut admin, "/admin/pages/menu").await;
    assert_eq!(editor.status, StatusCode::OK);
    let row_id = editor
        .body
        .split("name=\"id\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    let saved = server
        .post(
            &mut admin,
            "/admin/pages/menu/save",
            &format!("id={row_id}&label=Help+me"),
        )
        .await;
    assert_eq!(saved.location(), "/admin/pages/menu?notice=saved");
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(
        !sidebar_of(&page.body).contains("/p/help"),
        "a row with Show unticked is hidden"
    );

    // Show it again under a new name.
    server
        .post(
            &mut admin,
            "/admin/pages/menu/save",
            &format!("id={row_id}&label=Help+me&shown=1"),
        )
        .await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(sidebar_of(&page.body).contains(">Help me<"));

    // Deleting the page takes its item with it.
    let deleted = server
        .post(&mut admin, "/admin/pages/delete", &format!("id={id}"))
        .await;
    assert!(deleted.status.is_redirection(), "{}", deleted.body);
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(!sidebar_of(&page.body).contains("/p/help"));
    // And the editor cleans up its row.
    let editor = server.get(&mut admin, "/admin/pages/menu").await;
    assert!(!editor.body.contains("Help me"));
}

#[tokio::test]
async fn nobody_sees_an_item_for_something_they_may_not_open() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Open page", "open", "everyone", false, "")
        .await;
    server
        .page(&mut admin, "Secret plans", "secret", "admins", false, "")
        .await;
    server
        .page(
            &mut admin,
            "Members page",
            "members",
            "signed_in",
            false,
            "",
        )
        .await;
    let blog = server
        .add_blog(&mut admin, "blog.example.com", &[("index.html", b"hi")])
        .await;
    // The site starts for admins only.
    let mut robin = server.member(&mut admin, "robin").await;

    let page = server.get(&mut robin, "/dashboards?all=1").await;
    let bar = sidebar_of(&page.body);
    assert!(bar.contains("href=\"/p/open\""), "{bar}");
    assert!(bar.contains("href=\"/p/members\""), "{bar}");
    for hidden in ["secret", "Secret plans", "blog.example.com"] {
        assert!(!bar.contains(hidden), "{hidden} reached a member: {bar}");
        assert!(
            !page.body.contains(hidden),
            "{hidden} reached a member's page"
        );
    }
    // Members have no Settings entry.
    assert!(!bar.contains("href=\"/admin\""), "{bar}");

    // Open the site to signed-in people and it appears.
    server.set_site_access(&mut admin, &blog, "signed_in").await;
    let page = server.get(&mut robin, "/dashboards?all=1").await;
    assert!(sidebar_of(&page.body).contains("blog.example.com"));
}

#[tokio::test]
async fn links_are_http_only_and_show_to_signed_in_people_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for bad in [
        "javascript:alert(1)",
        "data:text/html,hi",
        "ftp://example.com",
        "https://exa+mple.com/a%20b",
    ] {
        let refused = server
            .post(
                &mut admin,
                "/admin/pages/menu/link",
                &format!("link_label=Docs&link_url={bad}"),
            )
            .await;
        if bad.starts_with("https://exa+") {
            // A space (from the +) is refused too.
            assert_eq!(refused.status, StatusCode::OK, "{bad}");
        } else {
            assert_eq!(refused.status, StatusCode::OK, "{bad}");
            assert!(refused.body.contains("There is a problem"), "{bad}");
        }
    }
    let editor = server.get(&mut admin, "/admin/pages/menu").await;
    assert!(!editor.body.contains("javascript:"));

    let added = server
        .post(
            &mut admin,
            "/admin/pages/menu/link",
            "link_label=Docs&link_url=https%3A%2F%2Fexample.com%2Fdocs",
        )
        .await;
    assert_eq!(added.location(), "/admin/pages/menu?notice=link_added");
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    let bar = sidebar_of(&page.body);
    assert!(bar.contains("href=\"https://example.com/docs\""), "{bar}");
    assert!(bar.contains("rel=\"noopener noreferrer\""), "{bar}");

    let mut visitor = Browser::default();
    let login = server.get(&mut visitor, "/login").await;
    assert!(!login.body.contains("example.com/docs"));
}

#[tokio::test]
async fn signing_in_as_admin_lands_on_home_not_the_settings() {
    let server = Server::new().await;
    let mut browser = Browser::default();
    let answer = server
        .post(
            &mut browser,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.location(), "/");
    // A safe "back to" target still wins; an outside one does not.
    let mut browser = Browser::default();
    let back = server
        .post(
            &mut browser,
            "/login",
            &format!(
                "username=Sam&password={}&next=%2Fadmin%2Fusers",
                encoded(PASSWORD)
            ),
        )
        .await;
    assert_eq!(back.location(), "/admin/users");
    let mut browser = Browser::default();
    let outside = server
        .post(
            &mut browser,
            "/login",
            &format!(
                "username=Sam&password={}&next=%2F%2Fevil.example",
                encoded(PASSWORD)
            ),
        )
        .await;
    assert_eq!(outside.location(), "/");
}

#[tokio::test]
async fn settings_redirects_to_the_overview_and_every_page_has_the_menu() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let old = server.get(&mut admin, "/settings").await;
    assert_eq!(old.status, StatusCode::SEE_OTHER);
    assert_eq!(old.location(), "/admin");

    let overview = server.get(&mut admin, "/admin").await;
    assert!(settings_menu_of(&overview.body).contains("aria-current=\"page\""));
    let site_links: &[(&str, bottleship::web::text::Text, &str)] =
        bottleship::web::pages::common::SITE_NAV;
    let shared = bottleship::web::pages::common::ADMIN_NAV
        .iter()
        .flat_map(|(_, links)| links.iter())
        .chain(site_links.iter());
    // Settings → Container settings is listed once a paired machine allows them.
    pair_machine(&server, "stats,containers").await;
    {
        for (path, _, _) in shared {
            let page = server.get(&mut admin, path).await;
            let menu = settings_menu_of(&page.body);
            assert!(
                menu.contains("class=\"settings-menu\""),
                "{path}: no settings menu"
            );
            let current = menu
                .split("aria-current=\"page\"")
                .nth(1)
                .unwrap_or_else(|| panic!("{path}: nothing is marked as the current page"));
            // The marked link is the one for this page: its address comes
            // just before the marker.
            let before = menu.split("aria-current=\"page\"").next().unwrap();
            assert!(
                before.rsplit("href=\"").next().unwrap().starts_with(path),
                "{path}: the wrong item is current ({current:.60})"
            );
        }
    }
}

#[tokio::test]
async fn settings_pages_show_the_app_sidebar_as_its_rail() {
    // Design review 2026-11-23 (#201): the full app sidebar plus the
    // settings menu took 488px before a settings page began.
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let settings = server.get(&mut admin, "/admin/users").await;
    let body_tag = settings
        .body
        .split("<body")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(body_tag.contains("in-settings"), "{body_tag}");
    let home = server.get(&mut admin, "/").await;
    let body_tag = home
        .body
        .split("<body")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(!body_tag.contains("in-settings"), "{body_tag}");
    // The "+" beside the site name carries a word you can see.
    assert!(
        settings
            .body
            .contains(r#"<span class="site-add-word">Add site</span>"#),
        "{}",
        settings.body
    );
}

#[tokio::test]
async fn the_light_dark_and_fold_choices_are_saved_and_checked() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin").await;
    assert!(!page.body.contains("data-mode="));
    assert!(!page.body.contains("is-folded"));

    let chose = server
        .post(&mut admin, "/account/view", "mode=dark&back=%2Fadmin")
        .await;
    assert_eq!(chose.status, StatusCode::SEE_OTHER);
    assert_eq!(chose.location(), "/admin");
    assert!(chose.header("set-cookie").starts_with("bs_mode=dark;"));
    let folded = server.post(&mut admin, "/account/view", "fold=1").await;
    assert_eq!(folded.location(), "/");

    let page = server.get(&mut admin, "/admin").await;
    assert!(
        page.body.contains("data-mode=\"dark\""),
        "{}",
        &page.body[..300]
    );
    assert!(page.body.contains("is-folded"));
    // The labels stay in the page when folded, and so does the current mark.
    let bar = sidebar_of(&page.body);
    assert!(
        bar.contains("<span class=\"label\">Settings</span>"),
        "{bar}"
    );
    assert!(bar.contains("aria-current=\"page\""));

    // It belongs to the account: a new sign-in in another browser has it too.
    let mut other = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut other, "/admin").await;
    assert!(page.body.contains("data-mode=\"dark\""));

    // Odd values are refused and change nothing.
    for form in ["mode=blue", "fold=2", "mode=", "", "mode=dark&fold=maybe"] {
        let refused = server.post(&mut admin, "/account/view", form).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{form}");
    }
    let page = server.get(&mut admin, "/admin").await;
    assert!(page.body.contains("data-mode=\"dark\""));

    // Auto clears it.
    server.post(&mut admin, "/account/view", "mode=auto").await;
    let page = server.get(&mut admin, "/admin").await;
    assert!(!page.body.contains("data-mode="));
}

#[tokio::test]
async fn a_visitors_colour_choice_is_a_cookie_that_only_holds_light_or_dark() {
    let server = Server::new().await;
    let mut visitor = Browser::default();
    let chose = server
        .post(&mut visitor, "/account/view", "mode=light&back=%2Flogin")
        .await;
    assert_eq!(chose.location(), "/login");
    let page = server.get(&mut visitor, "/login").await;
    assert!(page.body.contains("data-mode=\"light\""));

    // A cookie holding anything else is ignored.
    let mut odd = Browser::default();
    let page = server
        .send(
            &mut odd,
            Method::GET,
            BOTTLESHIP,
            "/login",
            &[("cookie", "bs_mode=\"><script>alert(1)</script>")],
            Vec::new(),
        )
        .await;
    assert!(!page.body.contains("data-mode="));
    assert!(!page.body.contains("<script>alert(1)"));

    // The fold button means nothing to a visitor, but a hand-made request
    // is still taken without harm, and a bad "back" never leaves Bottleship.
    let outside = server
        .post(
            &mut visitor,
            "/account/view",
            "mode=dark&back=https%3A%2F%2Fevil.example",
        )
        .await;
    assert_eq!(outside.location(), "/");
}

#[tokio::test]
async fn a_cross_site_view_change_is_refused_like_every_form() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let answer = server
        .send(
            &mut admin,
            Method::POST,
            BOTTLESHIP,
            "/account/view",
            &[("sec-fetch-site", "cross-site")],
            b"mode=dark".to_vec(),
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn branding_has_defaults_limits_and_title_formats() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin/branding").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("value=\"Bottleship\""));
    assert!(page.body.contains("value=\"The Website in a Bottle\""));
    assert!(
        page.body
            .contains("<title>Branding \u{2013} Bottleship</title>"),
        "{}",
        page.body
    );
    // The top bar shows the name, as the wordmark while it is Bottleship's own, and the tagline.
    assert!(
        page.body
            .contains("class=\"site-name wordmark\">Bottleship<")
    );
    assert!(
        page.body
            .contains("class=\"tagline\">The Website in a Bottle<")
    );

    let saved = server
        .post(
            &mut admin,
            "/admin/branding",
            "site_name=Sam%27s+lab&tagline=Everything+in+one+place",
        )
        .await;
    assert_eq!(saved.location(), "/admin/branding?notice=saved");
    let page = server.get(&mut admin, "/admin/users").await;
    assert!(
        page.body.contains("\u{2013} Sam's lab</title>"),
        "{}",
        page.body
    );
    assert!(page.body.contains("Everything in one place"));

    // Limits.
    let long_name = "n".repeat(61);
    let refused = server
        .post(
            &mut admin,
            "/admin/branding",
            &format!("site_name={long_name}&tagline=ok"),
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.body.contains("60 characters or fewer"));
    let long_tagline = "t".repeat(81);
    let refused = server
        .post(
            &mut admin,
            "/admin/branding",
            &format!("site_name=Lab&tagline={long_tagline}"),
        )
        .await;
    assert!(refused.body.contains("80 characters or fewer"));
    let empty = server
        .post(&mut admin, "/admin/branding", "site_name=+&tagline=ok")
        .await;
    assert!(empty.body.contains("Enter a site name"));
    // An empty tagline means none.
    server
        .post(&mut admin, "/admin/branding", "site_name=Lab&tagline=")
        .await;
    let page = server.get(&mut admin, "/admin/users").await;
    assert!(!page.body.contains("class=\"tagline\""));

    // General no longer asks for the name, and keeps the one saved.
    let general = server.get(&mut admin, "/admin/settings").await;
    assert!(!general.body.contains("name=\"site_name\""));
    let kept = server.settings(&mut admin, "Ignored", "").await;
    assert!(kept.status.is_redirection() || kept.status == StatusCode::OK);
}

#[tokio::test]
async fn general_keeps_the_name_when_its_form_has_none() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .post(&mut admin, "/admin/branding", "site_name=Lab&tagline=x")
        .await;
    let saved = server
        .post(
            &mut admin,
            "/admin/settings",
            "site_description=&activity_days=30&time_zone=UTC",
        )
        .await;
    assert_eq!(saved.location(), "/admin/settings?notice=saved");
    let page = server.get(&mut admin, "/admin/branding").await;
    assert!(page.body.contains("value=\"Lab\""));
}

#[tokio::test]
async fn the_square_icon_is_checked_by_its_bytes_and_never_svg() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Before: the built-in ship in a bottle.
    let default = server.get(&mut admin, "/favicon.ico").await;
    assert_eq!(default.header("content-type"), "image/svg+xml");
    assert!(default.body.starts_with("<svg"));
    let mark = server.get(&mut admin, "/static/brand/logo.svg").await;
    assert_eq!(mark.header("content-type"), "image/svg+xml");
    for body in [&default.body, &mark.body] {
        for banned in ["<script", "<style", "<animate", "href=", "<foreignObject"] {
            assert!(!body.contains(banned), "{banned}");
        }
    }
    let home = server.get(&mut admin, "/admin/branding").await;
    assert!(
        home.body
            .contains("class=\"brand-icon brand-mark\" src=\"/static/brand/logo.svg\""),
        "{}",
        home.body
    );
    let page = server.get(&mut admin, "/admin/branding").await;
    assert!(page.body.contains("/static/brand/apple-touch-icon.png"));

    for (name, bytes) in [
        ("icon.svg", SVG.to_vec()),
        ("icon.png", b"not a picture at all".to_vec()),
        ("icon.gif", b"GIF89a\x01\0\x01\0".to_vec()),
        ("huge.png", {
            let mut big = PNG.to_vec();
            big.resize(1024 * 1024 + 1, 0);
            big
        }),
    ] {
        let refused = server
            .upload(
                &mut admin,
                "/admin/branding/icon",
                &[Part::File("icon", name, &bytes)],
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{name}");
        assert!(refused.body.contains("There is a problem"), "{name}");
    }
    let none = server
        .upload(
            &mut admin,
            "/admin/branding/icon",
            &[Part::File("icon", "", b"")],
        )
        .await;
    assert!(none.body.contains("Choose a file first"));
    assert_eq!(
        server
            .get(&mut admin, "/favicon.ico")
            .await
            .header("content-type"),
        "image/svg+xml"
    );

    let saved = server
        .upload(
            &mut admin,
            "/admin/branding/icon",
            &[Part::File("icon", "icon.png", PNG)],
        )
        .await;
    assert_eq!(
        saved.location(),
        "/admin/branding?notice=icon_saved#icon-heading"
    );
    let icon = server.get(&mut admin, "/favicon.ico").await;
    assert_eq!(icon.header("content-type"), "image/png");
    assert_eq!(icon.bytes, PNG);
    let page = server.get(&mut admin, "/admin/users").await;
    assert!(page.body.contains("rel=\"icon\" href=\"/favicon.ico?v=1\""));
    // The owner's icon takes the mark's place in the top bar.
    assert!(
        page.body
            .contains("class=\"brand-icon\" src=\"/favicon.ico?v=1\"")
    );
    assert!(!page.body.contains("brand-mark"));

    let removed = server
        .post(&mut admin, "/admin/branding/icon/remove", "")
        .await;
    assert!(removed.status.is_redirection());
    assert_eq!(
        server
            .get(&mut admin, "/favicon.ico")
            .await
            .header("content-type"),
        "image/svg+xml"
    );
}

#[tokio::test]
async fn the_wide_logo_moved_to_branding_and_keeps_its_address() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let saved = server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "logo.png", PNG)],
        )
        .await;
    assert_eq!(
        saved.location(),
        "/admin/branding?notice=logo_saved#logo-heading"
    );
    let page = server.get(&mut admin, "/admin/users").await;
    // The wide logo replaces the icon and the name.
    assert!(
        page.body
            .contains("class=\"site-logo\" src=\"/site-logo?v=1\"")
    );
    assert!(!page.body.contains("brand-icon"));
    let general = server.get(&mut admin, "/admin/settings").await;
    assert!(!general.body.contains("name=\"logo\""));
    let svg = server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "x.svg", SVG)],
        )
        .await;
    assert!(svg.body.contains("There is a problem"));
}

fn library(
    slug_bytes: Vec<(&'static str, Vec<u8>)>,
) -> std::sync::Arc<bottleship::icons::FakeFetch> {
    let index = r#"[
        {"Name":"Plex","Reference":"plex","WebP":"Yes"},
        {"Name":"Evil","Reference":"evil","WebP":"Yes"},
        {"Name":"Chunky","Reference":"chunky","WebP":"Yes"},
        {"Name":"Wrong","Reference":"wrong","WebP":"Yes"}
    ]"#
    .to_string();
    std::sync::Arc::new(move |path: &str| {
        if path.ends_with("/index.json") {
            return Some(index.clone().into_bytes());
        }
        slug_bytes
            .iter()
            .find(|(slug, _)| path.ends_with(&format!("/webp/{slug}.webp")))
            .map(|(_, bytes)| bytes.clone())
    })
}

async fn first_row_id(server: &Server, admin: &mut Browser) -> String {
    let editor = server.get(admin, "/admin/pages/menu").await;
    editor
        .body
        .split("name=\"id\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("no rows: {}", editor.body))
        .to_string()
}

#[tokio::test]
async fn a_selfhst_icon_is_downloaded_on_pick_checked_stored_and_served() {
    let mut chunky = WEBP.to_vec();
    chunky.resize(256 * 1024 + 1, 0);
    let fetched = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
    let log = fetched.clone();
    let inner = library(vec![
        ("plex", WEBP.to_vec()),
        ("evil", SVG.to_vec()),
        ("chunky", chunky),
        ("wrong", PNG.to_vec()),
    ]);
    let fake: std::sync::Arc<bottleship::icons::FakeFetch> =
        std::sync::Arc::new(move |path: &str| {
            log.lock().unwrap().push(path.to_string());
            inner(path)
        });
    let server = Server::with_fetch(fake).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    let row = first_row_id(&server, &mut admin).await;

    // Searching reads only the index.
    let found = server
        .get(
            &mut admin,
            &format!("/admin/pages/menu/icon?id={row}&q=ple"),
        )
        .await;
    assert!(found.body.contains("selfhst:plex"), "{}", found.body);
    assert!(
        fetched
            .lock()
            .unwrap()
            .iter()
            .all(|path| path.ends_with("index.json"))
    );

    // A bad name is refused before any address is built from it.
    let before = fetched.lock().unwrap().len();
    for bad in [
        "..%2F..%2Fetc%2Fpasswd",
        "Plex",
        "plex.webp",
        "a%3Fb",
        "not-in-the-library",
    ] {
        let refused = server
            .post(
                &mut admin,
                "/admin/pages/menu/icon/pick",
                &format!("id={row}&icon=selfhst%3A{bad}"),
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{bad}");
        assert!(!refused.location_or_empty().contains("saved"), "{bad}");
    }
    let asked: Vec<String> = fetched.lock().unwrap()[before..].to_vec();
    assert!(
        asked.iter().all(|path| path.ends_with("index.json")),
        "a bad name led to a download: {asked:?}"
    );

    // SVG, oversize and wrong-bytes files from the library are refused.
    for slug in ["evil", "chunky", "wrong"] {
        let refused = server
            .post(
                &mut admin,
                "/admin/pages/menu/icon/pick",
                &format!("id={row}&icon=selfhst%3A{slug}"),
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{slug}");
        assert!(
            refused.body.contains("not kept") || refused.body.contains("could not reach"),
            "{slug}: {}",
            refused.body
        );
        let stored = server
            .get(&mut admin, &format!("/icon/selfhst/{slug}"))
            .await;
        assert_eq!(stored.status, StatusCode::NOT_FOUND, "{slug}");
    }

    // A good one is kept, used, and served by Bottleship itself.
    let picked = server
        .post(
            &mut admin,
            "/admin/pages/menu/icon/pick",
            &format!("id={row}&icon=selfhst%3Aplex"),
        )
        .await;
    assert_eq!(picked.location(), "/admin/pages/menu?notice=saved");
    let icon = server.get(&mut admin, "/icon/selfhst/plex").await;
    assert_eq!(icon.status, StatusCode::OK);
    assert_eq!(icon.header("content-type"), "image/webp");
    assert_eq!(icon.header("x-content-type-options"), "nosniff");
    assert_eq!(icon.bytes, WEBP);
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(sidebar_of(&page.body).contains("src=\"/icon/selfhst/plex\""));
    // Used a second time: no second download.
    let webps = fetched
        .lock()
        .unwrap()
        .iter()
        .filter(|path| path.contains("/webp/plex.webp"))
        .count();
    assert_eq!(webps, 1);
    server
        .post(
            &mut admin,
            "/admin/pages/menu/icon/pick",
            &format!("id={row}&icon=selfhst%3Aplex"),
        )
        .await;
    let webps = fetched
        .lock()
        .unwrap()
        .iter()
        .filter(|path| path.contains("/webp/plex.webp"))
        .count();
    assert_eq!(webps, 1);

    // Only the pinned library is ever asked.
    assert!(
        fetched
            .lock()
            .unwrap()
            .iter()
            .all(|path| path.starts_with("/gh/selfhst/icons@") && !path.contains(".."))
    );

    // Visitors can't read kept icons.
    let mut visitor = Browser::default();
    let denied = server.get(&mut visitor, "/icon/selfhst/plex").await;
    assert_ne!(denied.status, StatusCode::OK);
    assert!(denied.bytes.is_empty() || !denied.bytes.starts_with(b"RIFF"));
}

#[tokio::test]
async fn switching_downloads_off_blocks_the_fetch() {
    let fetched = std::sync::Arc::new(Mutex::new(0usize));
    let counter = fetched.clone();
    let inner = library(vec![("plex", WEBP.to_vec())]);
    let fake: std::sync::Arc<bottleship::icons::FakeFetch> =
        std::sync::Arc::new(move |path: &str| {
            *counter.lock().unwrap() += 1;
            inner(path)
        });
    let server = Server::with_fetch(fake).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    let row = first_row_id(&server, &mut admin).await;
    // Unticked: the form sends nothing for the box.
    let off = server.post(&mut admin, "/admin/settings/icons", "").await;
    assert_eq!(
        off.location(),
        "/admin/settings?notice=icons_saved#icons-heading"
    );

    let blocked = server
        .post(
            &mut admin,
            "/admin/pages/menu/icon/pick",
            &format!("id={row}&icon=selfhst%3Aplex"),
        )
        .await;
    assert_eq!(blocked.status, StatusCode::OK);
    assert!(blocked.body.contains("switched off"));
    let search = server
        .get(
            &mut admin,
            &format!("/admin/pages/menu/icon?id={row}&q=plex"),
        )
        .await;
    assert!(search.body.contains("switched off"));
    assert_eq!(*fetched.lock().unwrap(), 0, "something was downloaded");

    // Uploads still work, and only PNG or WebP.
    let bad = server
        .upload(
            &mut admin,
            "/admin/pages/menu/icon/upload",
            &[Part::Text("id", &row), Part::File("picture", "x.svg", SVG)],
        )
        .await;
    assert!(bad.body.contains("PNG or WebP"));
    let good = server
        .upload(
            &mut admin,
            "/admin/pages/menu/icon/upload",
            &[Part::Text("id", &row), Part::File("picture", "x.png", PNG)],
        )
        .await;
    assert_eq!(good.location(), "/admin/pages/menu?notice=saved");
    let served = server.get(&mut admin, "/icon/upload/1").await;
    assert_eq!(served.header("content-type"), "image/png");
}

#[tokio::test]
async fn the_credit_for_selfhst_is_on_the_branding_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin/branding").await;
    assert!(page.body.contains("Icons by selfh.st (CC BY 4.0)"));
}

#[tokio::test]
async fn static_files_are_served_with_the_right_types_and_only_those() {
    let server = Server::new().await;
    let mut visitor = Browser::default();
    let sprite = server.get(&mut visitor, "/static/icons/ui.svg").await;
    assert_eq!(sprite.status, StatusCode::OK);
    assert_eq!(sprite.header("content-type"), "image/svg+xml");
    assert!(sprite.body.contains("<symbol id=\"house\""));
    let script = server.get(&mut visitor, "/static/shell.js").await;
    assert_eq!(
        script.header("content-type"),
        "text/javascript; charset=utf-8"
    );
    let touch = server
        .get(&mut visitor, "/static/brand/apple-touch-icon.png")
        .await;
    assert_eq!(touch.header("content-type"), "image/png");
    for other in [
        "/static/icons/LICENSES.md",
        "/static/../Cargo.toml",
        "/static/nothing",
    ] {
        let missing = server.get(&mut visitor, other).await;
        assert_ne!(missing.status, StatusCode::OK, "{other}");
    }
}

impl Answer {
    fn location_or_empty(&self) -> &str {
        self.headers
            .get("location")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    }
}

// ----- review fixes -----------------------------------------------------------

impl Server {
    /// Saves an existing page again, with a new title and access.
    async fn resave_page(
        &self,
        admin: &mut Browser,
        id: &str,
        title: &str,
        slug: &str,
        access: &str,
    ) {
        let saved = self
            .upload(
                admin,
                "/admin/page",
                &[
                    Part::Text("id", id),
                    Part::Text("title", title),
                    Part::Text("slug", slug),
                    Part::Text("layout", "plain"),
                    Part::Text("body", "Some words."),
                    Part::Text("access", access),
                    Part::Text("description", ""),
                    Part::File("picture", "", b""),
                ],
            )
            .await;
        assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
    }
}

#[tokio::test]
async fn a_new_page_with_a_reused_number_gets_none_of_the_old_ones_choices() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let old = server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    let editor = server.get(&mut admin, "/admin/pages/menu").await;
    let row_id = editor
        .body
        .split("name=\"id\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    // Give it a name of its own, a picture, and switch it off.
    server
        .post(
            &mut admin,
            "/admin/pages/menu/save",
            &format!("id={row_id}&label=Old+label"),
        )
        .await;
    let picked = server
        .post(
            &mut admin,
            "/admin/pages/menu/icon/pick",
            &format!("id={row_id}&icon=ui%3Amegaphone"),
        )
        .await;
    assert_eq!(picked.location(), "/admin/pages/menu?notice=saved");
    server
        .post(&mut admin, "/admin/pages/delete", &format!("id={old}"))
        .await;

    // The next page takes the number again, with no visit to the editor between.
    let fresh = server
        .page(&mut admin, "News", "news", "everyone", false, "")
        .await;
    assert_eq!(fresh, old, "the number should be reused for this test");
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    let bar = sidebar_of(&page.body);
    assert!(bar.contains(">News<"), "{bar}");
    assert!(!bar.contains("Old label"), "{bar}");
    assert!(!bar.contains("#megaphone"), "the old icon came back: {bar}");
    let editor = server.get(&mut admin, "/admin/pages/menu").await;
    assert!(!editor.body.contains("Old label"));
    assert!(editor.body.contains("checked"), "the new item starts shown");
}

#[tokio::test]
async fn renaming_an_admins_only_page_and_opening_it_shows_only_the_new_name() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server
        .page(&mut admin, "Draft plans", "plans", "admins", false, "")
        .await;
    // Opening the editor makes its row, as an admin always does.
    server.get(&mut admin, "/admin/pages/menu").await;
    server
        .resave_page(&mut admin, &id, "Garden notes", "plans", "admins")
        .await;
    server
        .resave_page(&mut admin, &id, "Garden notes", "plans", "signed_in")
        .await;
    let mut robin = server.member(&mut admin, "robin").await;
    let page = server.get(&mut robin, "/dashboards?all=1").await;
    let bar = sidebar_of(&page.body);
    assert!(bar.contains(">Garden notes<"), "{bar}");
    assert!(!page.body.contains("Draft plans"), "the old name leaked");
}

#[tokio::test]
async fn a_member_does_not_see_an_admins_only_link_until_it_is_opened_to_them() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let added = server
        .post(
            &mut admin,
            "/admin/pages/menu/link",
            "link_label=Docs&link_url=https%3A%2F%2Fexample.com%2Fdocs",
        )
        .await;
    assert_eq!(added.location(), "/admin/pages/menu?notice=link_added");
    let mut robin = server.member(&mut admin, "robin").await;

    let page = server.get(&mut robin, "/dashboards?all=1").await;
    assert!(!page.body.contains("example.com/docs"), "{}", page.body);
    let mine = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(sidebar_of(&mine.body).contains("https://example.com/docs"));

    // The editor shows the choice, starting at admins only.
    let editor = server.get(&mut admin, "/admin/pages/menu").await;
    assert!(editor.body.contains("Who sees this link"));
    assert!(!editor.body.contains("Anyone signed in sees it"));
    let row_id = editor
        .body
        .split("name=\"id\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    server
        .post(
            &mut admin,
            "/admin/pages/menu/save",
            &format!("id={row_id}&label=Docs&shown=1&access=signed_in"),
        )
        .await;
    let page = server.get(&mut robin, "/dashboards?all=1").await;
    assert!(page.body.contains("example.com/docs"));
    // Visitors see no sidebar at all.
    let mut visitor = Browser::default();
    let login = server.get(&mut visitor, "/login").await;
    assert!(!login.body.contains("example.com/docs"));
}

#[tokio::test]
async fn a_sidebar_name_with_a_nul_or_direction_mark_is_refused_not_a_500() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for bad in ["a%00b", "a%E2%80%AEb"] {
        let refused = server
            .post(
                &mut admin,
                "/admin/pages/menu/link",
                &format!("link_label={bad}&link_url=https%3A%2F%2Fexample.com%2F"),
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{bad}");
        assert!(refused.body.contains("There is a problem"), "{bad}");
    }
}

#[tokio::test]
async fn a_member_does_not_see_an_app_they_may_not_open() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Written straight to the database: online, adding an app needs an admin
    // with two-factor, and apps only show in the sidebar once online.
    server
        .db
        .call(|db| {
            for (name, address, access) in [
                ("Secret App", "secret.example.com", "admins"),
                ("Shared App", "shared.example.com", "signed_in"),
            ] {
                db.execute(
                    "INSERT INTO apps (name, address, upstream, visibility, created_at)
                     VALUES (?1, ?2, 'localhost:8096', ?3, 1)",
                    (name, address, access),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    server.member(&mut admin, "robin").await;
    server.go_online().await;
    let mut robin = server.signed_in("robin", ROBIN_PASSWORD).await;
    let page = server.get(&mut robin, "/dashboards?all=1").await;
    let bar = sidebar_of(&page.body);
    assert!(bar.contains("shared.example.com"), "{bar}");
    assert!(bar.contains(">Shared App<"), "{bar}");
    assert!(!page.body.contains("Secret App"), "{bar}");
    assert!(!page.body.contains("secret.example.com"), "{bar}");
}

#[tokio::test]
async fn someone_who_must_choose_a_password_still_gets_the_files_the_page_needs() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let made = server
        .post(
            &mut admin,
            "/admin/users/new",
            "username=kim&password=a+starting+password&password_again=a+starting+password&role=member",
        )
        .await;
    assert_eq!(made.location(), "/admin/users?notice=created");
    let mut kim = server.signed_in("kim", "a starting password").await;
    let sent = server.get(&mut kim, "/dashboards").await;
    assert!(
        sent.location()
            .starts_with("/account?notice=choose_password")
    );
    for open in [
        "/static/bottleship.css",
        "/static/shell.js",
        "/static/icons/ui.svg",
        "/favicon.ico",
    ] {
        let file = server.get(&mut kim, open).await;
        assert!(
            !file.location_or_empty().starts_with("/account"),
            "{open} was sent to the password form"
        );
    }
    let css = server.get(&mut kim, "/static/bottleship.css").await;
    assert_eq!(css.status, StatusCode::OK);
}

#[tokio::test]
async fn a_refused_branding_form_changes_nothing() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .post(
            &mut admin,
            "/admin/branding",
            "site_name=Lab&tagline=Everything",
        )
        .await;
    let long_tagline = "t".repeat(81);
    let refused = server
        .post(
            &mut admin,
            "/admin/branding",
            &format!("site_name=Changed&tagline={long_tagline}"),
        )
        .await;
    assert!(refused.body.contains("80 characters or fewer"));
    let page = server.get(&mut admin, "/admin/users").await;
    assert!(page.body.contains("\u{2013} Lab</title>"), "{}", page.body);
    assert!(!page.body.contains("\u{2013} Changed</title>"));
    assert!(page.body.contains("Everything"));
}

#[tokio::test]
async fn the_colour_cookie_is_http_only_and_host_locked_online() {
    let server = Server::new().await;
    let mut visitor = Browser::default();
    let chose = server
        .post(&mut visitor, "/account/view", "mode=dark&back=%2Flogin")
        .await;
    let cookie = chose.header("set-cookie");
    assert!(cookie.starts_with("bs_mode=dark;"), "{cookie}");
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    assert!(!cookie.contains("Secure"), "{cookie}");

    server.go_online().await;
    let mut online = Browser::default();
    let chose = server
        .post(&mut online, "/account/view", "mode=dark&back=%2Flogin")
        .await;
    let cookie = chose.header("set-cookie");
    assert!(cookie.starts_with("__Host-bs_mode=dark;"), "{cookie}");
    assert!(
        cookie.contains("HttpOnly") && cookie.contains("Secure"),
        "{cookie}"
    );
    // The browser sends it back and the page honours it; a plain name is not read.
    let page = server.get(&mut online, "/login").await;
    assert!(page.body.contains("data-mode=\"dark\""));
    let mut plain = Browser::default();
    let page = server
        .send(
            &mut plain,
            Method::GET,
            ONLINE,
            "/login",
            &[("cookie", "bs_mode=dark")],
            Vec::new(),
        )
        .await;
    assert!(!page.body.contains("data-mode="));
}

#[tokio::test]
async fn banners_sit_inside_the_page_body_beside_the_sidebar() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin").await;
    let body_at = page.body.find("<div class=\"page-body").unwrap();
    let main_at = page.body.find("<main").unwrap();
    assert!(body_at < main_at);
}

#[tokio::test]
async fn the_account_menu_has_a_name_and_pictures_skip_the_frame_lookups() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(
        page.body.contains("aria-label=\"Account menu for Sam\""),
        "{}",
        page.body
    );
    // Default has a light grey side as well as its dark one (#478:
    // "light grey" for anyone who picks light), so it has the light/dark
    // button, like every two-sided theme (tests/themes.rs).
    assert!(page.body.contains("class=\"mode-form\""));
}

// ----- app tile icons -------------------------------------------------------

#[tokio::test]
async fn a_tile_gets_an_icon_and_only_those_who_may_see_the_tile_get_its_picture() {
    let server = Server::with_fetch(library(vec![("plex", WEBP.to_vec())])).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let added = server
        .post(&mut admin, "/admin/dashboards", "add=1&name=Family")
        .await;
    let board = added
        .location()
        .trim_start_matches("/admin/dashboard?id=")
        .trim_end_matches("&notice=added")
        .to_string();
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={board}&name=Family&access=everyone&public_ok=1"),
        )
        .await;
    for form in [
        "kind=app&title=Plex&address=http%3A%2F%2F127.0.0.1%3A9%2F&width=1&height=1&access=same",
        "kind=link&title=Secret&address=https%3A%2F%2Fsecret.lan&width=1&height=1&access=admins",
        "kind=note&title=Rules&body=Be+kind.&width=1&height=1&access=same",
    ] {
        let added = server
            .post(
                &mut admin,
                "/admin/dashboard/tile/add",
                &format!("dashboard={board}&{form}"),
            )
            .await;
        assert!(added.location().ends_with("notice=tile_added"), "{form}");
    }
    let editor = server
        .get(&mut admin, &format!("/admin/dashboard?id={board}"))
        .await;
    let tiles: Vec<String> = editor
        .body
        .split("data-tile=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_string)
        .collect();
    let (plex, secret, note) = (&tiles[0], &tiles[1], &tiles[2]);
    assert!(
        editor
            .body
            .contains(&format!("/admin/dashboard/tile/icon?id={plex}"))
    );
    assert!(
        !editor
            .body
            .contains(&format!("/admin/dashboard/tile/icon?id={note}")),
        "a note has no icon"
    );

    // The same picker; a selfh.st icon downloads on pick.
    let picker = server
        .get(
            &mut admin,
            &format!("/admin/dashboard/tile/icon?id={plex}&q=plex"),
        )
        .await;
    assert!(picker.body.contains("selfhst:plex"), "{}", picker.body);
    assert!(
        picker
            .body
            .contains("action=\"/admin/dashboard/tile/icon/pick\"")
    );
    for (tile, icon) in [(plex, "selfhst%3Aplex"), (secret, "selfhst%3Aplex")] {
        let picked = server
            .post(
                &mut admin,
                "/admin/dashboard/tile/icon/pick",
                &format!("id={tile}&icon={icon}"),
            )
            .await;
        assert_eq!(
            picked.location(),
            format!("/admin/dashboard?id={board}&notice=tile_saved")
        );
    }
    // Not kept, unknown, or a note: refused.
    for (tile, icon) in [
        (plex, "selfhst%3Anope"),
        (plex, "ui%3Anot-an-icon"),
        (note, "ui%3Ahouse"),
    ] {
        let refused = server
            .post(
                &mut admin,
                "/admin/dashboard/tile/icon/pick",
                &format!("id={tile}&icon={icon}"),
            )
            .await;
        assert!(
            !refused.location_or_empty().contains("tile_saved"),
            "{tile} {icon}"
        );
    }

    // A visitor sees the public tile's icon, served through the tile.
    let mut visitor = Browser::default();
    let page = server
        .get(&mut visitor, &format!("/dashboard?id={board}"))
        .await;
    let wanted = format!("/dashboard/tile-icon?id={board}&amp;tile={plex}&amp;icon=selfhst:plex");
    assert!(page.body.contains(&wanted), "{}", page.body);
    assert!(!page.body.contains("Secret"));
    let picture = server
        .get(
            &mut visitor,
            &format!("/dashboard/tile-icon?id={board}&tile={plex}&icon=selfhst:plex"),
        )
        .await;
    assert_eq!(picture.status, StatusCode::OK);
    assert_eq!(picture.bytes, WEBP);
    assert_eq!(picture.header("x-content-type-options"), "nosniff");
    assert!(picture.header("cache-control").starts_with("private"));
    // Not for a tile they can't see, one without a picture, or a made-up one.
    for tile in [secret.as_str(), note.as_str(), "99999"] {
        let denied = server
            .get(
                &mut visitor,
                &format!("/dashboard/tile-icon?id={board}&tile={tile}&icon=selfhst:plex"),
            )
            .await;
        assert_eq!(denied.status, StatusCode::NOT_FOUND, "{tile}");
        assert!(denied.bytes.is_empty() || !denied.bytes.starts_with(b"RIFF"));
    }
    // The admin may see the admins-only one.
    let theirs = server
        .get(
            &mut admin,
            &format!("/dashboard/tile-icon?id={board}&tile={secret}&icon=selfhst:plex"),
        )
        .await;
    assert_eq!(theirs.status, StatusCode::OK);

    // An address naming another icon (one kept from before) is a 404.
    for other in ["upload:1", "selfhst:other", ""] {
        let stale = server
            .get(
                &mut visitor,
                &format!("/dashboard/tile-icon?id={board}&tile={plex}&icon={other}"),
            )
            .await;
        assert_eq!(stale.status, StatusCode::NOT_FOUND, "{other}");
    }

    // A tile on a dashboard only signed-in people see: not through the
    // public dashboard's number, and not through its own (a plain 404, not
    // a sign-in page).
    let added = server
        .post(&mut admin, "/admin/dashboards", "add=1&name=Private")
        .await;
    let private = added
        .location()
        .trim_start_matches("/admin/dashboard?id=")
        .trim_end_matches("&notice=added")
        .to_string();
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={private}&name=Private&access=signed_in"),
        )
        .await;
    server
        .post(
            &mut admin,
            "/admin/dashboard/tile/add",
            &format!("dashboard={private}&kind=app&title=Hidden&address=http%3A%2F%2F127.0.0.1%3A9%2F&width=1&height=1&access=same"),
        )
        .await;
    let editor = server
        .get(&mut admin, &format!("/admin/dashboard?id={private}"))
        .await;
    let hidden = editor
        .body
        .split("data-tile=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    server
        .post(
            &mut admin,
            "/admin/dashboard/tile/icon/pick",
            &format!("id={hidden}&icon=selfhst%3Aplex"),
        )
        .await;
    for asked in [
        format!("/dashboard/tile-icon?id={board}&tile={hidden}&icon=selfhst:plex"),
        format!("/dashboard/tile-icon?id={private}&tile={hidden}&icon=selfhst:plex"),
    ] {
        let denied = server.get(&mut visitor, &asked).await;
        assert_eq!(denied.status, StatusCode::NOT_FOUND, "{asked}");
    }
    let signed_in = server
        .get(
            &mut admin,
            &format!("/dashboard/tile-icon?id={private}&tile={hidden}&icon=selfhst:plex"),
        )
        .await;
    assert_eq!(signed_in.status, StatusCode::OK);

    // "Standard" removes it.
    server
        .post(
            &mut admin,
            "/admin/dashboard/tile/icon/pick",
            &format!("id={plex}&icon="),
        )
        .await;
    let gone = server
        .get(
            &mut visitor,
            &format!("/dashboard/tile-icon?id={board}&tile={plex}&icon=selfhst:plex"),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

// ----- step 44: the Network page ---------------------------------------------

/// A router connection and what it saw, put straight into the database.
async fn seen_by_router(server: &Server, devices: Vec<bottleship::integrations::devices::Device>) {
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO app_connections (id, name, kind, address, created_at)
                 VALUES (1, 'Router', 'openwrt', 'http://192.168.1.1', 1)",
                [],
            )?;
            bottleship::network::record(db, "connection:1", &devices, now())?;
            Ok(())
        })
        .await
        .unwrap();
}

fn a_device(mac: &str, name: &str) -> bottleship::integrations::devices::Device {
    bottleship::integrations::devices::Device {
        mac: mac.to_string(),
        name: Some(name.to_string()),
        ips: vec!["192.168.1.40".parse().unwrap()],
        kind: Some(bottleship::integrations::devices::Kind::Wireless),
        uplink: None,
        signal: Some(-60),
        maker: None,
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Default::default(),
    }
}

/// Network plan, part 3: a mesh access point hangs from a dashed line, the
/// devices on an access point too; cables are solid. A legend says so.
#[tokio::test]
async fn the_map_draws_wifi_links_dashed_and_says_what_the_lines_mean() {
    use bottleship::integrations::devices::{Device, Kind, Now};
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let gear = |mac: &str, kind: Kind, uplink: Option<&str>, wireless: Option<bool>| Device {
        mac: mac.into(),
        name: Some(mac.into()),
        ips: Vec::new(),
        kind: Some(kind),
        uplink: uplink.map(Into::into),
        signal: None,
        maker: None,
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Now {
            wireless_link: wireless,
            ..Default::default()
        },
    };
    seen_by_router(
        &server,
        vec![
            gear("02:00:00:00:00:01", Kind::Router, None, Some(false)),
            gear(
                "02:00:00:00:00:02",
                Kind::Switch,
                Some("02:00:00:00:00:01"),
                Some(false),
            ),
            gear(
                "02:00:00:00:00:03",
                Kind::AccessPoint,
                Some("02:00:00:00:00:02"),
                Some(true),
            ),
            gear(
                "02:00:00:00:00:04",
                Kind::Wireless,
                Some("02:00:00:00:00:03"),
                None,
            ),
        ],
    )
    .await;
    let page = server.get(&mut admin, "/admin/network-map").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(
        page.body.matches("net-node net-wireless").count(),
        1,
        "{}",
        page.body
    );
    assert_eq!(
        page.body.matches("net-card-wifi").count(),
        1,
        "{}",
        page.body
    );
    for words in [">Cable<", ">Wi-Fi<", ">Offline<"] {
        assert!(page.body.contains(words), "{words}");
    }
    // Part 4: the side panel's script and words; each device still links to
    // its own page, which is what opens without the script.
    assert!(page.body.contains("src=\"/static/network-panel.js\""));
    assert!(page.body.contains("data-net-panel-close=\"Close\""));
    assert!(
        page.body
            .contains("href=\"/admin/network/device?mac=02:00:00:00:00:03\"")
    );
    let mut stranger = Browser::default();
    let script = server.get(&mut stranger, "/static/network-panel.js").await;
    assert_eq!(script.status, StatusCode::OK);
    assert!(script.header("content-type").starts_with("text/javascript"));
    assert!(script.body.contains("DOMParser"));
    assert!(
        !script.body.contains("innerHTML"),
        "never as an HTML string"
    );
}

/// Network, Analytics (2026-12-22): says so while the history is off, adds
/// up what was kept, and is for admins only.
#[tokio::test]
async fn network_analytics_adds_up_the_kept_traffic() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seen_by_router(
        &server,
        vec![a_device("02:00:00:00:00:01", "<b>Living room TV</b>")],
    )
    .await;
    let address = "/admin/network-map?tab=analytics";
    let off = server.get(&mut admin, address).await;
    assert_eq!(off.status, StatusCode::OK);
    assert!(off.body.contains("Network history is off."));
    server
        .db
        .call(|db| {
            bottleship::network::history::set_days(db, 30)?;
            let now: i64 = db.query_row("SELECT unixepoch()", [], |row| row.get(0))?;
            let at = now - now.rem_euclid(300) - 900;
            db.execute(
                "INSERT INTO network_samples (at, mac, down, up)
                 VALUES (?1, '02:00:00:00:00:01', 1048576, 524288)",
                [at],
            )
        })
        .await
        .unwrap();
    for time in ["day", "week", "month"] {
        let page = server
            .get(&mut admin, &format!("{address}&time={time}"))
            .await;
        assert_eq!(page.status, StatusCode::OK, "{time}");
        // 1 MB a second for five minutes, and half as much up.
        assert!(page.body.contains("300 MB"), "{time}: {}", page.body);
        assert!(page.body.contains("150 MB"), "{time}");
        assert!(page.body.contains("Biggest devices"), "{time}");
        assert!(!page.body.contains("<b>Living room TV"), "{time}");
        // Nothing is known about the time before, so nothing is compared.
        assert!(!page.body.contains("than the"), "{time}");
    }
    let mut robin = server.member(&mut admin, "robin").await;
    let refused = server.get(&mut robin, address).await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("Biggest devices"));
}

#[tokio::test]
async fn the_network_page_lists_devices_for_admins_only_and_names_stay_text() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let empty = server.get(&mut admin, "/admin/network").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(
        empty
            .body
            .contains("Nothing that lists your devices is connected yet")
    );
    // Every app that lists devices is named (#682), on the map too.
    let map = server.get(&mut admin, "/admin/network-map").await;
    for key in [
        "mikrotik", "omada", "openwrt", "opnsense", "pfsense", "pihole", "unifi", "unifi-os",
    ] {
        let link = format!("/admin/connections?kind={key}#connection-form");
        assert!(empty.body.contains(&link), "{key}");
        assert!(map.body.contains(&link), "{key}");
    }
    seen_by_router(
        &server,
        vec![a_device("02:00:00:00:00:01", "<script>alert(1)</script>")],
    )
    .await;
    // The devices are on the Network page (2026-12-14); Network settings
    // keeps the settings.
    let page = server
        .get(&mut admin, "/admin/network-map?tab=clients")
        .await;
    assert!(page.body.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!page.body.contains("<script>alert(1)"));
    assert!(page.body.contains("02:00:00:00:00:01"));
    assert!(page.body.contains("192.168.1.40"));
    assert!(page.body.contains(">New<"));
    // Step 52: a private address has no maker; a real one gets the IEEE's.
    let private = server
        .get(&mut admin, "/admin/network/device?mac=02:00:00:00:00:01")
        .await;
    assert!(
        !private
            .body
            .contains("The public list of hardware address makers")
    );
    seen_by_router(&server, vec![a_device("b8:27:eb:00:00:01", "pi")]).await;
    let one = server
        .get(&mut admin, "/admin/network/device?mac=b8:27:eb:00:00:01")
        .await;
    assert!(one.body.contains("Raspberry Pi Foundation"));
    assert!(
        one.body
            .contains("The public list of hardware address makers")
    );
    assert!(one.body.contains("Where the name is from"));
    // A member can't open it.
    let mut robin = server.member(&mut admin, "robin").await;
    let refused = server
        .get(&mut robin, "/admin/network-map?tab=clients")
        .await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("02:00:00:00:00:01"));
    let refused = server
        .post(
            &mut robin,
            "/admin/network/forget",
            "mac=02%3A00%3A00%3A00%3A00%3A01",
        )
        .await;
    assert!(
        refused.status != StatusCode::SEE_OTHER
            || refused.location() != "/admin/network-map?notice=forgotten"
    );
    let still: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM network_devices", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(still, 2);
}

/// The Import page (2026-12-14): Scanopy's names go to devices that have
/// none; a name given here stays.
#[tokio::test]
async fn scanopys_names_go_to_devices_without_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seen_by_router(
        &server,
        vec![
            a_device("02:00:00:00:00:01", "android-5f2a"),
            a_device("02:00:00:00:00:02", "esp-1"),
        ],
    )
    .await;
    server
        .post(
            &mut admin,
            "/admin/network/device",
            "mac=02%3A00%3A00%3A00%3A00%3A02&name=Porch+light&place=Porch",
        )
        .await;
    let file = br#"{"success":true,"data":[
        {"name":"Robin's phone","ip_addresses":[{"ip_address":"10.9.9.9","mac_address":"02:00:00:00:00:01"}]},
        {"name":"Other","ip_addresses":[{"ip_address":"10.9.9.8","mac_address":"02:00:00:00:00:02"}]},
        {"name":"Gone","ip_addresses":[{"ip_address":"10.9.9.7","mac_address":"02:00:00:00:00:03"}]}]}"#;
    let read = server
        .upload(
            &mut admin,
            "/admin/import/devices",
            &[Part::File("file", "hosts.json", file)],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(read.body.contains("android-5f2a"), "{}", read.body);
    assert!(read.body.contains("1 device already has a name here"));
    assert!(
        read.body
            .contains("1 named host in the file isn't on Network.")
    );
    let saved = server
        .post(
            &mut admin,
            "/admin/import/devices/confirm",
            "device=020000000001-Robin%27s+phone&device=020000000002-Other",
        )
        .await;
    assert!(saved.status.is_redirection(), "{}", saved.body);
    let names: Vec<Option<String>> = server
        .db
        .read(|db| {
            db.prepare("SELECT name FROM network_devices ORDER BY mac")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(
        names,
        [Some("Robin's phone".into()), Some("Porch light".into())]
    );
}

#[tokio::test]
async fn homelables_map_is_shown_first_and_fills_only_what_is_unset() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seen_by_router(&server, vec![a_device("02:00:00:00:00:01", "android-5f2a")]).await;
    // Matched by the address the router gave it.
    let address = server
        .db
        .read(|db| Ok(bottleship::network::list(db, None)?[0].ips[0].clone()))
        .await
        .unwrap();
    let file = format!("- nodeType: nas\n  label: Attic NAS\n  ipAddress: {address}\n  notes: x\n");
    let read = server
        .upload(
            &mut admin,
            "/admin/import/homelable",
            &[Part::File("file", "homelab.yaml", file.as_bytes())],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(read.body.contains("Attic NAS"), "{}", read.body);
    assert!(
        read.body
            .contains("name=\"notes\" value=\"02:00:00:00:00:01|x\""),
        "{}",
        read.body
    );
    let saved = server
        .post(
            &mut admin,
            "/admin/import/homelable/confirm",
            "device=02%3A00%3A00%3A00%3A00%3A01%7C100%7C200%7Cstorage%7C%7CAttic+NAS\
             &notes=02%3A00%3A00%3A00%3A00%3A01%7Cx",
        )
        .await;
    assert!(saved.status.is_redirection(), "{}", saved.body);
    let (name, spots) = server
        .db
        .read(|db| {
            Ok((
                bottleship::network::list(db, None)?[0].name.clone(),
                bottleship::network::diagram::list(db)?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(name.as_deref(), Some("Attic NAS"));
    assert_eq!((spots[0].x, spots[0].y), (100, 200));
    let notes = server
        .db
        .read(|db| bottleship::network::own::notes(db, "02:00:00:00:00:01"))
        .await
        .unwrap();
    assert_eq!(notes.as_deref(), Some("x"));
}

#[tokio::test]
async fn a_device_has_several_tags_and_the_list_can_be_narrowed_to_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seen_by_router(
        &server,
        vec![
            a_device("02:00:00:00:00:01", "attic-nas"),
            a_device("02:00:00:00:00:02", "printer"),
        ],
    )
    .await;
    let save = "mac=02%3A00%3A00%3A00%3A00%3A01&name=&place=&notes=";
    for new in ["Attic", "Backup"] {
        let tags = server
            .db
            .read(bottleship::network::tags::list)
            .await
            .unwrap();
        let ticked: String = tags.iter().map(|tag| format!("&tag={}", tag.id)).collect();
        let saved = server
            .post(
                &mut admin,
                "/admin/network/device",
                &format!("{save}{ticked}&new_tag={new}&new_tag_colour=teal"),
            )
            .await;
        assert!(saved.status.is_redirection(), "{}", saved.body);
    }
    let tags = server
        .db
        .read(bottleship::network::tags::list)
        .await
        .unwrap();
    assert_eq!(tags.len(), 2);
    let list = server
        .get(
            &mut admin,
            &format!("/admin/network-map?tab=clients&tag={}", tags[0].id),
        )
        .await;
    assert!(
        list.body.contains("class=\"monitor-tag tag-teal\""),
        "{}",
        list.body
    );
    assert!(list.body.contains("attic-nas"));
    assert!(!list.body.contains(">printer<"), "{}", list.body);
    // A tag only gear has can't narrow a list that has no gear.
    let mut router = a_device("02:00:00:00:00:03", "core");
    router.kind = Some(bottleship::integrations::devices::Kind::Router);
    seen_by_router(&server, vec![router]).await;
    let saved = server
        .post(
            &mut admin,
            "/admin/network/device",
            "mac=02%3A00%3A00%3A00%3A00%3A03&name=&place=&notes=&new_tag=Cellar&new_tag_colour=red",
        )
        .await;
    assert!(saved.status.is_redirection(), "{}", saved.body);
    let list = server
        .get(&mut admin, "/admin/network-map?tab=clients")
        .await;
    assert!(list.body.contains(">Attic<"), "{}", list.body);
    assert!(!list.body.contains("Cellar"), "{}", list.body);
    let mut member = server.member(&mut admin, "robin").await;
    let refused = server
        .get(&mut member, "/admin/network-map?tab=clients")
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert!(!refused.body.contains("Attic"));
}

#[tokio::test]
async fn an_admins_notes_and_links_stay_until_the_device_is_forgotten() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seen_by_router(
        &server,
        vec![
            a_device("02:00:00:00:00:01", "attic-nas"),
            a_device("02:00:00:00:00:02", "printer"),
        ],
    )
    .await;
    let device = "/admin/network/device?mac=02-00-00-00-00-01";
    let saved = server
        .post(
            &mut admin,
            "/admin/network/device",
            "mac=02%3A00%3A00%3A00%3A00%3A01&name=&place=&notes=Top+shelf%0D%0ABlue+cable",
        )
        .await;
    assert!(saved.status.is_redirection(), "{}", saved.body);
    let one = server.get(&mut admin, device).await;
    assert!(one.body.contains("Top shelf\nBlue cable"), "{}", one.body);
    // Too long: said, and what was there stays.
    let long = format!(
        "mac=02%3A00%3A00%3A00%3A00%3A01&name=&place=&notes={}",
        "x".repeat(1001)
    );
    let refused = server
        .post(&mut admin, "/admin/network/device", &long)
        .await;
    assert!(
        refused
            .body
            .contains("Notes can be up to 1,000 characters."),
        "{}",
        refused.body
    );
    for spot in ["01", "02"] {
        server
            .post(
                &mut admin,
                "/admin/network/diagram",
                &format!("do=place&mac=02%3A00%3A00%3A00%3A00%3A{spot}"),
            )
            .await;
    }
    let linked = server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=link&mac=02%3A00%3A00%3A00%3A00%3A02&to=02%3A00%3A00%3A00%3A00%3A01&label=scans",
        )
        .await;
    assert!(linked.status.is_redirection(), "{}", linked.body);
    let map = server
        .get(&mut admin, "/admin/network-map?tab=diagram")
        .await;
    assert!(map.body.contains("class=\"diagram-own\""), "{}", map.body);
    assert!(map.body.contains("scans"));
    // Members see neither page.
    let mut member = server.member(&mut admin, "robin").await;
    for path in [device, "/admin/network-map?tab=diagram"] {
        let page = server.get(&mut member, path).await;
        assert_eq!(page.status, StatusCode::FORBIDDEN, "{path}: {}", page.body);
        assert!(!page.body.contains("Top shelf"), "{}", page.body);
        assert!(!page.body.contains("diagram-own"), "{}", page.body);
    }
    server
        .post(
            &mut admin,
            "/admin/network/forget",
            "mac=02%3A00%3A00%3A00%3A00%3A01",
        )
        .await;
    let left = server
        .db
        .read(bottleship::network::own::links)
        .await
        .unwrap();
    assert!(left.is_empty());
}

#[tokio::test]
async fn an_admin_names_marks_and_forgets_a_device() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seen_by_router(&server, vec![a_device("02:00:00:00:00:01", "android-5f2a")]).await;
    let one = server
        .get(&mut admin, "/admin/network/device?mac=02-00-00-00-00-01")
        .await;
    assert_eq!(one.status, StatusCode::OK);
    assert!(one.body.contains("android-5f2a"));
    let clients = server
        .get(&mut admin, "/admin/network-map?tab=clients")
        .await;
    assert!(
        clients.body.contains("class=\"net-new\""),
        "{}",
        clients.body
    );
    let saved = server
        .post(
            &mut admin,
            "/admin/network/device",
            "mac=02%3A00%3A00%3A00%3A00%3A01&name=Robin%27s+phone&place=Upstairs&known=1",
        )
        .await;
    assert_eq!(saved.location(), "/admin/network-map?notice=saved");
    let page = server
        .get(&mut admin, "/admin/network-map?tab=clients")
        .await;
    assert!(page.body.contains("Robin&#39;s phone") || page.body.contains("Robin's phone"));
    assert!(page.body.contains("Upstairs"));
    // The badge: "New" is also the name of a filter on this page.
    assert!(!page.body.contains("class=\"net-new\""), "{}", page.body);
    // Too long: said, and nothing changes.
    let long = format!(
        "mac=02%3A00%3A00%3A00%3A00%3A01&name={}&place=",
        "x".repeat(65)
    );
    let refused = server
        .post(&mut admin, "/admin/network/device", &long)
        .await;
    assert!(
        refused
            .body
            .contains("The name can be up to 64 characters.")
    );
    let forgot = server
        .post(
            &mut admin,
            "/admin/network/forget",
            "mac=02%3A00%3A00%3A00%3A00%3A01",
        )
        .await;
    assert_eq!(forgot.location(), "/admin/network-map?notice=forgotten");
    let page = server
        .get(&mut admin, "/admin/network-map?tab=clients")
        .await;
    assert!(!page.body.contains("02:00:00:00:00:01"));
    // Activity log has both changes.
    let activity = server.get(&mut admin, "/admin/activity").await;
    assert!(activity.body.contains("02:00:00:00:00:01 forgotten"));
}

/// Forgetting all network history can't be undone, so it asks first
/// (settings review, 2026-12-14).
#[tokio::test]
async fn forgetting_network_history_asks_first() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let asked = server
        .post(&mut admin, "/admin/network/history/forget", "")
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    assert!(
        asked.body.contains("name=\"sure\" value=\"1\""),
        "{}",
        asked.body
    );
    let done = server
        .post(&mut admin, "/admin/network/history/forget", "sure=1")
        .await;
    assert_eq!(done.location(), "/admin/network?notice=history-forgotten");
}

#[tokio::test]
async fn the_network_page_is_a_tree_from_the_internet_down_with_filters() {
    use bottleship::integrations::devices::{Device, Kind};
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut devices = vec![Device {
        mac: "02:00:00:00:00:aa".into(),
        name: Some("<b>switch</b>".into()),
        ips: Vec::new(),
        kind: Some(Kind::Switch),
        uplink: None,
        signal: None,
        maker: None,
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Default::default(),
    }];
    for n in 0..15u8 {
        devices.push(Device {
            mac: format!("02:00:00:00:01:{n:02x}"),
            name: Some(format!("phone {n:02}")),
            ips: Vec::new(),
            kind: Some(Kind::Wireless),
            uplink: Some("02:00:00:00:00:aa".into()),
            signal: None,
            maker: None,
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Default::default(),
        });
    }
    seen_by_router(&server, devices).await;
    let page = server.get(&mut admin, "/admin/network-map").await;
    assert_eq!(page.status, StatusCode::OK);
    // 2026-11-25: a complete redesign: a tree from the internet down,
    // each switch a card with the devices on it.
    assert!(page.body.contains("class=\"net-tree\""), "{}", page.body);
    assert!(page.body.contains(">Internet<"));
    assert!(page.body.contains("&lt;b&gt;switch&lt;/b&gt;"));
    assert!(!page.body.contains("<b>switch</b>"));
    assert!(page.body.contains("15/15 online"), "{}", page.body);
    assert!(page.body.contains("phone 00"));
    // Eight on the card, the other seven fold away.
    assert!(page.body.contains("Show all 7"));
    assert!(page.body.contains(">New<"), "not marked known yet");
    // Filters: nothing is offline; a bad word shows everything.
    let offline = server
        .get(&mut admin, "/admin/network-map?show=offline")
        .await;
    // Hidden from the map, but Find still knows it (#594).
    let (before, rest) = offline
        .body
        .split_once("data-net-find-data")
        .expect("Find's data");
    let (find, after) = rest.split_once("</script>").expect("its end");
    assert!(!before.contains("phone 00") && !after.contains("phone 00"));
    assert!(find.contains("phone 00"), "{find}");
    let odd = server
        .get(&mut admin, "/admin/network-map?show=%3Cscript%3E")
        .await;
    assert_eq!(odd.status, StatusCode::OK);
    assert!(!odd.body.contains("<script>"));
    assert!(odd.body.contains("phone 00"));
    // 2026-11-25: the map is its own page; Network settings keeps the
    // devices to name and forget, and links to the map.
    assert!(!page.body.contains("settings-layout"), "not in Settings");
    let settings = server.get(&mut admin, "/admin/network").await;
    assert!(settings.body.contains("settings-layout"));
    assert!(!settings.body.contains("<svg class=\"netmap\""));
    // The map is a Ghostship page (2026-12-18): Settings links to it
    // only once a machine is paired.
    assert!(!settings.body.contains("href=\"/admin/network-map\""));
    pair_machine(&server, "stats").await;
    let settings = server.get(&mut admin, "/admin/network").await;
    assert!(settings.body.contains("href=\"/admin/network-map\""));
    let mut robin = server.member(&mut admin, "robin").await;
    let refused = server.get(&mut robin, "/admin/network-map").await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("phone 14"));
}

/// 2026-11-20: the menu's sections are Site, Accounts, Server and System,
/// in that order, each with its pages in the plan's order; Sidebar, Jellyfin
/// and Plex are no longer in it. Admin home lists the same.
#[tokio::test]
async fn the_menu_has_site_accounts_server_and_system_in_order() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin/pages").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let menu = settings_menu_of(&page.body);
    let order = [
        // The site's name where "Site" was (step 48a), then its pages; what
        // every site shares comes after.
        "Bottleship</p>",
        "href=\"/admin/site\"",
        "href=\"/admin/landing\"",
        "href=\"/admin/dashboards\"",
        "href=\"/admin/pages\"",
        "href=\"/admin/look\"",
        "href=\"/admin/announcements\"",
        "href=\"/admin/redirects\"",
        ">All sites<",
        "href=\"/admin/messages\"",
        "href=\"/admin/collections\"",
        ">Accounts<",
        "href=\"/admin/users\"",
        "href=\"/admin/invites\"",
        "href=\"/admin/app-access\"",
        "href=\"/admin/logins\"",
        ">Server<",
        "href=\"/admin/caddy\"",
        "href=\"/admin/cloudflare\"",
        "href=\"/admin/network\"",
        "href=\"/admin/connections\"",
        ">System<",
        "href=\"/admin/settings\"",
    ];
    let mut at = 0;
    for part in order {
        let found = menu[at..]
            .find(part)
            .unwrap_or_else(|| panic!("{part} after {at}: {menu}"));
        at += found + part.len();
    }
    for word in [
        ">Tables<",
        ">Notices<",
        ">Inbox<",
        ">Users<",
        ">Sign-in options<",
        ">Proxy<",
    ] {
        assert!(menu.contains(word), "{word}: {menu}");
    }
    for gone in [
        "/admin/sidebar",
        // Tabs in Apps, since 2026-12-14 (Invites has its own entry again).
        "/admin/integrations",
        "/admin/board-apps",
        // A tab in Appearance since 2026-12-14.
        "/admin/branding",
        "/admin/jellyfin",
        "/admin/plex",
        "href=\"/admin/sites\"",
        "/admin/apps",
        "/admin/users/groups",
    ] {
        assert!(!menu.contains(gone), "{gone}: {menu}");
    }
    // Admin home lists the same sections, Site first.
    let home = server.get(&mut admin, "/admin").await;
    let main = &home.body[home.body.find("<main").unwrap()..];
    let site = main.find("<h3>Bottleship</h3>").expect("the site");
    let accounts = main.find("<h3>Accounts</h3>").expect("Accounts");
    let serving = main.find("<h3>Server</h3>").expect("Server");
    assert!(site < accounts && accounts < serving, "{main}");
}

/// 2026-11-20: Pages has tabs: Pages, Subdomains (apps running on the
/// server and uploaded websites, in one list) and Menu. The old addresses
/// are gone, with no redirects.
#[tokio::test]
async fn pages_has_tabs_for_pages_subdomains_and_the_menu() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for (here, title) in [
        ("/admin/pages", "Pages"),
        ("/admin/pages/subdomains", "Subdomains"),
        ("/admin/pages/menu", "Menu"),
    ] {
        let shown = server.get(&mut admin, here).await;
        assert_eq!(shown.status, StatusCode::OK, "{here}: {}", shown.body);
        let main = &shown.body[shown.body.find("<main").unwrap()..];
        let tabs = &main[main.find("<nav class=\"tabs\"").expect("tabs")..];
        let tabs = &tabs[..tabs.find("</nav>").unwrap()];
        for tab in [
            "/admin/pages\"",
            "/admin/pages/subdomains\"",
            "/admin/pages/menu\"",
        ] {
            assert!(tabs.contains(tab), "{here}: {tabs}");
        }
        assert!(
            tabs.contains(&format!("href=\"{here}\" aria-current=\"page\"")),
            "{here}: {tabs}"
        );
        assert!(
            main.contains("<h1><span class=\"how-title\"")
                && main.contains(&format!(">{title}</span><button class=\"how-button\"")),
            "{here}: {main}"
        );
        // Pages stays lit in the menu on every tab.
        let menu = settings_menu_of(&shown.body);
        let before = menu.split("aria-current=\"page\"").next().unwrap();
        assert!(before.ends_with("href=\"/admin/pages\" "), "{here}: {menu}");
        // No "what would you like to add" box, no "instead" links.
        assert!(!main.contains("What would you like to add?"), "{here}");
        assert!(!main.contains("instead"), "{here}: {main}");
    }
    for old in [
        "/admin/apps",
        "/admin/app",
        "/admin/sites",
        "/admin/sidebar",
    ] {
        let gone = server.get(&mut admin, old).await;
        assert_eq!(gone.status, StatusCode::NOT_FOUND, "{old}");
    }

    // Adding a subdomain first asks what it shows, then shows that form.
    let list = server.get(&mut admin, "/admin/pages/subdomains").await;
    assert!(
        list.body.contains("action=\"/admin/pages/subdomains/new\""),
        "{}",
        list.body
    );
    assert!(list.body.contains("value=\"app\""));
    assert!(list.body.contains("value=\"website\""));
    let app = server
        .get(&mut admin, "/admin/pages/subdomains/new?kind=app")
        .await;
    assert_eq!(app.status, StatusCode::OK);
    assert!(
        app.body
            .contains("action=\"/admin/pages/subdomains/app/add\""),
        "{}",
        app.body
    );
    let website = server
        .get(&mut admin, "/admin/pages/subdomains/new?kind=website")
        .await;
    assert!(
        website
            .body
            .contains("action=\"/admin/pages/subdomains/website/add\"")
    );
    let odd = server
        .get(&mut admin, "/admin/pages/subdomains/new?kind=%3Cx%3E")
        .await;
    assert_eq!(odd.status, StatusCode::SEE_OTHER);
}

/// 2026-11-20: Inbox shows how many messages are unread, in the menu and
/// on admin home, with words for screen readers; spam isn't counted, and
/// there is nothing when none are unread.
#[tokio::test]
async fn inbox_shows_the_unread_count_without_spam() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let none = server.get(&mut admin, "/admin").await;
    assert!(!none.body.contains("class=\"count\""), "{}", none.body);
    server
        .db
        .call(|db| {
            for (spam, read) in [(0, 0), (0, 0), (0, 0), (0, 1), (1, 0)] {
                db.execute(
                    "INSERT INTO contact_messages (page_title, body, spam, read, received_at)
                     VALUES ('Contact', 'Hello', ?1, ?2, 1)",
                    (spam, read),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let home = server.get(&mut admin, "/admin").await;
    let menu = settings_menu_of(&home.body);
    assert!(
        menu.contains("<span class=\"count\" aria-hidden=\"true\">3</span>"),
        "{menu}"
    );
    assert!(menu.contains("3 unread"), "{menu}");
    let main = &home.body[home.body.find("<main").unwrap()..];
    assert!(main.contains("3 unread"), "{main}");
}

#[tokio::test]
async fn the_tokens_link_has_a_plain_name_and_x_s_joke_on_hover() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin").await;
    assert_eq!(page.status, StatusCode::OK);
    // "Tolkiens" is a joke, not a typo (2026-12-14). It shows on hover
    // and focus only, and screen readers hear the plain name.
    let words = "<span class=\"swap\"><span class=\"swap-real\">Access tokens</span><span class=\"swap-joke\" aria-hidden=\"true\">Access Tolkiens</span></span>";
    assert!(
        settings_menu_of(&page.body).contains(words),
        "{}",
        page.body
    );
    let css = include_str!("../static/bottleship.css");
    assert!(css.contains("a:is(:hover, :focus-visible) .swap-joke { opacity: 1; }"));
    // Searching for either word finds it.
    let found = server.get(&mut admin, "/admin?q=tolkiens").await;
    assert!(found.body.contains("href=\"/admin/tokens\""));
}

/// On a phone the settings menu is a row that scrolls sideways, and it holds
/// its hidden words ("3 unread"): placed from the page instead, one far along
/// the row made every settings page about 1,217px wide (#232). Measured in a
/// browser by `scripts/phone-width.py`.
#[test]
fn the_phones_settings_row_holds_its_hidden_words() {
    let css = include_str!("../static/bottleship.css");
    let row = css
        .split(".settings-menu {")
        .skip(1)
        .filter_map(|rest| rest.split('}').next())
        .find(|rule| rule.contains("overflow-x: auto"))
        .unwrap_or_default();
    assert!(row.contains("position: relative"), "{row}");
}

/// The addresses in the person's own part of the menu (#324), in order.
fn own_menu(body: &str) -> Vec<String> {
    let bar = sidebar_of(body);
    let Some(start) = bar.find("<ul class=\"side-main\"") else {
        return Vec::new();
    };
    let list = &bar[start..];
    let list = &list[..list.find("</ul>").unwrap_or(list.len())];
    // Only the links: the icons' `<use href=...>` are not menu items.
    list.split("<a ")
        .skip(1)
        .filter_map(|tag| tag.split("href=\"").nth(1))
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_string)
        .collect()
}

/// A machine whose Ghostship has paired and allows `allowed` (comma-joined),
/// as pairing would have stored it.
async fn pair_machine(server: &Server, allowed: &'static str) {
    server
        .db
        .call(move |db| {
            let count: i64 = db.query_row("SELECT count(*) FROM machines", [], |row| row.get(0))?;
            db.execute(
                "INSERT INTO machines (id, name, made_at, paired_at, ghostship_key, allowed)
                 VALUES (?1, ?2, 1, 1, randomblob(32), ?3)",
                (
                    format!("machine-000{count}"),
                    format!("Box {count}"),
                    allowed,
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/// Stage 3 (2026-12-12), review focus 3: an admin who moved Machines in
/// their menu finds it in that place again when a machine pairs after the
/// last one went. Choices are filtered, never rewritten.
#[tokio::test]
async fn a_saved_menu_order_survives_pairing() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    pair_machine(&server, "stats").await;
    for _ in 0..3 {
        change_menu(&server, &mut admin, "up:machines").await;
    }
    let home = server.get(&mut admin, "/").await;
    let moved = own_menu(&home.body);
    assert_eq!(moved[0], "/machines", "{moved:?}");
    // The machine goes; one is added but never paired: no Machines.
    server
        .db
        .call(|db| {
            db.execute("DELETE FROM machines", [])?;
            db.execute(
                "INSERT INTO machines (id, name, made_at, allowed) VALUES ('machine-new1', 'New', 1, 'containers')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let home = server.get(&mut admin, "/").await;
    assert!(!own_menu(&home.body).contains(&"/machines".to_string()));
    pair_machine(&server, "stats").await;
    let home = server.get(&mut admin, "/").await;
    assert_eq!(own_menu(&home.body), moved);
}

#[tokio::test]
async fn settings_search_hides_containers_until_a_machine_allows_them() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let found = server.get(&mut admin, "/search?q=containers").await;
    assert_eq!(found.status, StatusCode::OK);
    assert!(
        !found.body.contains("href=\"/admin/containers\""),
        "{}",
        found.body
    );
    let settings = server.get(&mut admin, "/admin").await;
    assert!(!settings.body.contains("href=\"/admin/containers\""));
    // Settings → Host settings is where pairing happens: always there.
    assert!(settings.body.contains("href=\"/admin/machines\""));
    pair_machine(&server, "stats").await;
    let found = server.get(&mut admin, "/search?q=containers").await;
    assert!(!found.body.contains("href=\"/admin/containers\""));
    pair_machine(&server, "stats,containers").await;
    let found = server.get(&mut admin, "/search?q=containers").await;
    assert!(
        found.body.contains("href=\"/admin/containers\""),
        "{}",
        found.body
    );
    let settings = server.get(&mut admin, "/admin").await;
    assert!(settings.body.contains("href=\"/admin/containers\""));
}

#[tokio::test]
async fn settings_search_finds_stacks_only_when_reachable() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let found = server.get(&mut admin, "/search?q=stacks").await;
    assert!(
        !found.body.contains("href=\"/admin/containers\""),
        "{}",
        found.body
    );
    pair_machine(&server, "stats,containers").await;
    let found = server.get(&mut admin, "/search?q=stacks").await;
    assert!(
        found.body.contains("href=\"/admin/containers\""),
        "{}",
        found.body
    );
}

#[tokio::test]
async fn nothing_is_drawn_greyed() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let home = server.get(&mut admin, "/").await;
    let sidebar = sidebar_of(&home.body);
    assert!(!sidebar.contains("waits"), "{sidebar}");
    assert!(!sidebar.contains("href=\"/machines\""));
    assert!(!sidebar.contains("href=\"/containers\""));
}

async fn change_menu(server: &Server, browser: &mut Browser, change: &str) -> Answer {
    server
        .post(
            browser,
            "/account/menu",
            &format!("change={}", encoded(change)),
        )
        .await
}

/// 2026-11-26: the quick-access pages are in the menu in every theme,
/// each person chooses their own, and users is only in Settings.
#[tokio::test]
async fn each_person_arranges_their_own_menu_and_every_theme_shows_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let home = server.get(&mut admin, "/").await;
    // Machines and Network wait for a paired machine (2026-12-12, and
    // Network since 2026-12-18). Activity needs none (since
    // 2026-12-18), so it is there from the start. The order is Dashboards,
    // Hosts, Containers, Network, Status, Activity.
    assert_eq!(
        own_menu(&home.body),
        ["/dashboards", "/admin/monitor", "/admin/activity"]
    );
    pair_machine(&server, "stats").await;
    let home = server.get(&mut admin, "/").await;
    assert_eq!(
        own_menu(&home.body),
        [
            "/dashboards",
            "/machines",
            "/admin/network-map",
            "/admin/monitor",
            "/admin/activity"
        ]
    );
    // Users is reached through Settings, not the menu.
    assert!(!sidebar_of(&home.body).contains("href=\"/admin/users\""));
    assert!(sidebar_of(&home.body).contains("href=\"/admin\""));

    // Every change is one button; the page says it was saved.
    let saved = change_menu(&server, &mut admin, "hide:network").await;
    assert_eq!(saved.location(), "/account?notice=menu_saved#menu-heading");
    change_menu(&server, &mut admin, "up:machines").await;
    let wanted = [
        "/machines",
        "/dashboards",
        "/admin/monitor",
        "/admin/activity",
    ];
    let home = server.get(&mut admin, "/").await;
    assert_eq!(own_menu(&home.body), wanted);
    // An admin chooses the menu in Settings (2026-11-26): hidden items
    // are offered there to show again, and saving from there comes back.
    let settings = server.get(&mut admin, "/admin/menu").await;
    assert!(
        settings.body.contains("value=\"show:network\""),
        "{}",
        settings.body
    );
    assert!(settings.body.contains("name=\"from\" value=\"settings\""));
    // Dragging names an item and its place, and only hears it was saved.
    let dragged = server
        .post(&mut admin, "/account/menu", "id=dashboards&place=1")
        .await;
    assert_eq!(dragged.status, StatusCode::NO_CONTENT);
    let home = server.get(&mut admin, "/").await;
    assert_eq!(
        own_menu(&home.body),
        [
            "/dashboards",
            "/machines",
            "/admin/monitor",
            "/admin/activity"
        ]
    );
    let dragged = server
        .post(&mut admin, "/account/menu", "id=machines&place=1")
        .await;
    assert_eq!(dragged.status, StatusCode::NO_CONTENT);
    let made_up = server
        .post(&mut admin, "/account/menu", "id=users&place=1")
        .await;
    assert_eq!(made_up.status, StatusCode::BAD_REQUEST);
    let back = server
        .post(
            &mut admin,
            "/account/menu",
            "change=show%3Anetwork&from=settings",
        )
        .await;
    assert_eq!(back.location(), "/admin/menu?notice=menu_saved");
    let settings = server
        .get(&mut admin, "/admin/menu?notice=menu_saved")
        .await;
    assert!(settings.body.contains("Menubar saved."));
    server
        .post(
            &mut admin,
            "/account/menu",
            "change=hide%3Anetwork&from=settings",
        )
        .await;
    // The Account page points there instead, and the sidebar has no menu
    // editor of its own.
    let account = server.get(&mut admin, "/account").await;
    assert!(account.body.contains("href=\"/admin/menu\""));
    assert!(!account.body.contains("value=\"show:network\""));
    assert!(!sidebar_of(&account.body).contains("menu-heading"));

    // The same items in every theme: a theme only changes how they look.
    for theme in bottleship::theme::builtin::all() {
        let applied = server
            .upload(
                &mut admin,
                "/admin/look/apply",
                &[
                    Part::Text("theme", theme.key.as_str()),
                    Part::Text("accent", ""),
                    Part::Text("font", "theme"),
                    Part::Text("corners", "theme"),
                ],
            )
            .await;
        assert_eq!(
            applied.location(),
            "/admin/look?notice=applied",
            "{}",
            theme.key
        );
        let home = server.get(&mut admin, "/").await;
        assert_eq!(own_menu(&home.body), wanted, "{}", theme.key);
        assert!(
            !sidebar_of(&home.body).contains("href=\"/admin/users\""),
            "{}",
            theme.key
        );
    }

    // Someone else's menu is their own.
    let mut other = server.member(&mut admin, "robin").await;
    let theirs = server.get(&mut other, "/").await;
    assert!(own_menu(&theirs.body).is_empty());

    // Reset brings back the defaults.
    change_menu(&server, &mut admin, "reset").await;
    let home = server.get(&mut admin, "/").await;
    assert_eq!(own_menu(&home.body).len(), 5);
}

/// A member's menu never offers an admin page, whatever is asked for, and
/// Status leads to the status page only while it is on.
#[tokio::test]
async fn a_member_is_offered_only_what_they_may_open() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;
    let home = server.get(&mut robin, "/").await;
    assert!(own_menu(&home.body).is_empty());
    // The logo still leads home.
    assert!(sidebar_of(&home.body).contains("class=\"brand\" href=\"/\""));
    for asked in [
        "show:home",
        "show:containers",
        "show:network",
        "show:machines",
        "show:activity",
        "up:network",
        "show:people",
        "hide:users",
        "show:settings",
        "move:home",
        "",
    ] {
        let refused = change_menu(&server, &mut robin, asked).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{asked}");
    }
    let account = server.get(&mut robin, "/account").await;
    // Nothing to choose from, so no empty table and no Reset.
    assert!(!account.body.contains("action=\"/account/menu\""));
    assert!(!account.body.contains(":network\""));
    assert!(!account.body.contains(":machines\""));
    // Activity is an admin's item too (2026-12-18).
    assert!(!account.body.contains(":activity\""));
    // Dashboards are for admins (2026-11-26): with no board shared with
    // them, a member isn't offered the item at all.
    assert!(!account.body.contains(":dashboards\""));

    // Even with the status page on, Status is never in a member's menu
    // (2026-11-28: members see uptime only where an admin puts it on a page).
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('status_on', '1')
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [],
            )
        })
        .await
        .unwrap();
    let home = server.get(&mut robin, "/").await;
    assert!(own_menu(&home.body).is_empty());
    assert!(!sidebar_of(&home.body).contains("/status"));
    assert!(!sidebar_of(&home.body).contains("/admin/monitor"));
    assert!(!sidebar_of(&home.body).contains("/admin/activity"));
    let refused = change_menu(&server, &mut robin, "show:status").await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_cross_site_menu_change_is_refused_like_every_form() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Network is in the menu once a machine is paired (2026-12-18).
    pair_machine(&server, "stats").await;
    let answer = server
        .send(
            &mut admin,
            Method::POST,
            BOTTLESHIP,
            "/account/menu",
            &[("sec-fetch-site", "cross-site")],
            b"change=hide%3Anetwork".to_vec(),
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    let home = server.get(&mut admin, "/").await;
    assert!(own_menu(&home.body).contains(&"/admin/network-map".to_string()));
}

async fn pin_menu(server: &Server, browser: &mut Browser, change: &str, back: &str) -> Answer {
    server
        .post(
            browser,
            "/account/menu",
            &format!("change={}&back={}", encoded(change), encoded(back)),
        )
        .await
}

async fn status_page_on(server: &Server) {
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('status_on', '1')
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [],
            )
        })
        .await
        .unwrap();
}

/// #323 (h), changed 2026-12-03: the pages no longer carry an "Add to my
/// menu" button (the choice lives in the menu settings); the menu handler
/// still changes the person's own menu and sends them back to the page.
#[tokio::test]
async fn the_menu_handler_hides_and_shows_a_page_and_returns_to_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Network is in the menu once a machine is paired (2026-12-18).
    pair_machine(&server, "stats").await;
    for (page, item) in [
        ("/admin/network-map", "network"),
        ("/admin/monitor", "status"),
        ("/admin/activity", "activity"),
        ("/dashboards", "dashboards"),
    ] {
        let shown = server.get(&mut admin, page).await;
        assert!(!shown.body.contains("class=\"menu-pin\""), "{page}");
        assert!(!shown.body.contains("Take off my menu"), "{page}");

        let off = pin_menu(&server, &mut admin, &format!("hide:{item}"), page).await;
        assert_eq!(off.location(), page);
        let after = server.get(&mut admin, page).await;
        assert!(!own_menu(&after.body).contains(&page.to_string()), "{page}");
        assert!(!after.body.contains("Add to my menu"), "{page}");

        let on = pin_menu(&server, &mut admin, &format!("show:{item}"), page).await;
        assert_eq!(on.location(), page);
        let again = server.get(&mut admin, page).await;
        assert!(own_menu(&again.body).contains(&page.to_string()), "{page}");
    }
}

/// The way back is only ever the page of the item being changed: never
/// another site, another page, or a move.
#[tokio::test]
async fn a_pin_only_goes_back_to_its_own_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Network is in the menu once a machine is paired (2026-12-18).
    pair_machine(&server, "stats").await;
    for (change, back) in [
        ("hide:network", "https://elsewhere.example/"),
        ("hide:network", "//elsewhere.example/admin/network-map"),
        ("hide:network", "/admin/monitor"),
        (
            "hide:network",
            "/admin/network-map?then=//elsewhere.example",
        ),
        ("hide:network", "javascript:alert(1)"),
        ("hide:network", "/account"),
        ("up:network", "/admin/network-map"),
        ("reset", "/admin/network-map"),
    ] {
        let refused = pin_menu(&server, &mut admin, change, back).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{change} {back}");
    }
    let home = server.get(&mut admin, "/").await;
    assert!(own_menu(&home.body).contains(&"/admin/network-map".to_string()));
}

/// No page draws a pin button, and the handler still refuses to pin a page
/// the item doesn't lead to for that person.
#[tokio::test]
async fn pinning_is_refused_for_those_who_may_not_open_the_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;
    status_page_on(&server).await;

    // The status page opens for Robin, but Status is never a member's menu
    // item (2026-11-28), so there is no pin and pinning it is refused.
    let status = server.get(&mut robin, "/status").await;
    assert_eq!(status.status, StatusCode::OK);
    assert!(!status.body.contains("class=\"menu-pin\""));
    let refused = pin_menu(&server, &mut robin, "show:status", "/status").await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    // No board is shared with Robin: Dashboards leads nowhere for them.
    let boards = server.get(&mut robin, "/dashboards").await;
    assert!(!boards.body.contains("class=\"menu-pin\""));
    let refused = pin_menu(&server, &mut robin, "show:dashboards", "/dashboards").await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    let refused = pin_menu(&server, &mut robin, "show:network", "/admin/network-map").await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);

    // A visitor has no menu of their own.
    let mut visitor = Browser::default();
    let status = server.get(&mut visitor, "/status").await;
    assert!(!status.body.contains("class=\"menu-pin\""));
    // An admin on the members' status page: Status leads to the monitor
    // for them, so this page doesn't offer it.
    let status = server.get(&mut admin, "/status").await;
    assert!(!status.body.contains("class=\"menu-pin\""));
}

/// #323 (i): one name per thing. The menu, the monitor and the status page
/// say Status; the Settings page that chooses what is checked is
/// "Status checks".
#[tokio::test]
async fn uptime_is_called_status_everywhere() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let monitor = server.get(&mut admin, "/admin/monitor").await;
    assert!(monitor.body.contains("<h1>Status</h1>"), "{}", monitor.body);
    let checks = server.get(&mut admin, "/admin/uptime").await;
    assert!(
        checks
            .body
            .contains("<h1><span class=\"how-title\">Status checks</span>"),
        "{}",
        checks.body
    );
    assert!(
        checks.body.contains("<title>Status checks"),
        "{}",
        checks.body
    );
    let settings = server.get(&mut admin, "/admin").await;
    assert!(settings.body.contains(">Status checks<"));
    assert!(!settings.body.contains(">Uptime<"));
}

/// #323 (j): empty pages lead somewhere, by who is asking.
#[tokio::test]
async fn empty_pages_say_what_to_do_next() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;

    let boards = server.get(&mut admin, "/dashboards").await;
    assert!(boards.body.contains("There are no dashboards for you yet."));
    assert!(
        boards
            .body
            .contains("<a href=\"/admin/dashboards\">Make a dashboard</a>")
    );
    let boards = server.get(&mut robin, "/dashboards").await;
    assert!(boards.body.contains("Ask an admin to share one with you."));
    assert!(!boards.body.contains("href=\"/admin/dashboards\""));

    status_page_on(&server).await;
    let status = server.get(&mut robin, "/status").await;
    assert!(status.body.contains("No services are shown here yet."));
    assert!(!status.body.contains("href=\"/admin/uptime\""));
    let status = server.get(&mut admin, "/status").await;
    assert!(status.body.contains("No services are shown here yet."));
    assert!(
        status
            .body
            .contains("<a href=\"/admin/uptime\">Status checks</a>")
    );
}

#[tokio::test]
async fn the_settings_start_page_lists_every_page_with_a_line_and_finds_them() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let start = server.get(&mut admin, "/admin").await;
    assert_eq!(start.status, StatusCode::OK);
    // Every shared settings page is on it, with its line saying what it holds.
    for (_, links) in bottleship::web::pages::common::ADMIN_NAV {
        for (path, text, _) in links.iter() {
            if !bottleship::web::pages::common::shown(
                &Default::default(),
                &Default::default(),
                path,
            ) {
                continue;
            }
            assert!(start.body.contains(&format!("href=\"{path}\"")), "{path}");
            assert!(
                bottleship::web::pages::common::setting_hint(*text).is_some(),
                "{path} has no line"
            );
        }
    }
    assert!(
        start.body.contains("Add and change checks"),
        "{}",
        start.body
    );
    // The search keeps what matches a name or a line, in any case.
    // (Only the page itself: the settings menu beside it lists everything.)
    let main_of = |body: &str| body.split("<main").nth(1).unwrap_or_default().to_string();
    let found = main_of(&server.get(&mut admin, "/admin?q=HEARTBEAT").await.body);
    assert!(found.contains("href=\"/admin/uptime\""), "{found}");
    assert!(!found.contains("href=\"/admin/backups\""), "{found}");
    // Access tokens is found by its short name too.
    let tokens = main_of(&server.get(&mut admin, "/admin?q=tokens").await.body);
    assert!(tokens.contains("href=\"/admin/tokens\""), "{tokens}");
    // Words people use for what they want find the page (#524 task 7).
    for (q, wanted) in [
        ("html", "Landing and homepage"),
        ("own+design", "Landing and homepage"),
        ("ai", "Landing and homepage"),
        ("uptime", "Status checks"),
    ] {
        let page = main_of(&server.get(&mut admin, &format!("/admin?q={q}")).await.body);
        assert!(page.contains(wanted), "{q}: {page}");
    }
    // A very short search is a whole word only: "ai" doesn't find Email.
    let short = main_of(&server.get(&mut admin, "/admin?q=ai").await.body);
    assert!(!short.contains("href=\"/admin/mail\""), "{short}");
    // Nothing matches: it says so.
    let none = server.get(&mut admin, "/admin?q=zzzz").await;
    assert!(none.body.contains("No setting matches"), "{}", none.body);
    // Words in the box are shown back as text, never as markup.
    let odd = server.get(&mut admin, "/admin?q=%3Cb%3Ex").await;
    assert!(!odd.body.contains("<b>x"), "{}", odd.body);
}

/// The Network view's tabs (Network plan, part 1): Map, Clients with search,
/// filters and sorting, and Gear; admins only; names stay text.
#[tokio::test]
async fn the_network_view_has_map_clients_and_gear_tabs() {
    use bottleship::integrations::devices::{Device, Kind};
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let device =
        |mac: &str, name: &str, kind: Kind, uplink: Option<&str>, signal: Option<i32>| Device {
            mac: mac.to_string(),
            name: Some(name.to_string()),
            ips: vec!["192.168.1.40".parse().unwrap()],
            kind: Some(kind),
            uplink: uplink.map(str::to_string),
            signal,
            maker: None,
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Default::default(),
        };
    seen_by_router(
        &server,
        vec![
            device(
                "02:00:00:00:00:0a",
                "Hallway AP",
                Kind::AccessPoint,
                None,
                None,
            ),
            device(
                "02:00:00:00:00:01",
                "Phone <b>x</b>",
                Kind::Wireless,
                Some("02:00:00:00:00:0a"),
                Some(-48),
            ),
            device(
                "02:00:00:00:00:02",
                "Laptop",
                Kind::Wireless,
                Some("02:00:00:00:00:0a"),
                Some(-71),
            ),
            device("02:00:00:00:00:03", "Desktop", Kind::Wired, None, None),
        ],
    )
    .await;
    let main_of = |body: &str| body.split("<main").nth(1).unwrap_or_default().to_string();

    let map = main_of(&server.get(&mut admin, "/admin/network-map").await.body);
    assert!(map.contains("net-map"), "{map}");
    assert!(map.contains("href=\"/admin/network-map?tab=clients\""));

    // Clients: no gear; what each connects through; signal; text stays text.
    let clients = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=clients")
            .await
            .body,
    );
    assert!(
        clients.contains("Laptop") && clients.contains("Desktop"),
        "{clients}"
    );
    assert!(!clients.contains("net-map"));
    assert!(clients.contains("-48 dBm"));
    assert!(clients.contains("Phone &lt;b&gt;x&lt;/b&gt;") && !clients.contains("<b>x"));
    // Strongest signal first (a column sorts low to high; `dir=down` turns it round).
    let sorted = main_of(
        &server
            .get(
                &mut admin,
                "/admin/network-map?tab=clients&sort=signal&dir=down",
            )
            .await
            .body,
    );
    assert!(
        sorted.find("Phone").unwrap() < sorted.find("Laptop").unwrap(),
        "{sorted}"
    );
    // Wired only, and a search.
    let wired = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=clients&show=wired")
            .await
            .body,
    );
    assert!(
        wired.contains("Desktop") && !wired.contains("Laptop"),
        "{wired}"
    );
    let found = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=clients&q=LAP")
            .await
            .body,
    );
    assert!(
        found.contains("Laptop") && !found.contains("Desktop"),
        "{found}"
    );

    // Gear: only the access point, with how many devices are on it.
    let gear = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=gear")
            .await
            .body,
    );
    assert!(
        gear.contains("Hallway AP") && !gear.contains("Laptop"),
        "{gear}"
    );
    assert!(gear.contains("<td>2</td>"), "{gear}");

    // Members get none of it.
    let mut robin = server.member(&mut admin, "Robin").await;
    let refused = server
        .get(&mut robin, "/admin/network-map?tab=clients")
        .await;
    assert_ne!(refused.status, StatusCode::OK);
}

#[tokio::test]
async fn the_apps_every_board_can_show_are_a_tab_of_the_apps_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    // Everything about apps is under Apps, as tabs (2026-12-14).
    let page = server.get(&mut admin, "/admin/board-apps").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    for part in [
        "id=\"apps-heading\"",
        "name=\"app_name\"",
        "name=\"app_address\"",
        "href=\"/admin/board-apps\" aria-current=\"page\"",
        "href=\"/admin/connections\"",
        "href=\"/admin/connections?tab=found\"",
        "href=\"/admin/integrations\"",
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    // Dashboards only says where they went.
    let boards = server.get(&mut admin, "/admin/dashboards").await;
    assert!(
        !boards.body.contains("name=\"app_name\""),
        "{}",
        boards.body
    );
    assert!(
        boards.body.contains("href=\"/admin/board-apps\""),
        "{}",
        boards.body
    );

    // Adding an app lands back on the tab, with the notice and the app.
    let added = server
        .post(
            &mut admin,
            "/admin/board-apps",
            "app_name=Jellyfin&app_address=http%3A%2F%2F192.168.1.30%3A8096&app_ping_address=&app_description=Films",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    assert_eq!(added.location(), "/admin/board-apps?notice=added");
    let page = server
        .get(&mut admin, "/admin/board-apps?notice=added")
        .await;
    assert!(page.body.contains("Jellyfin"), "{}", page.body);
    assert!(page.body.contains("192.168.1.30"), "{}", page.body);

    // A refused save shows the page again, with the problem next to the
    // app's own field and what was typed kept.
    let refused = server
        .post(
            &mut admin,
            "/admin/board-apps",
            "app_name=&app_address=http%3A%2F%2F192.168.1.31%3A80&app_ping_address=&app_description=",
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(
        refused.body.contains("192.168.1.31"),
        "what was typed is kept: {}",
        refused.body
    );
}

#[tokio::test]
async fn my_diagram_places_moves_styles_and_forgets_devices() {
    use bottleship::integrations::devices::{Device, Kind};
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let device = |mac: &str, name: &str, kind: Kind, uplink: Option<&str>| Device {
        mac: mac.to_string(),
        name: Some(name.to_string()),
        ips: Vec::new(),
        kind: Some(kind),
        uplink: uplink.map(str::to_string),
        signal: None,
        maker: None,
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Default::default(),
    };
    seen_by_router(
        &server,
        vec![
            device("02:00:00:00:00:0a", "Hallway AP", Kind::AccessPoint, None),
            device(
                "02:00:00:00:00:01",
                "Phone <b>x</b>",
                Kind::Wireless,
                Some("02:00:00:00:00:0a"),
            ),
        ],
    )
    .await;
    let main_of = |body: &str| body.split("<main").nth(1).unwrap_or_default().to_string();

    // Nothing is on it yet: both devices wait to be added.
    let empty = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(
        empty.contains("Nothing is on the diagram yet"),
        "{}",
        &empty[empty.find("tabs").unwrap()..]
    );
    assert!(empty.contains("Hallway AP") && empty.contains("Add to the diagram"));
    assert!(!empty.contains("diagram-canvas"));

    // Adding, with no script: both are placed, apart from each other.
    for mac in ["02:00:00:00:00:0a", "02:00:00:00:00:01"] {
        let added = server
            .post(
                &mut admin,
                "/admin/network/diagram",
                &format!("do=place&mac={mac}"),
            )
            .await;
        assert_eq!(added.location(), "/admin/network-map?tab=diagram");
    }
    let page = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(page.contains("diagram-canvas"), "{page}");
    assert!(page.matches("diagram-node").count() >= 2);
    assert!(page.contains("Every device is on the diagram."));
    // Text stays text, a wireless link is dashed and the state is in words.
    assert!(page.contains("Phone &lt;b&gt;x&lt;/b&gt;") && !page.contains("<b>x"));
    assert!(page.contains("diagram-wifi"), "{page}");
    assert!(
        page.contains("\u{25cf} online") || page.contains("\u{25cb} offline"),
        "{page}"
    );
    assert!(page.contains("/static/network-diagram.js"));

    // Moving and styling: from the numbers, and from the script's drag (204).
    let moved = server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=move&mac=02:00:00:00:00:0a&x=500&y=300&style=pill",
        )
        .await;
    assert_eq!(moved.location(), "/admin/network-map?tab=diagram");
    let dragged = server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=move&mac=02:00:00:00:00:01&x=9999&y=-5&ajax=1",
        )
        .await;
    assert_eq!(dragged.status, StatusCode::NO_CONTENT);
    let page = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(page.contains("data-x=\"500\" data-y=\"300\""), "{page}");
    assert!(
        page.contains("data-x=\"1000\" data-y=\"0\""),
        "kept inside the canvas: {page}"
    );
    assert!(page.contains("value=\"pill\" selected"), "{page}");

    // A device that isn't on the network, a made-up style and a bad number
    // change nothing.
    for form in [
        "do=place&mac=02:00:00:00:00:99",
        "do=move&mac=02:00:00:00:00:0a&x=abc&y=1",
        "do=move&mac=02:00:00:00:00:0a&x=1&y=1&style=star",
    ] {
        server
            .post(&mut admin, "/admin/network/diagram", form)
            .await;
    }
    let page = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(
        page.contains("data-x=\"1\" data-y=\"1\""),
        "a bad style is ignored, the move still happens: {page}"
    );
    assert!(!page.contains("02:00:00:00:00:99"));

    // Taking off puts it back in the list; members never reach the tab.
    server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=remove&mac=02:00:00:00:00:01",
        )
        .await;
    let page = main_of(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    // Only a device on the drawing has a position (the panel's list items carry the address too).
    assert_eq!(page.matches("data-x=").count(), 1, "{page}");
    assert!(page.contains("Add to the diagram"));
}

// --- My diagram extras: types, addresses, labels, zoom, download (0.0.4) ---

/// Two devices on the diagram: an access point and a phone on it.
async fn diagram_with_two(server: &Server, admin: &mut Browser) {
    use bottleship::integrations::devices::{Device, Kind};
    let device = |mac: &str, name: &str, ip: &str, kind: Kind, uplink: Option<&str>| Device {
        mac: mac.to_string(),
        name: Some(name.to_string()),
        ips: vec![ip.parse().unwrap()],
        kind: Some(kind),
        uplink: uplink.map(str::to_string),
        signal: None,
        maker: None,
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Default::default(),
    };
    seen_by_router(
        server,
        vec![
            device(
                "02:00:00:00:00:0a",
                "Hallway AP",
                "192.0.2.10",
                Kind::AccessPoint,
                None,
            ),
            device(
                "02:00:00:00:00:01",
                "Spare <script>",
                "192.0.2.77",
                Kind::Wireless,
                Some("02:00:00:00:00:0a"),
            ),
        ],
    )
    .await;
    for mac in ["02:00:00:00:00:0a", "02:00:00:00:00:01"] {
        server
            .post(
                admin,
                "/admin/network/diagram",
                &format!("do=place&mac={mac}"),
            )
            .await;
    }
}

fn diagram_main(body: &str) -> String {
    body.split("<main").nth(1).unwrap_or_default().to_string()
}

#[tokio::test]
async fn diagram_node_shows_its_type_icon_address_and_words() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    diagram_with_two(&server, &mut admin).await;
    let page = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    // The access point is told from the network; the phone has no type yet.
    assert!(page.contains("diagram-type-access_point"), "{page}");
    assert!(
        page.contains("ui.svg#wifi") && page.contains("ui.svg#box"),
        "{page}"
    );
    assert!(
        page.contains("192.0.2.10") && page.contains("192.0.2.77"),
        "{page}"
    );
    assert!(page.contains("diagram-address"), "{page}");
    // Every node says its type and state in words, not only in colour.
    assert!(page.matches("<title>Access point, ").count() == 1, "{page}");
    assert!(page.matches("<title>Other, ").count() == 1, "{page}");
    // Colour is a class: no style attribute and no hex colour in the tab.
    let canvas = &page[page.find("diagram-canvas").unwrap()..page.find("</svg>").unwrap()];
    assert!(!canvas.contains("style="), "{canvas}");
    assert!(
        !canvas.contains("fill=\"#") && !canvas.contains("stroke=\"#"),
        "{canvas}"
    );
}

#[tokio::test]
async fn diagram_type_can_be_chosen_without_a_script_and_a_made_up_one_is_refused() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    diagram_with_two(&server, &mut admin).await;
    let saved = server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=type&mac=02:00:00:00:00:01&kind=printer",
        )
        .await;
    assert_eq!(saved.location(), "/admin/network-map?tab=diagram");
    let page = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(
        page.contains("diagram-type-printer") && page.contains("ui.svg#printer"),
        "{page}"
    );
    assert!(page.contains("value=\"printer\" selected"), "{page}");
    // A moved node keeps the chosen type.
    server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=move&mac=02:00:00:00:00:01&x=300&y=200",
        )
        .await;
    // A made-up type changes nothing.
    server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=type&mac=02:00:00:00:00:01&kind=fridge",
        )
        .await;
    let page = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(
        page.contains("diagram-type-printer") && !page.contains("fridge"),
        "{page}"
    );
    // Back to what the network says.
    server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=type&mac=02:00:00:00:00:01&kind=",
        )
        .await;
    let page = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(!page.contains("diagram-type-printer"), "{page}");
}

#[tokio::test]
async fn diagram_small_node_has_no_address_line() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    diagram_with_two(&server, &mut admin).await;
    server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=move&mac=02:00:00:00:00:01&x=300&y=200&style=small",
        )
        .await;
    let page = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(page.contains("192.0.2.10"), "{page}");
    assert!(!page.contains("192.0.2.77"), "{page}");
}

#[tokio::test]
async fn diagram_link_label_shows_on_its_line_and_is_refused_in_words_when_too_long() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    diagram_with_two(&server, &mut admin).await;
    let saved = server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=label&mac=02:00:00:00:00:01&label=VLAN+20",
        )
        .await;
    assert_eq!(saved.location(), "/admin/network-map?tab=diagram");
    let page = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(
        page.contains("diagram-link-label") && page.contains("VLAN 20"),
        "{page}"
    );
    // Too long: refused with words, the old label stays.
    let refused = server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=label&mac=02:00:00:00:00:01&label=12345678901234567",
        )
        .await;
    assert_eq!(
        refused.location(),
        "/admin/network-map?tab=diagram&problem=label_long"
    );
    let page = diagram_main(&server.get(&mut admin, refused.location()).await.body);
    assert!(
        page.contains("A label can be up to 16 characters."),
        "{page}"
    );
    assert!(
        page.contains("VLAN 20") && !page.contains("12345678901234567"),
        "{page}"
    );
    // Empty clears it.
    server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=label&mac=02:00:00:00:00:01&label=",
        )
        .await;
    let page = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(!page.contains("diagram-link-label"), "{page}");
}

#[tokio::test]
async fn diagram_zoom_links_work_without_a_script_and_stay_inside_the_canvas() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    diagram_with_two(&server, &mut admin).await;
    let whole = diagram_main(
        &server
            .get(&mut admin, "/admin/network-map?tab=diagram")
            .await
            .body,
    );
    assert!(whole.contains("viewBox=\"0 0 1000 600\""), "{whole}");
    assert!(whole.contains("Zoom in") && whole.contains("Zoom out") && whole.contains("Fit"));
    assert!(
        whole.contains("href=\"/admin/network-map?tab=diagram&amp;zoom=double&amp;at=500,300\""),
        "{whole}"
    );
    let near = diagram_main(
        &server
            .get(
                &mut admin,
                "/admin/network-map?tab=diagram&zoom=double&at=900,550",
            )
            .await
            .body,
    );
    assert!(near.contains("viewBox=\"500 300 500 300\""), "{near}");
    // Nonsense falls back to the whole canvas, and far-off centres are kept inside.
    let odd = diagram_main(
        &server
            .get(
                &mut admin,
                "/admin/network-map?tab=diagram&zoom=huge&at=a,b",
            )
            .await
            .body,
    );
    assert!(odd.contains("viewBox=\"0 0 1000 600\""), "{odd}");
    let far = diagram_main(
        &server
            .get(
                &mut admin,
                "/admin/network-map?tab=diagram&zoom=quadruple&at=99999,-5",
            )
            .await
            .body,
    );
    assert!(far.contains("viewBox=\"750 0 250 150\""), "{far}");
}

#[tokio::test]
async fn diagram_download_is_a_whole_svg_with_nothing_outside_and_names_escaped() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    diagram_with_two(&server, &mut admin).await;
    server
        .post(
            &mut admin,
            "/admin/network/diagram",
            "do=label&mac=02:00:00:00:00:01&label=1G",
        )
        .await;
    let file = server
        .get(&mut admin, "/admin/network-map/diagram.svg")
        .await;
    assert_eq!(file.status, StatusCode::OK, "{}", file.body);
    assert_eq!(file.header("content-type"), "image/svg+xml");
    assert_eq!(
        file.header("content-disposition"),
        "attachment; filename=\"diagram.svg\""
    );
    assert_eq!(
        file.header("content-security-policy"),
        "default-src 'none'; style-src 'unsafe-inline'"
    );
    let document = roxmltree::Document::parse(&file.body).expect("the download is XML");
    let mut symbols = 0;
    for element in document.descendants().filter(|n| n.is_element()) {
        let tag = element.tag_name().name();
        assert!(
            tag != "script" && tag != "a" && tag != "image" && tag != "foreignObject",
            "{tag}"
        );
        if tag == "symbol" {
            symbols += 1;
        }
        for attribute in element.attributes() {
            let (name, value) = (attribute.name(), attribute.value());
            assert!(!name.starts_with("on"), "{name}");
            if name == "href" {
                assert!(value.starts_with('#'), "outside reference {value}");
                assert!(
                    document
                        .descendants()
                        .any(|n| n.attribute("id") == Some(&value[1..])),
                    "{value}"
                );
            }
        }
    }
    assert!(symbols >= 2, "the icons travel with the file");
    // The names are text, and the label and address are in it.
    assert!(!file.body.contains("<script"), "{}", file.body);
    assert!(file.body.contains("Spare &lt;script&gt;"), "{}", file.body);
    assert!(file.body.contains("192.0.2.77") && file.body.contains(">1G<"));
    // The theme's colours are worked out, not left as names.
    assert!(file.body.contains('#') && !file.body.contains("var(--"));
}

#[tokio::test]
async fn diagram_download_is_closed_to_members() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    diagram_with_two(&server, &mut admin).await;
    let mut robin = server.member(&mut admin, "robin").await;
    let file = server
        .get(&mut robin, "/admin/network-map/diagram.svg")
        .await;
    assert!(
        !file.header("content-type").contains("svg"),
        "{}",
        file.body
    );
    assert!(
        !file.body.contains("Hallway AP") && !file.body.contains("<?xml"),
        "{}",
        file.body
    );
}

// --- Pages and subdomains in the top bar (0.0.4) ---

/// The sidebar itself (its tag is `<nav class="sidebar" id="sidebar"`).
fn the_sidebar(body: &str) -> &str {
    let start = body
        .find("<nav class=\"sidebar\"")
        .expect("a sidebar in the page");
    let rest = &body[start..];
    let end = rest.find("</nav>").map_or(rest.len(), |at| at + 6);
    &rest[..end]
}

fn strip_of(body: &str) -> &str {
    let Some(start) = body.find("<nav class=\"top-tabs\"") else {
        return "";
    };
    let rest = &body[start..];
    let end = rest.find("</nav>").map_or(rest.len(), |at| at + 6);
    &rest[..end]
}

/// The part of the strip before More.
fn tabs_of(body: &str) -> &str {
    let strip = strip_of(body);
    strip.split("<details").next().unwrap_or(strip)
}

/// The part of the strip inside More.
fn more_of(body: &str) -> &str {
    strip_of(body).split("<details").nth(1).unwrap_or("")
}

const NINE: [&str; 8] = [
    "Page A", "Page B", "Page C", "Page D", "Page E", "Page F", "Page G", "Page H",
];

async fn eight_pages_and_a_link(server: &Server, admin: &mut Browser) {
    for (index, title) in NINE.iter().enumerate() {
        server
            .page(admin, title, &format!("p{index}"), "everyone", false, "")
            .await;
    }
    let added = server
        .post(
            admin,
            "/admin/pages/menu/link",
            "link_label=Docs&link_url=https%3A%2F%2Fexample.com%2Fdocs",
        )
        .await;
    assert_eq!(added.location(), "/admin/pages/menu?notice=link_added");
}

#[tokio::test]
async fn pages_are_in_the_top_bar_by_default_and_in_the_drawer_once() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(page.body.contains("has-top-tabs"));
    let strip = strip_of(&page.body);
    assert!(
        strip.contains("aria-label=\"Pages and subdomains\""),
        "{strip}"
    );
    assert!(strip.contains("href=\"/p/help\""), "{strip}");
    assert!(
        !strip.contains("<details"),
        "nothing to put under More: {strip}"
    );
    // The sidebar holds the same item for the phone drawer only; the main
    // menu's items are not marked.
    let bar = the_sidebar(&page.body);
    assert!(
        bar.contains("<li class=\"drawer-only\"><a href=\"/p/help\""),
        "{bar}"
    );
    assert!(bar.contains("class=\"side-items drawer-only\""), "{bar}");
    assert!(
        !bar.contains("<li class=\"drawer-only\"><a href=\"/dashboards\""),
        "{bar}"
    );
}

#[tokio::test]
async fn a_fresh_install_has_no_strip() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin").await;
    assert!(!page.body.contains("top-tabs"));
    assert!(!page.body.contains("has-top-tabs"));
}

#[tokio::test]
async fn turning_the_strip_off_puts_the_items_back_in_the_left_menu() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    let off = server
        .post(&mut admin, "/account/view", "top=0&back=%2Faccount")
        .await;
    assert_eq!(off.status, StatusCode::SEE_OTHER);
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(!page.body.contains("top-tabs"));
    let bar = the_sidebar(&page.body);
    assert!(bar.contains("<li><a href=\"/p/help\""), "{bar}");
    assert!(!bar.contains("drawer-only"), "{bar}");
    // Settings, Menubar has the choice: top or side.
    let menubar = server.get(&mut admin, "/admin/menu").await;
    // Its Save button sits at the foot, with Reset menu, outside the form.
    assert!(menubar.body.contains("id=\"menubar-links\""));
    assert!(menubar.body.contains("form=\"menubar-links\""));
    assert!(
        menubar
            .body
            .contains("<h1 id=\"menu-heading\">Menubar</h1>")
    );
    assert!(
        menubar
            .body
            .contains("id=\"links-0\" name=\"top\" value=\"0\" autocomplete=\"off\" checked")
    );
    server.post(&mut admin, "/account/view", "top=1").await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(strip_of(&page.body).contains("href=\"/p/help\""));
    let menubar = server.get(&mut admin, "/admin/menu").await;
    assert!(
        menubar
            .body
            .contains("id=\"links-1\" name=\"top\" value=\"1\" autocomplete=\"off\" checked")
    );
    // A member can't open Settings: theirs is on the account page.
    let mut robin = server.member(&mut admin, "robin").await;
    let account = server.get(&mut robin, "/account").await;
    assert!(account.body.contains("name=\"top\"") && account.body.contains("Menubar"));
}

#[tokio::test]
async fn the_strip_choice_is_checked_and_means_nothing_to_a_visitor() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for form in ["top=2", "top=", "top=yes", "mode=dark&top=maybe"] {
        let refused = server.post(&mut admin, "/account/view", form).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{form}");
    }
    let mut visitor = Browser::default();
    server.post(&mut visitor, "/account/view", "top=0").await;
    let login = server.get(&mut visitor, "/login").await;
    assert!(!login.body.contains("top-tabs"));
}

#[tokio::test]
async fn six_items_are_tabs_and_the_rest_are_under_more() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    eight_pages_and_a_link(&server, &mut admin).await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    let tabs = tabs_of(&page.body);
    assert_eq!(tabs.matches("class=\"top-tab\"").count(), 6, "{tabs}");
    for title in &NINE[..6] {
        assert!(tabs.contains(&format!(">{title}<")), "{title}: {tabs}");
    }
    let more = more_of(&page.body);
    assert!(more.contains(">More<"), "{more}");
    // Pages first, then the subdomains group, each in order.
    let pages_at = more.find(">Pages<").expect("a Pages group");
    let subdomains_at = more.find(">Subdomains<").expect("a Subdomains group");
    assert!(pages_at < subdomains_at, "{more}");
    let g = more.find(">Page G<").unwrap();
    let h = more.find(">Page H<").unwrap();
    let docs = more.find(">Docs<").unwrap();
    assert!(
        pages_at < g && g < h && h < subdomains_at && subdomains_at < docs,
        "{more}"
    );
    // An outside link keeps its rel, and is never also in the tabs.
    assert!(more.contains("rel=\"noopener noreferrer\""), "{more}");
    assert!(!tabs.contains("example.com"), "{tabs}");
    // Each item is once in the strip and once, marked, in the drawer.
    let bar = the_sidebar(&page.body);
    assert_eq!(
        bar.matches("<li class=\"drawer-only\">").count(),
        9,
        "{bar}"
    );
}

#[tokio::test]
async fn the_current_item_is_always_a_tab_and_no_item_is_in_both_tabs_and_more() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    eight_pages_and_a_link(&server, &mut admin).await;
    // The 7th page (Page G, p6) is past the cap.
    let page = server.get(&mut admin, "/p/p6").await;
    assert_eq!(page.status, StatusCode::OK);
    let strip = strip_of(&page.body);
    assert_eq!(strip.matches("aria-current=\"page\"").count(), 1, "{strip}");
    let tabs = tabs_of(&page.body);
    assert!(tabs.contains("aria-current=\"page\""), "{tabs}");
    assert!(tabs.contains(">Page G<"), "{tabs}");
    assert_eq!(tabs.matches("class=\"top-tab\"").count(), 6, "{tabs}");
    // The tab it displaced (Page F) leads More; Page G is not listed twice.
    let more = more_of(&page.body);
    let f = more.find(">Page F<").expect("Page F under More");
    let h = more.find(">Page H<").unwrap();
    assert!(f < h, "{more}");
    assert!(!more.contains(">Page G<"), "{more}");
    // On a dashboard address no tab is marked.
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    assert!(!strip_of(&page.body).contains("aria-current"));
}

#[tokio::test]
async fn long_names_keep_their_full_words_in_the_tab() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(
            &mut admin,
            "Twenty four letters long",
            "long",
            "everyone",
            false,
            "",
        )
        .await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    let tabs = tabs_of(&page.body);
    assert!(
        tabs.contains("title=\"Twenty four letters long\""),
        "{tabs}"
    );
    assert!(tabs.contains(">Twenty four letters long<"), "{tabs}");
}

#[tokio::test]
async fn a_member_sees_only_what_they_may_open_in_the_strip() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    server
        .post(
            &mut admin,
            "/admin/pages/menu/link",
            "link_label=Docs&link_url=https%3A%2F%2Fexample.com%2Fdocs",
        )
        .await;
    let mut robin = server.member(&mut admin, "robin").await;
    let page = server.get(&mut robin, "/dashboards?all=1").await;
    let strip = strip_of(&page.body);
    assert!(strip.contains("href=\"/p/help\""), "{strip}");
    assert!(
        !strip.contains("example.com"),
        "an admins-only link: {strip}"
    );
}

#[tokio::test]
async fn the_invite_page_is_the_plain_page_even_when_signed_in() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/join").await;
    assert!(page.status.is_success(), "{}", page.body);
    assert!(!page.body.contains("class=\"sidebar\""), "no menu");
    assert!(!page.body.contains("has-top-tabs"), "no strip");
    // Someone signed in is not offered "Sign in" in the top bar.
    assert!(
        !page.body.contains("button-secondary\" href=\"/login"),
        "no sign-in button"
    );
}

#[tokio::test]
async fn a_new_admins_menu_has_no_home_link() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/dashboards?all=1").await;
    let bar = the_sidebar(&page.body);
    // The logo at the menu's top links home, as logos do (UI overhaul G2);
    // the menu's own items start after it.
    let items = &bar[bar.find("<ul class=\"side-main\"").expect("menu items")..];
    assert!(!items.contains("href=\"/\""), "{bar}");
    assert!(items.contains("Dashboards"), "{bar}");
}

#[tokio::test]
async fn a_landing_page_is_not_offered_in_the_menu_or_strip_but_still_serves() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    // The Sign in template makes a full-screen HTML page, open to everyone.
    server.make_page(&mut admin, "sign-in", "Sign in").await;

    let page = server.get(&mut admin, "/dashboards?all=1").await;
    let strip = strip_of(&page.body);
    assert!(strip.contains("href=\"/p/help\""), "{strip}");
    assert!(!strip.contains("/p/sign-in"), "{strip}");
    assert!(
        !the_sidebar(&page.body).contains("/p/sign-in"),
        "the menu offers the landing page"
    );

    // It is still there at its own address, for the Home page to use.
    let landing = server.get(&mut admin, "/p/sign-in").await;
    assert_eq!(landing.status, StatusCode::OK, "{}", landing.body);
}

#[tokio::test]
async fn pages_and_the_menu_are_put_in_order_by_arrows_or_by_dragging() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut ids = Vec::new();
    for (title, slug) in [("Alpha", "alpha"), ("Beta", "beta"), ("Gamma", "gamma")] {
        ids.push(
            server
                .page(&mut admin, title, slug, "everyone", false, "")
                .await,
        );
    }
    let order = |body: &str| {
        let mut at: Vec<(usize, &str)> = ["Alpha", "Beta", "Gamma"]
            .into_iter()
            .map(|name| (body.find(&format!("data-name=\"{name}\"")).unwrap(), name))
            .collect();
        at.sort_unstable();
        at.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    let list = server.get(&mut admin, "/admin/pages").await;
    assert_eq!(order(&list.body), ["Alpha", "Beta", "Gamma"]);
    assert!(list.body.contains("#grip-vertical") && list.body.contains("/static/row-order.js"));
    assert!(list.body.contains("aria-label=\"Move up for Beta\""));

    // An arrow is a plain form and comes back to the list.
    let moved = server
        .post(
            &mut admin,
            "/admin/pages/move",
            &format!("id={}&direction=down", ids[0]),
        )
        .await;
    assert_eq!(moved.location(), "/admin/pages");
    let list = server.get(&mut admin, "/admin/pages").await;
    assert_eq!(order(&list.body), ["Beta", "Alpha", "Gamma"]);

    // Dragging says the place, and only needs to hear that it was saved.
    let dragged = server
        .post(
            &mut admin,
            "/admin/pages/move",
            &format!("id={}&place=1", ids[2]),
        )
        .await;
    assert_eq!(dragged.status, StatusCode::NO_CONTENT);
    let list = server.get(&mut admin, "/admin/pages").await;
    assert_eq!(order(&list.body), ["Gamma", "Beta", "Alpha"]);

    // The Menu tab has an order of its own, moved the same way.
    let menu = server.get(&mut admin, "/admin/pages/menu").await;
    let before = order(&menu.body);
    let first = first_row_id(&server, &mut admin).await;
    let dragged = server
        .post(
            &mut admin,
            "/admin/pages/menu/move",
            &format!("id={first}&place=3"),
        )
        .await;
    assert_eq!(dragged.status, StatusCode::NO_CONTENT);
    let menu = server.get(&mut admin, "/admin/pages/menu").await;
    assert_eq!(order(&menu.body), [before[1], before[2], before[0]]);
}

#[tokio::test]
async fn branding_and_the_theme_template_are_tabs_of_appearance() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for path in ["/admin/look", "/admin/branding", "/admin/look/template"] {
        let page = server.get(&mut admin, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        for tab in ["/admin/look", "/admin/branding", "/admin/look/template"] {
            assert!(
                page.body.contains(&format!("href=\"{tab}\"")),
                "{path}: {tab}"
            );
        }
        let menu = settings_menu_of(&page.body);
        assert!(!menu.contains("/admin/branding"), "{path}: {menu}");
        assert!(
            menu.contains("href=\"/admin/look\" aria-current=\"page\""),
            "{path}: {menu}"
        );
    }
    let soon = server.get(&mut admin, "/admin/look/template").await;
    assert!(soon.body.contains("No themes of your own yet."));
    for word in ["logo", "branding", "favicon"] {
        let found = server.get(&mut admin, &format!("/admin?q={word}")).await;
        assert!(
            found
                .body
                .contains("Theme, colours, a background picture, and your name"),
            "{word}"
        );
    }
}

#[tokio::test]
async fn email_and_cloudflare_are_compact_in_one_column() {
    // The compact Settings layout (bottleship.css) puts these two in one column of short
    // groups and folds (`one-column`); every other Settings page keeps its columns.
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let body_tag = |page: &str| {
        page.split("<body")
            .nth(1)
            .and_then(|rest| rest.split('>').next())
            .unwrap_or("")
            .to_string()
    };
    for path in ["/admin/mail", "/admin/cloudflare"] {
        let page = server.get(&mut admin, path).await;
        assert!(body_tag(&page.body).contains("one-column"), "{path}");
    }
    for path in ["/admin/users", "/admin/settings"] {
        let page = server.get(&mut admin, path).await;
        assert!(!body_tag(&page.body).contains("one-column"), "{path}");
    }
}

/// The Analytics tab was an empty placeholder: it is gone from the tabs, and
/// its old address opens the Map.
#[tokio::test]
async fn the_empty_analytics_tab_is_gone_and_its_address_opens_the_map() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let map = server.get(&mut admin, "/admin/network-map").await;
    assert_eq!(map.status, StatusCode::OK);
    assert!(!map.body.contains("tab=analytics"));
    assert!(!map.body.contains(">Analytics<"));
    let old = server
        .get(&mut admin, "/admin/network-map?tab=analytics")
        .await;
    assert_eq!(old.status, StatusCode::OK);
    assert!(!old.body.contains("Analytics is not set up"));
    // The page itself: the bar around it keeps the address, to come back to.
    let main = old.body.split("<main").nth(1).unwrap();
    assert!(!main.contains("tab=analytics") && !main.contains(">Analytics<"));
}
