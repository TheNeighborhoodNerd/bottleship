//! Roadmap step 21, site polish (f30, f31, f29, f34), from a browser's
//! side: link previews, the logo and favicon, robots.txt and sitemap.xml,
//! redirects and friendly error pages, the privacy page, and downloading or
//! deleting your own data.
//!
//! "Done when": shared links show a proper preview card, search engines see a
//! sitemap of public pages only, old addresses redirect, and a privacy page
//! template is ready.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, SecretKey, SetUpConfirm, SetUpStart};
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
            icons: bottleship::icons::Icons::new(db.clone()),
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

fn locations(sitemap: &str) -> Vec<String> {
    sitemap
        .split("<loc>")
        .skip(1)
        .map(|part| part.split("</loc>").next().unwrap().to_string())
        .collect()
}

// ----- f30: site basics -------------------------------------------------------------

#[tokio::test]
async fn shared_links_get_a_preview_card_only_on_public_pages() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let saved = server
        .settings(&mut admin, "Sam's lab", "Notes from Sam's \"home lab\".")
        .await;
    assert_eq!(saved.location(), "/admin/settings?notice=saved");
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    server
        .page(
            &mut admin,
            "About",
            "about",
            "everyone",
            false,
            "Who we are & why.",
        )
        .await;
    server
        .page(
            &mut admin,
            "Members",
            "members",
            "signed_in",
            false,
            "Secret",
        )
        .await;
    let mut stranger = Browser::default();

    // At home Bottleship doesn't know its own whole address, so the card has a
    // title and a description but no address and no picture.
    let login = server.get(&mut stranger, "/login").await;
    assert!(
        login.body.contains("property=\"og:title\""),
        "{}",
        login.body
    );
    assert!(
        login
            .body
            .contains("property=\"og:site_name\" content=\"Sam's lab\""),
        "{}",
        login.body
    );
    assert!(
        login
            .body
            .contains("name=\"description\" content=\"Notes from Sam's &quot;home lab&quot;.\"")
    );
    assert!(
        login
            .body
            .contains("name=\"twitter:card\" content=\"summary\"")
    );
    assert!(
        login
            .body
            .contains("property=\"og:type\" content=\"website\"")
    );
    assert!(!login.body.contains("og:url"));
    assert!(!login.body.contains("og:image"));
    assert_eq!(login.header("x-robots-tag"), "");

    // A page's own description wins over the site's.
    let about = server.get(&mut stranger, "/p/about").await;
    assert!(
        about
            .body
            .contains("name=\"description\" content=\"Who we are &amp; why.\"")
    );
    assert!(
        about
            .body
            .contains("property=\"og:description\" content=\"Who we are &amp; why.\"")
    );
    assert_eq!(about.header("x-robots-tag"), "");
    let help = server.get(&mut stranger, "/p/help").await;
    assert!(
        help.body
            .contains("content=\"Notes from Sam's &quot;home lab&quot;.\"")
    );

    // A page behind sign-in carries no tags and says "keep out".
    let members = server.get(&mut admin, "/p/members").await;
    assert_eq!(members.status, StatusCode::OK);
    assert!(!members.body.contains("og:"));
    assert!(!members.body.contains("name=\"description\""));
    assert_eq!(members.header("x-robots-tag"), "noindex");
    // So does a draft of a public page, and the admin pages.
    server
        .page(&mut admin, "Draft", "draft", "everyone", true, "Not yet")
        .await;
    let draft = server.get(&mut admin, "/p/draft").await;
    assert!(!draft.body.contains("og:"));
    assert_eq!(draft.header("x-robots-tag"), "noindex");
    assert_eq!(
        server
            .get(&mut admin, "/admin")
            .await
            .header("x-robots-tag"),
        "noindex"
    );
    assert_eq!(
        server
            .get(&mut admin, "/account")
            .await
            .header("x-robots-tag"),
        "noindex"
    );

    // Online, the addresses are whole, and the logo is the picture.
    let sent = server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "logo.png", PNG)],
        )
        .await;
    assert_eq!(
        sent.location(),
        "/admin/branding?notice=logo_saved#logo-heading"
    );
    server.go_online().await;
    let login = server.get(&mut stranger, "/login").await;
    assert!(
        login
            .body
            .contains("property=\"og:url\" content=\"https://example.com/login\""),
        "{}",
        login.body
    );
    assert!(
        login
            .body
            .contains("property=\"og:image\" content=\"https://example.com/site-logo?v=1\"")
    );
    let about = server.get(&mut stranger, "/p/about").await;
    assert!(
        about
            .body
            .contains("property=\"og:url\" content=\"https://example.com/p/about\"")
    );
}

#[tokio::test]
async fn the_logo_is_checked_by_its_bytes_and_becomes_the_favicon() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut stranger = Browser::default();

    // No logo: Bottleship's own icon, and the page links to it.
    let icon = server.get(&mut stranger, "/favicon.ico").await;
    assert_eq!(icon.status, StatusCode::OK);
    assert_eq!(icon.header("content-type"), "image/svg+xml");
    let login = server.get(&mut stranger, "/login").await;
    assert!(
        login
            .body
            .contains("<link rel=\"icon\" href=\"/favicon.ico?v=0\">")
    );
    assert!(!login.body.contains("site-logo"));
    assert_eq!(
        server.get(&mut stranger, "/site-logo").await.status,
        StatusCode::NOT_FOUND
    );

    // A PNG is taken, and refusals say why.
    let svg = server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File(
                "logo",
                "logo.svg",
                b"<svg onload=alert(1)></svg>",
            )],
        )
        .await;
    assert_eq!(svg.status, StatusCode::OK);
    assert!(
        svg.body
            .contains("That is not a PNG, JPEG, GIF or WebP picture.")
    );
    let mut big = PNG.to_vec();
    big.resize(1024 * 1024 + 1, 0);
    let too_big = server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "big.png", &big)],
        )
        .await;
    assert!(
        too_big
            .body
            .contains("That picture is too big. The most is 1 MB.")
    );
    let nothing = server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "", b"")],
        )
        .await;
    assert!(nothing.body.contains("Choose a picture first."));
    assert_eq!(
        server.get(&mut stranger, "/site-logo").await.status,
        StatusCode::NOT_FOUND
    );

    let saved = server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "logo.png", PNG)],
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    let logo = server.get(&mut stranger, "/site-logo?v=1").await;
    assert_eq!(logo.header("content-type"), "image/png");
    assert_eq!(logo.header("x-content-type-options"), "nosniff");
    assert_eq!(logo.bytes, PNG);
    let icon = server.get(&mut stranger, "/favicon.ico").await;
    assert_eq!(icon.header("content-type"), "image/png");
    assert_eq!(icon.bytes, PNG);

    // Every page links the icon and shows the logo beside the name.
    let login = server.get(&mut stranger, "/login").await;
    assert!(
        login
            .body
            .contains("<link rel=\"icon\" href=\"/favicon.ico?v=1\">")
    );
    assert!(
        login
            .body
            .contains("<img class=\"site-logo\" src=\"/site-logo?v=1\" alt=\"Bottleship\">")
    );
    // Changing it bumps the version, so browsers fetch the new picture.
    server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "again.png", PNG)],
        )
        .await;
    assert!(
        server
            .get(&mut stranger, "/login")
            .await
            .body
            .contains("/site-logo?v=2")
    );

    // Members can't change it.
    let mut robin = server.member(&mut admin, "Robin").await;
    let refused = server
        .upload(
            &mut robin,
            "/admin/settings/logo",
            &[Part::File("logo", "x.png", PNG)],
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    // Removing it brings Bottleship's icon back.
    let removed = server
        .post(&mut admin, "/admin/settings/logo/remove", "")
        .await;
    assert_eq!(
        removed.location(),
        "/admin/branding?notice=logo_removed#logo-heading"
    );
    assert_eq!(
        server
            .get(&mut stranger, "/favicon.ico")
            .await
            .header("content-type"),
        "image/svg+xml"
    );
    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Changed or removed the logo"));
}

#[tokio::test]
async fn a_long_site_description_is_refused() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let refused = server.settings(&mut admin, "Lab", &"a".repeat(201)).await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(
        refused
            .body
            .contains("The site description must be 200 characters or fewer")
    );
    let kept = server.settings(&mut admin, "Lab", &"a".repeat(200)).await;
    assert_eq!(kept.status, StatusCode::SEE_OTHER);
    // A form sent without the box (an older page) keeps what was written.
    let older = server
        .post(
            &mut admin,
            "/admin/settings",
            "site_name=Lab&activity_days=30&time_zone=UTC",
        )
        .await;
    assert_eq!(older.status, StatusCode::SEE_OTHER);
    let page = server.get(&mut admin, "/admin/settings").await;
    assert!(page.body.contains(&"a".repeat(200)));
}

// ----- f31: search engines ----------------------------------------------------------

#[tokio::test]
async fn robots_and_sitemap_name_only_what_a_stranger_may_open() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut stranger = Browser::default();

    // At home: everyone is kept out, and there is no sitemap.
    let robots = server.get(&mut stranger, "/robots.txt").await;
    assert_eq!(robots.status, StatusCode::OK);
    assert_eq!(robots.body, "User-agent: *\nDisallow: /\n");
    assert_eq!(
        server.get(&mut stranger, "/sitemap.xml").await.status,
        StatusCode::NOT_FOUND
    );

    // One page of each kind of access, and a draft.
    for (title, slug, access, draft) in [
        ("Everyone", "everyone", "everyone", false),
        ("Signed in", "signed-in", "signed_in", false),
        ("Power users", "power", "power_users", false),
        ("Super users", "super", "super_users", false),
        ("A group", "group", "groups", false),
        ("Admins", "admins", "admins", false),
        ("Draft", "draft", "everyone", true),
        ("Second", "second", "everyone", false),
    ] {
        server
            .page(&mut admin, title, slug, access, draft, "")
            .await;
    }

    server.go_online().await;
    let robots = server.get(&mut stranger, "/robots.txt").await;
    assert!(
        robots
            .body
            .contains("Sitemap: https://example.com/sitemap.xml")
    );
    assert!(robots.body.contains("Disallow: /admin\n"));
    assert!(robots.body.contains("Disallow: /account\n"));
    assert!(robots.body.contains("Allow: /\n"));
    assert!(!robots.body.contains("Disallow: /\n"));
    assert_eq!(robots.header("x-robots-tag"), "");

    let sitemap = server.get(&mut stranger, "/sitemap.xml").await;
    assert_eq!(sitemap.status, StatusCode::OK);
    assert_eq!(
        sitemap.header("content-type"),
        "application/xml; charset=utf-8"
    );
    assert_eq!(sitemap.header("x-robots-tag"), "");
    assert_eq!(
        locations(&sitemap.body),
        vec![
            "https://example.com/login",
            "https://example.com/p/everyone",
            "https://example.com/p/second",
        ]
    );
    assert!(sitemap.body.contains("<lastmod>"));
    for private in ["signed-in", "power", "super", "group", "admins", "draft"] {
        assert!(!sitemap.body.contains(private), "{private}");
    }
}

#[tokio::test]
async fn a_websites_own_robots_and_sitemap_win_and_private_sites_are_kept_out() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server
        .add_blog(
            &mut admin,
            BLOG_ONLINE,
            &[
                ("index.html", b"<p>home</p>"),
                ("about/index.html", b"<p>about</p>"),
                ("post.html", b"<p>post</p>"),
                ("404.html", b"<p>gone</p>"),
                ("style.css", b"p{}"),
            ],
        )
        .await;
    server.set_site_access(&mut admin, &id, "everyone").await;
    let own = server
        .add_blog(
            &mut admin,
            "own.example.com",
            &[
                ("index.html", b"hi"),
                ("robots.txt", b"User-agent: *\nDisallow: /secret\n"),
                ("sitemap.xml", b"<own/>"),
            ],
        )
        .await;
    server.set_site_access(&mut admin, &own, "everyone").await;
    let private = server
        .add_blog(&mut admin, "private.example.com", &[("index.html", b"hi")])
        .await;
    server
        .set_site_access(&mut admin, &private, "signed_in")
        .await;
    let mut stranger = Browser::default();

    // At home, even a public site says nothing about itself to crawlers.
    let at_home = server
        .add_blog(
            &mut admin,
            "home.bottleship.lan",
            &[("index.html", b"<p>home</p>")],
        )
        .await;
    server
        .set_site_access(&mut admin, &at_home, "everyone")
        .await;
    let robots = server
        .get_at(&mut stranger, "home.bottleship.lan:8585", "/robots.txt")
        .await;
    assert_eq!(robots.status, StatusCode::OK, "home: {}", robots.body);
    assert_eq!(robots.body, "User-agent: *\nDisallow: /\n");
    assert_eq!(
        server
            .get_at(&mut stranger, "home.bottleship.lan:8585", "/sitemap.xml")
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    server.go_online().await;
    let robots = server
        .get_at(&mut stranger, BLOG_ONLINE, "/robots.txt")
        .await;
    assert_eq!(
        robots.body,
        "User-agent: *\nAllow: /\n\nSitemap: https://blog.example.com/sitemap.xml\n"
    );
    let sitemap = server
        .get_at(&mut stranger, BLOG_ONLINE, "/sitemap.xml")
        .await;
    assert_eq!(sitemap.status, StatusCode::OK);
    assert_eq!(
        locations(&sitemap.body),
        vec![
            "https://blog.example.com/about/",
            "https://blog.example.com/",
            "https://blog.example.com/post.html",
        ],
        "404.html and non-html files are left out"
    );

    // The zip's own files win.
    let robots = server
        .get_at(&mut stranger, "own.example.com", "/robots.txt")
        .await;
    assert_eq!(robots.body, "User-agent: *\nDisallow: /secret\n");
    let sitemap = server
        .get_at(&mut stranger, "own.example.com", "/sitemap.xml")
        .await;
    assert_eq!(sitemap.body, "<own/>");

    // A private site: strangers are sent to sign in, and its pages say
    // "keep out"; once let in, robots.txt says Disallow and there is no sitemap.
    // Bottleship's own robots.txt for it is answered before the sign-in check, so
    // a crawler is told to keep out rather than sent to a sign-in page.
    let asked = server
        .get_at(&mut stranger, "private.example.com", "/robots.txt")
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    assert_eq!(asked.body, "User-agent: *\nDisallow: /\n");
    assert_eq!(asked.header("x-robots-tag"), "noindex");
    // Anything else on it still needs a sign-in.
    let page = server
        .get_at(&mut stranger, "private.example.com", "/")
        .await;
    assert_eq!(page.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_private_sites_own_robots_stays_behind_the_check_and_signed_in_gets_disallow() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let own = server
        .add_blog(
            &mut admin,
            "ownpriv.bottleship.lan",
            &[
                ("index.html", b"hi"),
                ("robots.txt", b"User-agent: *\nDisallow: /mine\n"),
            ],
        )
        .await;
    server.set_site_access(&mut admin, &own, "signed_in").await;
    let generated = server
        .add_blog(
            &mut admin,
            "genpriv.bottleship.lan",
            &[("index.html", b"hi")],
        )
        .await;
    server
        .set_site_access(&mut admin, &generated, "signed_in")
        .await;
    server.get(&mut admin, "/admin").await;
    let mut stranger = Browser::default();

    // The zip's own file is not shown to a stranger.
    let hidden = server
        .get_at(&mut stranger, "ownpriv.bottleship.lan:8585", "/robots.txt")
        .await;
    assert_eq!(hidden.status, StatusCode::SEE_OTHER);
    assert!(!hidden.body.contains("/mine"));

    // Signed in: the generated file keeps crawlers out, and there is no sitemap.
    let host = "genpriv.bottleship.lan:8585";
    let first = server.get_at(&mut admin, host, "/").await;
    assert_eq!(first.status, StatusCode::SEE_OTHER);
    let rest = first.location().strip_prefix("http://").unwrap();
    let (siab, enter) = rest.split_once('/').unwrap();
    assert_eq!(siab, BOTTLESHIP);
    let entered = server
        .send(
            &mut admin,
            Method::GET,
            BOTTLESHIP,
            &format!("/{enter}"),
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    // Signed in, Bottleship shows a page whose link carries the one-time ticket.
    // (The sidebar also links to the site, so look only inside the page itself.)
    let link = entered
        .body
        .split("<main")
        .nth(1)
        .unwrap_or("")
        .split("href=\"http://genpriv.bottleship.lan:8585/")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("no link: {}", entered.status))
        .replace("&amp;", "&");
    let pass = link.as_str();
    let passed = server.get_at(&mut admin, host, &format!("/{pass}")).await;
    assert_eq!(passed.status, StatusCode::SEE_OTHER, "{}", passed.body);
    let home = server.get_at(&mut admin, host, passed.location()).await;
    assert_eq!(home.status, StatusCode::OK, "{}", home.body);
    let robots = server.get_at(&mut admin, host, "/robots.txt").await;
    assert_eq!(robots.body, "User-agent: *\nDisallow: /\n");
    let sitemap = server.get_at(&mut admin, host, "/sitemap.xml").await;
    assert_eq!(sitemap.status, StatusCode::NOT_FOUND);
}

// ----- f29: redirects and error pages --------------------------------------------------

async fn add_redirect(
    server: &Server,
    admin: &mut Browser,
    place: &str,
    from: &str,
    to: &str,
    kind: &str,
) -> Answer {
    server
        .post(
            admin,
            "/admin/redirects",
            &format!(
                "place={place}&from={}&to={}&kind={kind}",
                bottleship_encode(from),
                bottleship_encode(to)
            ),
        )
        .await
}

fn bottleship_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'/' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn redirects_fill_gaps_on_bottleships_address_and_never_cover_a_real_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut admin, "Help", "help", "everyone", false, "")
        .await;
    let mut visitor = Browser::default();

    let added = add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/old-help",
        "/p/help",
        "permanent",
    )
    .await;
    assert_eq!(added.location(), "/admin/redirects?notice=added");
    add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/moved/",
        "https://example.org/new?x=1",
        "temporary",
    )
    .await;
    // Over a real page, and over Bottleship's own routes: saved, but never fire.
    add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/p/help",
        "/login",
        "permanent",
    )
    .await;
    add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/login",
        "/p/help",
        "permanent",
    )
    .await;
    add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/admin",
        "/p/help",
        "permanent",
    )
    .await;
    // A renamed page: the old name has no page at all.
    add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/p/old-name",
        "/p/help",
        "permanent",
    )
    .await;

    let permanent = server.get(&mut visitor, "/old-help").await;
    assert_eq!(permanent.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(permanent.location(), "/p/help");
    // A trailing slash and percent codes match the same way; the visitor's
    // query is not carried over.
    assert_eq!(
        server.get(&mut visitor, "/old-help/").await.status,
        StatusCode::MOVED_PERMANENTLY
    );
    assert_eq!(
        server.get(&mut visitor, "/old%2Dhelp?x=1").await.location(),
        "/p/help"
    );
    let temporary = server.get(&mut visitor, "/moved").await;
    assert_eq!(temporary.status, StatusCode::FOUND);
    assert_eq!(temporary.location(), "https://example.org/new?x=1");
    assert_eq!(temporary.header("cache-control"), "no-store");
    assert_eq!(
        server.get(&mut visitor, "/p/old-name").await.location(),
        "/p/help"
    );

    // Real pages and routes keep answering.
    assert_eq!(
        server.get(&mut visitor, "/p/help").await.status,
        StatusCode::OK
    );
    let login = server.get(&mut visitor, "/login").await;
    assert_eq!(login.status, StatusCode::OK);
    assert!(login.body.contains("Sign in"));
    assert_eq!(
        server.get(&mut visitor, "/admin").await.status,
        StatusCode::UNAUTHORIZED
    );
    // Posting somewhere unknown is not redirected either.
    assert_eq!(
        server.post(&mut visitor, "/old-help", "").await.status,
        StatusCode::NOT_FOUND
    );

    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Added a redirect"));
    let list = server.get(&mut admin, "/admin/redirects").await;
    assert!(list.body.contains("/old-help"));
    // Deleting ends it.
    let id = list
        .body
        .split("name=\"id\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    let deleted = server
        .post(&mut admin, "/admin/redirects/delete", &format!("id={id}"))
        .await;
    assert_eq!(deleted.location(), "/admin/redirects?notice=deleted");
    let again = server
        .post(&mut admin, "/admin/redirects/delete", &format!("id={id}"))
        .await;
    assert_eq!(again.location(), "/admin/redirects?notice=gone");
    assert!(server.get(&mut visitor, "/log").await.status == StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn bad_redirects_are_refused_with_a_reason() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let ok = add_redirect(&server, &mut admin, "bottleship", "/a", "/b", "permanent").await;
    assert_eq!(ok.status, StatusCode::SEE_OTHER);
    for (from, to, words) in [
        ("/a", "/c", "There is already a redirect from that address."),
        ("/b", "/a", "round in a circle"),
        ("/x", "/x/", "The old and new address are the same."),
        ("old", "/x", "The old address must start with /"),
        ("/a?x=1", "/x", "The old address must start with /"),
        ("/a/../b", "/x", "The old address must start with /"),
        (
            "/x",
            "javascript:alert(1)",
            "Send people to a page on this address",
        ),
        (
            "/x",
            "//elsewhere.example",
            "Send people to a page on this address",
        ),
        (
            "/x",
            "/y\nSet-Cookie: a=b",
            "Send people to a page on this address",
        ),
        (
            "/x",
            "ftp://example.org/",
            "Send people to a page on this address",
        ),
    ] {
        let answer = add_redirect(&server, &mut admin, "bottleship", from, to, "permanent").await;
        assert_eq!(answer.status, StatusCode::OK, "{from} {to}");
        assert!(answer.body.contains(words), "{from} {to}: {}", answer.body);
    }
    // A longer circle, three steps round.
    add_redirect(&server, &mut admin, "bottleship", "/c1", "/c2", "permanent").await;
    add_redirect(&server, &mut admin, "bottleship", "/c2", "/c3", "permanent").await;
    let round = add_redirect(&server, &mut admin, "bottleship", "/c3", "/c1", "permanent").await;
    assert!(round.body.contains("round in a circle"));

    // Only admins.
    let mut robin = server.member(&mut admin, "Robin").await;
    assert_eq!(
        server.get(&mut robin, "/admin/redirects").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        add_redirect(&server, &mut robin, "bottleship", "/z", "/b", "permanent")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        server
            .get(&mut Browser::default(), "/admin/redirects")
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn website_redirects_fill_gaps_and_a_private_site_is_checked_first() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let with_404 = server
        .add_blog(
            &mut admin,
            "blog.bottleship.lan",
            &[
                ("index.html", b"<p>home</p>"),
                ("404.html", b"<p>my own 404</p>"),
                ("new.html", b"<p>new</p>"),
            ],
        )
        .await;
    server
        .set_site_access(&mut admin, &with_404, "everyone")
        .await;
    let plain = server
        .add_blog(
            &mut admin,
            "plain.bottleship.lan",
            &[("index.html", b"<p>plain</p>")],
        )
        .await;
    server.set_site_access(&mut admin, &plain, "everyone").await;
    let secret = server
        .add_blog(
            &mut admin,
            "secret.bottleship.lan",
            &[("index.html", b"<p>private</p>")],
        )
        .await;
    server
        .set_site_access(&mut admin, &secret, "signed_in")
        .await;

    let added = add_redirect(
        &server,
        &mut admin,
        &format!("site-{with_404}"),
        "/old.html",
        "/new.html",
        "permanent",
    )
    .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    // Over a real file: saved, never fires.
    add_redirect(
        &server,
        &mut admin,
        &format!("site-{with_404}"),
        "/new.html",
        "/",
        "permanent",
    )
    .await;
    add_redirect(
        &server,
        &mut admin,
        &format!("site-{secret}"),
        "/was-here",
        "/",
        "temporary",
    )
    .await;
    // The same path on another place is not a duplicate.
    let other = add_redirect(
        &server,
        &mut admin,
        &format!("site-{plain}"),
        "/old.html",
        "/",
        "permanent",
    )
    .await;
    assert_eq!(other.status, StatusCode::SEE_OTHER);

    // Bottleship learns its own address when an admin opens the admin home; a
    // private site sends strangers there to sign in.
    server.get(&mut admin, "/admin").await;
    let mut visitor = Browser::default();
    let moved = server
        .get_at(&mut visitor, "blog.bottleship.lan:8585", "/old.html")
        .await;
    assert_eq!(moved.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(moved.location(), "/new.html");
    let real = server
        .get_at(&mut visitor, "blog.bottleship.lan:8585", "/new.html")
        .await;
    assert_eq!(real.status, StatusCode::OK);
    assert!(real.body.contains("<p>new</p>"));
    // The zip's own 404.html shows only when nothing matches.
    let missing = server
        .get_at(&mut visitor, "blog.bottleship.lan:8585", "/nothing")
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body, "<p>my own 404</p>");
    // A site with none gets a short friendly page instead of bare words.
    let friendly = server
        .get_at(&mut visitor, "plain.bottleship.lan:8585", "/nothing")
        .await;
    assert_eq!(friendly.status, StatusCode::NOT_FOUND);
    assert!(friendly.body.contains("<h1>Page not found</h1>"));
    assert!(friendly.body.contains("Go to the start page"));
    assert!(!friendly.body.contains("/static/bottleship.css"));
    assert_eq!(friendly.header("content-type"), "text/html; charset=utf-8");

    // A private site: a stranger is sent to sign in first, whatever the
    // path, so a redirect can't say where a private page went.
    let first = server
        .get_at(&mut visitor, "secret.bottleship.lan:8585", "/was-here")
        .await;
    assert_eq!(first.status, StatusCode::SEE_OTHER);
    assert!(
        first.location().contains("/sites/enter"),
        "{}",
        first.location()
    );
    assert_eq!(first.header("x-robots-tag"), "noindex");
}

#[tokio::test]
async fn error_pages_are_themed_and_the_admin_may_choose_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let applied = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", "standard"),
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
        applied.body
    );
    let mut visitor = Browser::default();

    let lost = server.get(&mut visitor, "/no/such/page").await;
    assert_eq!(lost.status, StatusCode::NOT_FOUND);
    assert!(lost.body.contains("<h1>Page not found</h1>"));
    assert!(lost.body.contains("/static/theme.css?v=2"));
    assert!(lost.body.contains("href=\"/\">Back to the start</a>"));
    assert_eq!(lost.header("x-robots-tag"), "noindex");

    let lost_page = server
        .page(&mut admin, "Oops", "oops", "everyone", false, "")
        .await;
    let private = server
        .page(&mut admin, "Private", "private", "signed_in", false, "")
        .await;
    // A page that isn't open to everyone can't be chosen.
    let refused = server
        .post(
            &mut admin,
            "/admin/settings/not-found",
            &format!("not_found_page={private}"),
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.body.contains("not open to everyone"));
    let chosen = server
        .post(
            &mut admin,
            "/admin/settings/not-found",
            &format!("not_found_page={lost_page}"),
        )
        .await;
    assert!(
        chosen
            .location()
            .starts_with("/admin/pages?notice=not_found_saved")
    );
    let shown = server.get(&mut visitor, "/no/such/page").await;
    assert_eq!(shown.status, StatusCode::NOT_FOUND);
    assert!(shown.body.contains("<h1>Oops</h1>"));
    assert!(!shown.body.contains("og:"));
    assert_eq!(shown.header("x-robots-tag"), "noindex");

    // If the chosen page stops being public, Bottleship's own page returns.
    let id = lost_page.clone();
    let hidden = server
        .upload(
            &mut admin,
            "/admin/page",
            &[
                Part::Text("id", &id),
                Part::Text("title", "Oops"),
                Part::Text("slug", "oops"),
                Part::Text("layout", "plain"),
                Part::Text("body", "x"),
                Part::Text("access", "signed_in"),
                Part::File("picture", "", b""),
            ],
        )
        .await;
    assert!(hidden.location().ends_with("notice=saved"));
    let shown = server.get(&mut visitor, "/no/such/page").await;
    assert!(shown.body.contains("<h1>Page not found</h1>"));
    assert!(!shown.body.contains("Oops"));
    // "Use Bottleship's own" clears the choice.
    let cleared = server
        .post(&mut admin, "/admin/settings/not-found", "not_found_page=")
        .await;
    assert!(
        cleared
            .location()
            .starts_with("/admin/pages?notice=not_found_saved")
    );
}

// ----- f34: privacy -----------------------------------------------------------------

#[tokio::test]
async fn the_privacy_template_says_what_bottleship_really_does() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.settings(&mut admin, "Lab", "").await;
    let id = server.make_page(&mut admin, "privacy", "").await;
    let editor = server
        .get(&mut admin, &format!("/admin/page?id={id}"))
        .await;
    assert!(
        editor.body.contains(">Privacy</textarea>") || editor.body.contains("value=\"Privacy\"")
    );
    assert!(editor.body.contains("Entries are deleted after 30 days."));
    assert!(editor.body.contains("no cookie banner"));
    assert!(
        editor
            .body
            .contains("never sends anything about its visitors to anyone")
    );
    assert!(editor.body.contains("value=\"help\" checked"));
    // Like any page it starts for admins only.
    assert_eq!(
        server
            .get(&mut Browser::default(), "/p/privacy")
            .await
            .status,
        StatusCode::SEE_OTHER
    );
}

// ----- f34: download and delete -------------------------------------------------------

async fn robin_with_two_factor(
    server: &Server,
    admin: &mut Browser,
) -> (Browser, String, Vec<String>) {
    let mut robin = server.member(admin, "Robin").await;
    let cookie = robin.cookies[BOTTLESHIP].clone();
    let token = cookie
        .strip_prefix("bottleship_session=")
        .unwrap()
        .to_string();
    let Some(bottleship::auth::Session::Member(user)) =
        server.auth.session_for_token(&token, now()).await.unwrap()
    else {
        panic!("expected a member");
    };
    let at = now();
    let SetUpStart::Started(details) = server.auth.start_second_step(&user, at).await.unwrap()
    else {
        panic!("expected set-up to start");
    };
    let code = details.secret.code_at(at).unwrap();
    let SetUpConfirm::Done {
        result,
        recovery_codes,
    } = server
        .auth
        .confirm_second_step(&token, &code, "192.168.1.20".parse().unwrap(), at)
        .await
        .unwrap()
    else {
        panic!("expected two-factor on");
    };
    robin.cookies.insert(
        BOTTLESHIP.to_string(),
        format!("bottleship_session={}", result.token),
    );
    let mut secrets = recovery_codes;
    secrets.push(details.secret.as_text());
    (robin, result.token, secrets)
}

#[tokio::test]
async fn downloading_your_data_needs_proof_and_holds_no_secrets() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let (mut robin, token, secrets) = robin_with_two_factor(&server, &mut admin).await;
    server
        .post(
            &mut robin,
            "/account/email",
            &format!(
                "email=robin%40example.com&email_password={}",
                encoded(ROBIN_PASSWORD)
            ),
        )
        .await;

    // A page, not a file, until the password is right.
    let wrong = server
        .post(&mut robin, "/account/data", "data_proof=not+it")
        .await;
    assert_eq!(wrong.status, StatusCode::OK);
    assert!(wrong.body.contains("That password is not right"));
    assert!(wrong.header("content-disposition").is_empty());
    let none = server.post(&mut robin, "/account/data", "").await;
    assert!(none.body.contains("That password is not right"));
    // A plain visit is not allowed.
    assert_eq!(
        server.get(&mut robin, "/account/data").await.status,
        StatusCode::METHOD_NOT_ALLOWED
    );
    // Nor from another site.
    let cross = server
        .send(
            &mut robin,
            Method::POST,
            BOTTLESHIP,
            "/account/data",
            &[("sec-fetch-site", "cross-site")],
            format!("data_proof={}", encoded(ROBIN_PASSWORD)).into_bytes(),
        )
        .await;
    assert_eq!(cross.status, StatusCode::FORBIDDEN);

    let file = server
        .post(
            &mut robin,
            "/account/data",
            &format!("data_proof={}", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(file.status, StatusCode::OK);
    assert_eq!(
        file.header("content-type"),
        "application/json; charset=utf-8"
    );
    assert!(
        file.header("content-disposition")
            .starts_with("attachment;")
    );
    assert_eq!(file.header("cache-control"), "no-store");
    let data: serde_json::Value = serde_json::from_str(&file.body).unwrap();
    assert_eq!(data["account"]["name"], "Robin");
    assert_eq!(data["account"]["rank"], "User");
    assert_eq!(data["account"]["email"], "robin@example.com");
    assert_eq!(data["account"]["email_confirmed"], false);
    assert_eq!(data["account"]["two_factor_on"], true);
    assert_eq!(data["account"]["home_boards"], serde_json::json!([]));
    assert_eq!(
        data["account"]["ways_to_sign_in"],
        serde_json::json!(["Bottleship password"])
    );
    assert!(data["account"]["created_at"].as_i64().unwrap() > 0);
    assert!(!data["signed_in_browsers"].as_array().unwrap().is_empty());
    let events: Vec<&str> = data["activity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    assert!(events.contains(&"account_created"), "{events:?}");
    assert!(events.contains(&"two_factor_on"), "{events:?}");

    // No hash, secret, recovery code or token anywhere in the file.
    let hash: String = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT password_hash FROM accounts WHERE username = 'Robin'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2"));
    let mut forbidden = vec![hash, token, ROBIN_PASSWORD.to_string()];
    forbidden.extend(secrets);
    for needle in forbidden {
        assert!(!file.body.contains(&needle), "found {needle}");
    }
    assert!(!file.body.contains("$argon2"));

    // The log says so, and an admin changing Robin's rank shows up as "by"
    // the admin without the admin's address.
    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Downloaded their own data"));
    let users = server.get(&mut admin, "/admin/users").await;
    assert!(users.body.contains("Robin"));
    let again = server
        .post(
            &mut robin,
            "/account/data",
            &format!("data_proof={}", encoded(ROBIN_PASSWORD)),
        )
        .await;
    let data: serde_json::Value = serde_json::from_str(&again.body).unwrap();
    for entry in data["activity"].as_array().unwrap() {
        if entry["by"] != "you" {
            assert!(entry["address"].is_null(), "{entry}");
        }
    }
}

#[tokio::test]
async fn deleting_your_own_account_needs_proof_and_ends_every_session() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let mut other_browser = server.signed_in("Robin", ROBIN_PASSWORD).await;
    let before = server.get(&mut robin, "/account").await;
    assert!(before.body.contains("Delete my account"));
    assert!(before.body.contains("It can't be undone") || before.body.contains("can't be undone"));
    assert!(!before.body.contains("new, empty account"));

    // Wrong or missing proof: nothing happens.
    let wrong = server
        .post(&mut robin, "/account/delete", "delete_proof=nope")
        .await;
    assert_eq!(wrong.status, StatusCode::OK);
    assert!(wrong.body.contains("That password is not right"));
    assert_eq!(
        server.get(&mut robin, "/account").await.status,
        StatusCode::OK
    );
    assert_eq!(
        server.get(&mut robin, "/account/delete").await.status,
        StatusCode::METHOD_NOT_ALLOWED
    );

    let done = server
        .post(
            &mut robin,
            "/account/delete",
            &format!("delete_proof={}&understand=1", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    assert_eq!(done.location(), "/login?notice=account_deleted");
    // The browser's cookie is cleared, and every other browser is signed out.
    assert!(
        done.headers
            .get_all("set-cookie")
            .iter()
            .any(|c| c.to_str().unwrap().contains("Max-Age=0"))
    );
    assert_eq!(
        server.get(&mut other_browser, "/account").await.status,
        StatusCode::UNAUTHORIZED
    );
    // The name is free, the password no longer works, and the log has it.
    let again = server
        .post(
            &mut Browser::default(),
            "/login",
            &format!("username=Robin&password={}", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    let notice = server
        .get(&mut Browser::default(), "/login?notice=account_deleted")
        .await;
    assert!(notice.body.contains("Your account was deleted."));
    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Deleted their own account"));
    assert!(log.body.contains("Robin"));
    let users = server.get(&mut admin, "/admin/users").await;
    assert!(!users.body.contains(">Robin<"));
}

#[tokio::test]
async fn the_first_admin_cannot_delete_their_own_account() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/account").await;
    assert!(page.body.contains("so it can't be deleted"));
    assert!(!page.body.contains("Delete my account for good"));
    // A hand-made form is refused in the auth code too.
    let forced = server
        .post(
            &mut admin,
            "/account/delete",
            &format!("delete_proof={}&understand=1", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(forced.status, StatusCode::OK);
    assert!(forced.body.contains("so it can't be deleted"));
    assert_eq!(
        server.get(&mut admin, "/account").await.status,
        StatusCode::OK
    );
    let token = admin.cookies[BOTTLESHIP]
        .strip_prefix("bottleship_session=")
        .unwrap()
        .to_string();
    let Some(bottleship::auth::Session::Admin(sam)) =
        server.auth.session_for_token(&token, now()).await.unwrap()
    else {
        panic!("expected the admin");
    };
    let outcome = server
        .auth
        .delete_own_account(&sam.as_member(), "192.168.1.20".parse().unwrap(), now())
        .await
        .unwrap();
    assert_eq!(outcome, bottleship::auth::OwnDelete::IsOwner);
}

#[tokio::test]
async fn a_person_who_signs_in_with_jellyfin_is_told_a_new_account_follows() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let id: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT id FROM accounts WHERE username = 'Robin'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    server
        .auth
        .add_way_in(
            bottleship::auth::AccountId::new(id),
            "jellyfin",
            "jf-robin",
            "192.168.1.20".parse().unwrap(),
            now(),
        )
        .await
        .unwrap();
    let page = server.get(&mut robin, "/account").await;
    assert!(page.body.contains("new, empty account"), "{}", page.body);
}

#[tokio::test]
async fn a_confirmed_address_is_emailed_when_the_account_is_deleted() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET email = 'robin@example.com', email_confirmed = 1
                 WHERE username = 'Robin'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    server
        .mail
        .save(
            bottleship::mail::MailSettings {
                preset: "own".into(),
                host: "mail.example.org".into(),
                port: 587,
                security: bottleship::mail::Security::StartTls,
                username: "sam".into(),
                from_address: "sam@example.com".into(),
                from_name: String::new(),
                link_address: String::new(),
                trusted_certificate: None,
                last_problem: None,
                last_sent_at: None,
            },
            Some("a mail password".into()),
        )
        .await
        .unwrap();
    let done = server
        .post(
            &mut robin,
            "/account/delete",
            &format!("delete_proof={}&understand=1", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    // Sent after the answer, so wait for it.
    let sent = server.wait_for_mail(1).await;
    assert_eq!(sent.len(), 1);
    assert!(sent[0].text.contains("robin@example.com"));
    assert!(sent[0].text.contains("Your account was deleted"));
}

// ----- f34: whose entries go in the download ------------------------------------------

async fn account_id(server: &Server, name: &str) -> i64 {
    let name = name.to_string();
    server
        .db
        .read(move |db| {
            db.query_row(
                "SELECT id FROM accounts WHERE username = ?1",
                [name],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

async fn download_of(server: &Server, browser: &mut Browser) -> serde_json::Value {
    let file = server
        .post(
            browser,
            "/account/data",
            &format!("data_proof={}", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(file.status, StatusCode::OK, "{}", file.body);
    serde_json::from_str(&file.body).unwrap()
}

#[tokio::test]
async fn a_reused_account_number_does_not_inherit_the_old_accounts_entries() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut old = server.member(&mut admin, "Oldname").await;
    let old_id = account_id(&server, "Oldname").await;
    server.get(&mut old, "/account").await;
    // The account goes (as if long ago) and its number is given out again.
    server
        .db
        .call(move |db| {
            db.execute("DELETE FROM accounts WHERE id = ?1", [old_id])?;
            db.execute("UPDATE activity SET at = at - 100000", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let mut lee = server.member(&mut admin, "Lee").await;
    assert_eq!(account_id(&server, "Lee").await, old_id);
    let data = download_of(&server, &mut lee).await;
    let text = data["activity"].to_string();
    assert!(!text.contains("Oldname"), "{text}");
    assert!(text.contains("account_created"), "{text}");
}

#[tokio::test]
async fn a_group_or_setting_named_like_the_person_is_not_theirs() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    server
        .post(&mut admin, "/admin/users/groups", "name=Robin")
        .await;
    server.settings(&mut admin, "Robin", "").await;
    let data = download_of(&server, &mut robin).await;
    let events: Vec<&str> = data["activity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect();
    assert!(!events.contains(&"group_created"), "{events:?}");
    assert!(!events.contains(&"setting_changed"), "{events:?}");
    assert!(events.contains(&"account_created"), "{events:?}");
}

#[tokio::test]
async fn a_failed_sign_in_by_someone_else_keeps_its_time_but_not_its_address() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let wrong = server
        .post(
            &mut Browser::default(),
            "/login",
            "username=Robin&password=not+it+at+all",
        )
        .await;
    assert_eq!(wrong.status, StatusCode::OK);
    let data = download_of(&server, &mut robin).await;
    let failed: Vec<&serde_json::Value> = data["activity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["event"] == "sign_in_failed")
        .collect();
    assert_eq!(failed.len(), 1, "{data}");
    assert!(failed[0]["address"].is_null(), "{}", failed[0]);
    assert!(failed[0]["at"].as_i64().unwrap() > 0);
}

#[tokio::test]
async fn deleting_an_account_cuts_its_number_from_the_log() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let id = account_id(&server, "Robin").await;
    let done = server
        .post(
            &mut robin,
            "/account/delete",
            &format!("delete_proof={}&understand=1", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let left: i64 = server
        .db
        .read(move |db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity WHERE actor_id = ?1",
                [id],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Robin"));
}

// ----- review fixes ------------------------------------------------------------------

async fn set_up_mail(server: &Server) {
    server
        .mail
        .save(
            bottleship::mail::MailSettings {
                preset: "own".into(),
                host: "mail.example.org".into(),
                port: 587,
                security: bottleship::mail::Security::StartTls,
                username: "sam".into(),
                from_address: "sam@example.com".into(),
                from_name: String::new(),
                link_address: String::new(),
                trusted_certificate: None,
                last_problem: None,
                last_sent_at: None,
            },
            Some("a mail password".into()),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn an_unconfirmed_address_is_not_emailed_when_the_account_is_deleted() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET email = 'robin@example.com', email_confirmed = 0
                 WHERE username = 'Robin'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    set_up_mail(&server).await;
    let done = server
        .post(
            &mut robin,
            "/account/delete",
            &format!("delete_proof={}&understand=1", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    // Give a wrongly sent mail time to arrive before saying there is none.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(server.mailbox.sent().is_empty());
}

#[tokio::test]
async fn deleting_needs_the_box_ticked_and_nothing_goes_without_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let page = server.get(&mut robin, "/account").await;
    assert!(page.body.contains("name=\"understand\""));
    assert!(page.body.contains("button-danger"));
    let untick = server
        .post(
            &mut robin,
            "/account/delete",
            &format!("delete_proof={}", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert_eq!(untick.status, StatusCode::OK);
    assert!(untick.body.contains("Tick the box"));
    let wrong_value = server
        .post(
            &mut robin,
            "/account/delete",
            &format!("delete_proof={}&understand=0", encoded(ROBIN_PASSWORD)),
        )
        .await;
    assert!(wrong_value.body.contains("Tick the box"));
    assert!(account_id(&server, "Robin").await > 0);
    assert_eq!(
        server.get(&mut robin, "/account").await.status,
        StatusCode::OK
    );
}

/// Makes Robin's account one with no Bottleship password (as if made by a service).
async fn without_password(server: &Server) {
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET password_hash = '!from-jellyfin' WHERE username = 'Robin'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_account_with_no_password_proves_with_a_fresh_sign_in_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    without_password(&server).await;
    let page = server.get(&mut robin, "/account").await;
    assert!(page.body.contains("set up two-factor within 10 minutes"));
    assert!(page.body.contains("download your data within 10 minutes"));
    assert!(page.body.contains("delete your account within 10 minutes"));

    // Fresh: two-factor start and data download work with no password typed.
    let two_factor_fresh = server
        .post(&mut robin, "/account/two-factor/start", "")
        .await;
    assert_eq!(two_factor_fresh.status, StatusCode::OK);
    assert!(two_factor_fresh.body.contains("href=\"otpauth://totp/"));
    let file = server.post(&mut robin, "/account/data", "").await;
    assert_eq!(file.status, StatusCode::OK, "{}", file.body);
    assert!(
        file.header("content-disposition")
            .starts_with("attachment;")
    );

    // 10 minutes on: asked to sign in again, to the section it came from,
    // and nothing is downloaded or deleted.
    server
        .db
        .call(|db| {
            db.execute("UPDATE sessions SET created_at = created_at - 700", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let two_factor_stale = server
        .post(&mut robin, "/account/two-factor/start", "")
        .await;
    assert_eq!(two_factor_stale.status, StatusCode::SEE_OTHER);
    assert_eq!(
        two_factor_stale.location(),
        "/account?notice=sign_in_again#two-factor-heading"
    );
    let data = server.post(&mut robin, "/account/data", "").await;
    assert_eq!(data.status, StatusCode::SEE_OTHER);
    assert_eq!(
        data.location(),
        "/account?notice=sign_in_again#data-heading"
    );
    assert!(data.header("content-disposition").is_empty());
    let delete = server
        .post(&mut robin, "/account/delete", "understand=1")
        .await;
    assert_eq!(delete.status, StatusCode::SEE_OTHER);
    assert_eq!(
        delete.location(),
        "/account?notice=sign_in_again#delete-heading"
    );
    assert!(account_id(&server, "Robin").await > 0);
}

#[tokio::test]
async fn joining_with_an_invite_is_read_from_the_invite_uses() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let id = account_id(&server, "Robin").await;
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO invites (id, code_hash, made_by, made_at, expires_at, max_uses)
                 VALUES (7, x'00', 1, 1234, 99999999999, 1)",
                [],
            )?;
            db.execute(
                "INSERT INTO invite_uses (invite_id, account_id, username, used_at)
                 VALUES (7, ?1, 'Robin', 2000)",
                [id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let data = download_of(&server, &mut robin).await;
    assert_eq!(data["joined_with_invite_made_at"], 1234);
}

#[tokio::test]
async fn the_logo_version_never_goes_back_after_removing_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for expected in [1, 2] {
        server
            .upload(
                &mut admin,
                "/admin/settings/logo",
                &[Part::File("logo", "logo.png", PNG)],
            )
            .await;
        assert_eq!(server.auth.logo().await.unwrap().unwrap().version, expected);
    }
    server
        .post(&mut admin, "/admin/settings/logo/remove", "")
        .await;
    assert!(server.auth.logo().await.unwrap().is_none());
    server
        .upload(
            &mut admin,
            "/admin/settings/logo",
            &[Part::File("logo", "logo.png", PNG)],
        )
        .await;
    assert_eq!(server.auth.logo().await.unwrap().unwrap().version, 3);
}

#[tokio::test]
async fn a_page_address_is_not_decoded_twice_before_looking_for_a_redirect() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // A page only admins see, and a redirect from its own address.
    server
        .page(&mut admin, "Secret", "secret", "admins", false, "")
        .await;
    add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/p/secret",
        "https://example.org/hit",
        "temporary",
    )
    .await;
    let mut stranger = Browser::default();
    for path in ["/p/secret", "/p/%2573ecret", "/p/%73ecret"] {
        let answer = server.get(&mut stranger, path).await;
        assert!(
            !answer.headers.contains_key("location") || !answer.location().contains("example.org"),
            "{path}: {}",
            answer.location()
        );
    }
    // A page that is simply gone still redirects, spelled either way.
    add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/p/old name",
        "https://example.org/moved",
        "temporary",
    )
    .await;
    let moved = server.get(&mut stranger, "/p/old%20name").await;
    assert_eq!(moved.location(), "https://example.org/moved");
}

#[tokio::test]
async fn redirects_refuse_invisible_format_characters_and_follow_whole_own_addresses() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for (from, to) in [
        ("/a\u{202E}b", "/x"),
        ("/a%E2%80%AEb", "/x"),
        ("/a", "/b\u{200B}c"),
        ("/a", "https://example.org/\u{FEFF}"),
        ("/a", "/b%E2%80%AEc"),
    ] {
        let answer = add_redirect(&server, &mut admin, "bottleship", from, to, "permanent").await;
        assert_eq!(answer.status, StatusCode::OK, "{from:?} {to:?}");
    }
    // The loop through Bottleship's own whole address is found.
    // Bottleship learns its own address when an admin opens the admin home.
    server.get(&mut admin, "/admin").await;
    let ok = add_redirect(&server, &mut admin, "bottleship", "/a", "/b", "permanent").await;
    assert_eq!(ok.status, StatusCode::SEE_OTHER, "{}", ok.body);
    let round = add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/b",
        "http://bottleship.lan:8585/a",
        "permanent",
    )
    .await;
    assert!(round.body.contains("round in a circle"), "{}", round.body);
    let itself = add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/c",
        "http://BOTTLESHIP.lan:8585/c",
        "permanent",
    )
    .await;
    assert!(itself.body.contains("are the same"), "{}", itself.body);
    // Another address is not "here".
    let elsewhere = add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/b",
        "https://example.org/a",
        "permanent",
    )
    .await;
    assert_eq!(elsewhere.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn adding_a_redirect_asks_for_the_password_when_the_sign_in_is_old() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute("UPDATE sessions SET created_at = created_at - 700", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let asked = add_redirect(
        &server,
        &mut admin,
        "bottleship",
        "/a",
        "https://example.org/",
        "temporary",
    )
    .await;
    assert_eq!(asked.status, StatusCode::OK);
    assert!(asked.body.contains("confirm_it_is_you"));
    assert!(server.get(&mut Browser::default(), "/a").await.status != StatusCode::FOUND);
    let listing = server.get(&mut admin, "/admin/redirects").await;
    assert!(!listing.body.contains("example.org"));
}
