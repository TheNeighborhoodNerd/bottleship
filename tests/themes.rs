//! Roadmap step 24, the theme system, from a browser's side: the Look page,
//! applying a look and undoing it, theme packages, the background picture,
//! the rescue routes and each person's own switches.
//!
//! "Done when": an owner makes the site theirs without writing CSS (accent
//! colour, logo, a background picture, a bundled font and corner roundness),
//! applied at once with Undo (2026-11-20: no preview); unreadable colours
//! are refused as they're picked. Themes
//! are packages. Each person can turn on high contrast, larger text and
//! reduced motion for themselves.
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
        Self::with_library(None).await
    }

    async fn with_library(library: Option<bottleship::library::Library>) -> Self {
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
            icons: bottleship::icons::Icons::for_tests(
                db.clone(),
                std::sync::Arc::new(|_: &str| None),
            ),
            caddy: caddy.clone(),
            events: bottleship::events::Events::new(db.clone()),
            library,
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
        // As if a passkey had just confirmed it's them (#514;
        // tests/high_risk.rs tests the asking).
        if ["/admin/plugins/install", "/admin/plugins/on"].contains(&path) {
            self.db
                .call(|db| {
                    db.execute(
                        "UPDATE sessions SET passkey_proof_at = CAST(strftime('%s', 'now') AS INTEGER)",
                        [],
                    )
                })
                .await
                .unwrap();
        }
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

/// Every browser's sign-in and password confirmation, an hour older.
async fn an_hour_later(server: &Server) {
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE sessions SET created_at = created_at - 3600,
                     confirmed_at = confirmed_at - 3600",
                [],
            )
        })
        .await
        .unwrap();
}

// ----- the store -------------------------------------------------------------

#[tokio::test]
async fn a_new_site_has_the_standard_look_and_nothing_to_undo() {
    let server = Server::new().await;
    let look = server.auth.look().await.unwrap();
    assert_eq!(look.theme, "standard");
    assert_eq!((look.accent, look.font, look.corners), (None, None, None));
    assert!(!look.has_background);
    assert!(!server.auth.has_previous_look().await.unwrap());
    assert_eq!(server.auth.packages().await.unwrap(), vec![]);
}

fn address() -> std::net::IpAddr {
    "192.168.1.20".parse().unwrap()
}

fn choice(theme: &str) -> bottleship::auth::LookChoice {
    bottleship::auth::LookChoice {
        theme: theme.to_string(),
        accent: None,
        font: None,
        corners: None,
        colour_set: None,
        icons: None,
        board: None,
    }
}

#[tokio::test]
async fn apply_is_live_at_once_and_undo_puts_the_last_look_back_once() {
    use bottleship::auth::BackgroundChange;
    let server = Server::new().await;
    let admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    let auth = &server.auth;

    let mut wanted = choice("midnight");
    wanted.accent = Some("#8ec5ff".to_string());
    wanted.corners = Some("round".to_string());
    auth.apply_look(
        &sam,
        wanted,
        BackgroundChange::Set {
            kind: "image/png",
            bytes: PNG.to_vec(),
        },
        address(),
        now(),
    )
    .await
    .unwrap();
    // Live at once, picture and all.
    let live = auth.look().await.unwrap();
    assert_eq!(live.theme, "midnight");
    assert_eq!(live.accent.as_deref(), Some("#8ec5ff"));
    assert!(live.has_background);
    assert_eq!(auth.background().await.unwrap().unwrap().data, PNG);

    // A second Apply keeps the picture unless told otherwise.
    auth.apply_look(
        &sam,
        choice("paper"),
        BackgroundChange::Keep,
        address(),
        now(),
    )
    .await
    .unwrap();
    let live = auth.look().await.unwrap();
    assert_eq!(live.theme, "paper");
    assert!(live.has_background);
    assert!(auth.has_previous_look().await.unwrap());

    // Undo puts back the look from before the last Apply, once.
    assert!(auth.undo_look(&sam, address(), now()).await.unwrap());
    let live = auth.look().await.unwrap();
    assert_eq!(live.theme, "midnight");
    assert_eq!(live.accent.as_deref(), Some("#8ec5ff"));
    assert_eq!(live.corners.as_deref(), Some("round"));
    assert!(live.has_background);
    assert!(!auth.has_previous_look().await.unwrap());
    assert!(!auth.undo_look(&sam, address(), now()).await.unwrap());

    // Removing the picture, then undoing, brings the picture back.
    let before = auth.look().await.unwrap().version;
    auth.apply_look(
        &sam,
        choice("paper"),
        BackgroundChange::Remove,
        address(),
        now(),
    )
    .await
    .unwrap();
    assert!(!auth.look().await.unwrap().has_background);
    assert!(auth.undo_look(&sam, address(), now()).await.unwrap());
    let live = auth.look().await.unwrap();
    assert!(live.has_background);
    // Every change moves the version on, so browsers fetch the new look.
    assert!(live.version > before);
}

#[tokio::test]
async fn the_store_refuses_a_colour_that_is_not_exactly_six_hex_digits() {
    use bottleship::auth::BackgroundChange;
    let server = Server::new().await;
    let admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    for bad in ["red", "#fff", "#123456;}", "#ABCDEF", "url(x)"] {
        let mut wanted = choice("standard");
        wanted.accent = Some(bad.to_string());
        assert!(
            server
                .auth
                .apply_look(&sam, wanted, BackgroundChange::Keep, address(), now())
                .await
                .is_err(),
            "{bad}"
        );
    }
    assert_eq!(server.auth.look().await.unwrap().theme, "standard");
    assert!(!server.auth.has_previous_look().await.unwrap());
}

/// A plugin (key `plugin_key`) bringing the Lagoon theme with its own font
/// and background picture.
fn lagoon_plugin(plugin_key: &str) -> bottleship::plugins::Plugin {
    let theme = lagoon_json(|value| value["font"] = "own".into());
    let json = format!(
        r#"{{"format": 1, "interface": 1, "key": "{plugin_key}", "name": "Lagoon pack", "version": "1.0.0"}}"#
    );
    bottleship::plugins::read(&zip(&[
        ("plugin.json", json.as_bytes()),
        ("themes/lagoon/theme.json", &theme),
        ("themes/lagoon/font.woff2", b"wOF2...."),
        ("themes/lagoon/background.png", PNG),
    ]))
    .unwrap()
}

#[tokio::test]
async fn plugins_bring_themes_and_switching_off_or_removing_one_falls_back_to_standard() {
    use bottleship::auth::{BackgroundChange, InstallRefused, Installed};
    let server = Server::new().await;
    let admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    let auth = &server.auth;

    let installed = auth
        .install_plugin(&sam, lagoon_plugin("lagoon-pack"), false, address(), now())
        .await
        .unwrap();
    assert_eq!(installed, Ok(Installed::New));
    // The same plugin again replaces it.
    let again = auth
        .install_plugin(&sam, lagoon_plugin("lagoon-pack"), false, address(), now())
        .await
        .unwrap();
    assert_eq!(again, Ok(Installed::Replaced));
    // Another plugin can't bring a theme that is already there.
    let other = auth
        .install_plugin(&sam, lagoon_plugin("copycat"), false, address(), now())
        .await
        .unwrap();
    assert_eq!(other, Err(InstallRefused::ThemeKeyTaken("lagoon".into())));
    let listed = auth.packages().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].has_font && listed[0].has_background && !listed[0].has_preview);
    let plugins = auth.plugins().await.unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(
        plugins[0].themes,
        [("lagoon".to_string(), "Lagoon".to_string())]
    );

    // Use it: its own font and picture are served for the live look.
    let mut wanted = choice("lagoon");
    wanted.font = Some("own".to_string());
    auth.apply_look(
        &sam,
        wanted.clone(),
        BackgroundChange::Keep,
        address(),
        now(),
    )
    .await
    .unwrap();
    assert!(auth.look().await.unwrap().has_background);
    assert_eq!(auth.own_font().await.unwrap().unwrap(), b"wOF2....");
    assert_eq!(auth.background().await.unwrap().unwrap().data, PNG);

    // Switched off: no longer offered, and the site goes back to Default.
    let before = auth.look().await.unwrap().version;
    assert!(
        auth.set_plugin_enabled(&sam, "lagoon-pack", false, address(), now())
            .await
            .unwrap()
    );
    let live = auth.look().await.unwrap();
    assert_eq!(
        (live.theme.as_str(), live.font.as_deref()),
        ("standard", None)
    );
    assert!(live.version > before);
    assert!(auth.packages().await.unwrap().is_empty());
    // On again: offered again (the owner picks it again).
    auth.set_plugin_enabled(&sam, "lagoon-pack", true, address(), now())
        .await
        .unwrap();
    assert_eq!(auth.packages().await.unwrap().len(), 1);
    auth.apply_look(&sam, wanted, BackgroundChange::Keep, address(), now())
        .await
        .unwrap();

    // Removed: back to Default, and everything it brought is gone.
    assert!(
        auth.remove_plugin(&sam, "lagoon-pack", address(), now())
            .await
            .unwrap()
    );
    let live = auth.look().await.unwrap();
    assert_eq!(live.theme, "standard");
    assert_eq!(live.font, None);
    assert!(!live.has_background);
    assert!(auth.packages().await.unwrap().is_empty());
    assert!(auth.plugins().await.unwrap().is_empty());
    assert!(
        !auth
            .remove_plugin(&sam, "lagoon-pack", address(), now())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn the_server_shell_reset_clears_the_look_the_undo_and_the_css_but_not_packages() {
    use bottleship::auth::BackgroundChange;
    let server = Server::new().await;
    let admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    let added = server
        .auth
        .install_plugin(&sam, lagoon_plugin("lagoon-pack"), false, address(), now())
        .await
        .unwrap();
    assert!(added.is_ok());
    let mut wanted = choice("midnight");
    wanted.accent = Some("#8ec5ff".to_string());
    server
        .auth
        .apply_look(&sam, wanted, BackgroundChange::Keep, address(), now())
        .await
        .unwrap();
    server
        .auth
        .apply_look(
            &sam,
            choice("paper"),
            BackgroundChange::Keep,
            address(),
            now(),
        )
        .await
        .unwrap();
    assert!(server.auth.has_previous_look().await.unwrap());
    server
        .auth
        .set_custom_css(&sam, Some("a{}".to_string()), address(), now())
        .await
        .unwrap();

    #[expect(clippy::disallowed_methods, reason = "this is the bottleship command")]
    server
        .auth
        .reset_look_from_server_shell(now())
        .await
        .unwrap();

    let live = server.auth.look().await.unwrap();
    assert_eq!(live.theme, "standard");
    assert_eq!(live.accent, None);
    assert_eq!(live.custom_css_version, None);
    assert!(!server.auth.has_previous_look().await.unwrap());
    assert_eq!(server.auth.packages().await.unwrap().len(), 1);
}

#[tokio::test]
async fn personal_switches_are_per_account_and_in_the_data_download() {
    use bottleship::auth::PersonalLook;
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let _robin = server.member(&mut admin, "Robin").await;
    let sam = server.sam(&admin).await.account_id();
    let robin = server
        .auth
        .session_for_token(
            server
                .signed_in("Robin", ROBIN_PASSWORD)
                .await
                .cookies
                .get(BOTTLESHIP)
                .unwrap()
                .strip_prefix("bottleship_session=")
                .unwrap()
                .split(';')
                .next()
                .unwrap(),
            now(),
        )
        .await
        .unwrap()
        .unwrap();
    let robin_id = robin.account_id();
    assert_eq!(
        server.auth.personal_look(robin_id).await.unwrap(),
        PersonalLook::default()
    );
    let bottleship::auth::Session::Member(robin_session) = robin else {
        panic!("a member");
    };
    server
        .auth
        .set_personal_look(
            &robin_session,
            PersonalLook {
                high_contrast: true,
                larger_text: false,
                less_motion: true,
            },
        )
        .await
        .unwrap();
    assert!(
        server
            .auth
            .personal_look(robin_id)
            .await
            .unwrap()
            .high_contrast
    );
    // Sam is not affected.
    assert_eq!(
        server.auth.personal_look(sam).await.unwrap(),
        PersonalLook::default()
    );
    let data = server
        .auth
        .export_own_data(&robin_session, address(), now())
        .await
        .unwrap()
        .unwrap();
    let data: serde_json::Value = serde_json::from_str(&data).unwrap();
    let mine = &data["account"]["how_bottleship_looks_for_me"];
    assert_eq!(mine["high_contrast"], true);
    assert_eq!(mine["larger_text"], false);
    assert_eq!(mine["less_motion"], true);
}

// ----- the stylesheet ---------------------------------------------------------

#[tokio::test]
async fn the_stylesheet_carries_the_look_and_the_page_allows_bundled_fonts() {
    let server = Server::new().await;
    let mut stranger = Browser::default();
    let page = server.get(&mut stranger, "/login").await;
    assert!(page.body.contains("/static/theme.css?v=1"), "{}", page.body);
    let csp = page.header("content-security-policy");
    assert!(csp.contains("font-src 'self'"), "{csp}");
    assert!(!csp.contains("unsafe"), "{csp}");

    let sheet = server.get(&mut stranger, "/static/theme.css?v=1").await;
    assert_eq!(sheet.header("content-type"), "text/css; charset=utf-8");
    for needed in [
        "--font-body:",
        "--corner-radius: 0.875rem;",
        "--corner-pill: 999px;",
        "--text:",
        "html.a11y-contrast",
    ] {
        assert!(sheet.body.contains(needed), "{needed}");
    }
    // The page's own stylesheet uses them, with the old values as fallbacks.
    let site = server.get(&mut stranger, "/static/bottleship.css").await;
    assert!(site.body.contains("var(--font-body"));
    assert!(site.body.contains("var(--radius, 0)"));
    // The layout's corner sizes follow the theme's corners.
    assert!(
        site.body
            .contains("--radius: var(--corner-radius, 0.875rem);")
    );
}

/// Rainbow Vomit's unicorn (#478) is a WebP frame sheet: served as one, with
/// the same no-script policy as the SVG pictures; other kinds aren't served.
#[tokio::test]
async fn the_unicorn_sheet_is_served_as_a_webp_image() {
    let server = Server::new().await;
    let mut stranger = Browser::default();
    let sheet = server
        .get(&mut stranger, "/static/scenes/glitter-3-unicorn.webp")
        .await;
    assert_eq!(sheet.status, StatusCode::OK);
    assert_eq!(sheet.header("content-type"), "image/webp");
    assert_eq!(sheet.header("x-content-type-options"), "nosniff");
    assert!(sheet.header("content-security-policy").contains("sandbox"));
    assert!(sheet.bytes.starts_with(b"RIFF"));
    let other = server
        .get(&mut stranger, "/static/scenes/glitter-3-unicorn.png")
        .await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);
}

/// Scene pictures are redrawn under the same name (Gothic's bats, 2026-11-26; now the colony pictures),
/// so a browser asks again each time: a tag says whether it changed, and a
/// year's "immutable" no longer keeps an old picture on screen.
#[tokio::test]
async fn scene_pictures_are_checked_again_by_their_tag() {
    let server = Server::new().await;
    let mut stranger = Browser::default();
    let path = "/static/scenes/gothic-3-colony-a.svg";
    let first = server.get(&mut stranger, path).await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.header("cache-control"), "no-cache");
    let tag = first.header("etag").to_string();
    assert!(tag.starts_with('"') && tag.len() > 10, "{tag}");
    let host = server.home_or_online();
    let held = server
        .send(
            &mut stranger,
            Method::GET,
            host,
            path,
            &[("if-none-match", tag.as_str())],
            Vec::new(),
        )
        .await;
    assert_eq!(held.status, StatusCode::NOT_MODIFIED);
    assert!(held.bytes.is_empty());
    // A proxy that compresses it may hand back a weak tag: still "held".
    let weak = ["W/", tag.as_str()].concat();
    let held = server
        .send(
            &mut stranger,
            Method::GET,
            host,
            path,
            &[("if-none-match", weak.as_str())],
            Vec::new(),
        )
        .await;
    assert_eq!(held.status, StatusCode::NOT_MODIFIED);
    let old = server
        .send(
            &mut stranger,
            Method::GET,
            host,
            path,
            &[("if-none-match", "\"an-old-picture\"")],
            Vec::new(),
        )
        .await;
    assert_eq!(old.status, StatusCode::OK);
    assert!(!old.bytes.is_empty());
}

#[tokio::test]
async fn bundled_fonts_are_served_to_anyone_and_nothing_else_is() {
    let server = Server::new().await;
    let mut stranger = Browser::default();
    for file in [
        "atkinson-regular",
        "literata-bold",
        "nunito-regular",
        "opendyslexic-regular",
        "opendyslexic-bold",
    ] {
        let font = server
            .get(&mut stranger, &format!("/static/fonts/{file}.woff2"))
            .await;
        assert_eq!(font.status, StatusCode::OK, "{file}");
        assert_eq!(font.header("content-type"), "font/woff2");
        assert!(font.header("cache-control").contains("immutable"));
        assert!(font.bytes.starts_with(b"wOF2"));
    }
    for bad in ["nope.woff2", "..%2FCargo.toml", "nunito.woff2", "own.woff2"] {
        let answer = server
            .get(&mut stranger, &format!("/static/fonts/{bad}"))
            .await;
        assert_ne!(answer.status, StatusCode::OK, "{bad}");
        assert!(!answer.bytes.starts_with(b"wOF2"), "{bad}");
    }
}

// ----- the Look page (task 6) -----------------------------------------------

impl Server {
    /// Sends the Look page's form (Apply); the answer is the redirect after
    /// the look went live, or the page again with its problems.
    async fn look_form(
        &self,
        admin: &mut Browser,
        theme: &str,
        accent: &str,
        font: &str,
        corners: &str,
    ) -> Answer {
        self.upload(
            admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", theme),
                Part::Text("accent", accent),
                Part::Text("font", font),
                Part::Text("corners", corners),
            ],
        )
        .await
    }
}

/// Every font the Look page offers can be saved, and the bundled ones reach
/// the stylesheet. Geist was offered but the database refused it until
/// migration 105; OpenDyslexic came with that change (2026-11-29).
#[tokio::test]
async fn every_font_on_offer_can_be_saved_and_reaches_the_stylesheet() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin/look").await;
    assert!(page.body.contains("OpenDyslexic"), "{}", page.body);
    for font in [
        "system",
        "atkinson",
        "literata",
        "nunito",
        "geist",
        "opendyslexic",
    ] {
        assert!(page.body.contains(&format!("value=\"{font}\"")), "{font}");
        let applied = server
            .look_form(&mut admin, "standard", "", font, "theme")
            .await;
        assert_eq!(
            applied.location(),
            "/admin/look?notice=applied",
            "{font}: {}",
            applied.body
        );
        let live = server.auth.look().await.unwrap();
        assert_eq!(live.font.as_deref(), Some(font));
        let account = server.get(&mut admin, "/account").await;
        let link = account
            .body
            .split("/static/theme.css?v=")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .to_string();
        let sheet = server
            .get(&mut admin, &format!("/static/theme.css?v={link}"))
            .await;
        if font != "system" {
            assert!(
                sheet
                    .body
                    .contains(&format!("/static/fonts/{font}-regular.woff2")),
                "{font}"
            );
            assert!(
                sheet
                    .body
                    .contains(&format!("/static/fonts/{font}-bold.woff2")),
                "{font}"
            );
        }
    }
}

#[tokio::test]
async fn the_look_page_applies_at_once_and_undo_puts_the_old_look_back() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();

    let page = server.get(&mut admin, "/admin/look").await;
    assert_eq!(page.status, StatusCode::OK);
    for name in ["Default", "Paper", "Midnight"] {
        assert!(page.body.contains(name), "{name}");
    }
    assert!(page.body.contains("action=\"/admin/look/apply\""));
    // Nothing to go back to yet.
    assert!(!page.body.contains("action=\"/admin/look/undo\""));

    // Apply: live at once for everyone, with no password prompt even an
    // hour after signing in (2026-11-20).
    an_hour_later(&server).await;
    let applied = server
        .look_form(&mut admin, "paper", "#7a3a00", "literata", "small")
        .await;
    assert_eq!(
        applied.location(),
        "/admin/look?notice=applied",
        "{}",
        applied.body
    );
    let live = server.auth.look().await.unwrap();
    assert_eq!(
        (live.theme.as_str(), live.font.as_deref(), live.version),
        ("paper", Some("literata"), 2)
    );
    let sheet = server.get(&mut visitor, "/static/theme.css?v=2").await;
    assert!(sheet.body.contains("--background: #f8f4ec;"));
    assert!(sheet.body.contains("literata"));
    assert!(sheet.body.contains("--corner-radius: 0.375rem;"));
    assert!(
        server
            .get(&mut visitor, "/login")
            .await
            .body
            .contains("/static/theme.css?v=2")
    );

    // The Look page now offers Undo, which goes back once.
    let page = server.get(&mut admin, "/admin/look?notice=applied").await;
    assert!(
        page.body.contains("action=\"/admin/look/undo\""),
        "{}",
        page.body
    );
    let undone = server.post(&mut admin, "/admin/look/undo", "").await;
    assert_eq!(undone.location(), "/admin/look?notice=undone");
    let live = server.auth.look().await.unwrap();
    assert_eq!(
        (live.theme.as_str(), live.font.as_deref()),
        ("standard", None)
    );
    assert!(
        server
            .get(&mut visitor, "/login")
            .await
            .body
            .contains("/static/theme.css?v=3")
    );
    let again = server.post(&mut admin, "/admin/look/undo", "").await;
    assert_eq!(again.location(), "/admin/look?notice=nothing");
    assert!(
        !server
            .get(&mut admin, "/admin/look")
            .await
            .body
            .contains("action=\"/admin/look/undo\"")
    );

    // The preview's old addresses lead to the Look page.
    for path in ["/admin/look/preview", "/admin/look/draft"] {
        assert_eq!(
            server.get(&mut admin, path).await.location(),
            "/admin/look",
            "{path}"
        );
    }
}

#[tokio::test]
async fn the_look_form_refuses_what_is_not_on_offer_and_suggests_a_readable_accent() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for (theme, accent, font, corners) in [
        ("neon", "", "theme", "theme"),
        ("standard", "red", "theme", "theme"),
        ("standard", "#123456;}", "theme", "theme"),
        ("standard", "", "comic-sans", "theme"),
        ("standard", "", "own", "theme"),
        ("standard", "", "theme", "blobby"),
    ] {
        let sent = server
            .look_form(&mut admin, theme, accent, font, corners)
            .await;
        assert_eq!(
            sent.status,
            StatusCode::OK,
            "{theme} {accent} {font} {corners}"
        );
        assert!(
            sent.body.contains("Error:"),
            "{theme} {accent} {font} {corners}"
        );
    }
    // Too faint on Midnight's near-black (one-sided, so it must read
    // there): refused, with a colour that works. (Default takes it now: it
    // reads on its light grey side, #478.)
    let faint = server
        .look_form(&mut admin, "midnight", "#102030", "theme", "theme")
        .await;
    assert_eq!(faint.status, StatusCode::OK);
    assert!(faint.body.contains("<code>#"), "{}", faint.body);
    // Nothing went live and there is nothing to undo.
    let live = server.auth.look().await.unwrap();
    assert_eq!((live.theme.as_str(), live.version), ("standard", 1));
    assert!(!server.auth.has_previous_look().await.unwrap());
}

#[tokio::test]
async fn defaults_icons_can_be_on_many_colours_or_one() {
    // 2026-11-29: many colours is Default's own; one colour is a choice.
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let sheet = server.get(&mut admin, "/static/theme.css?v=1").await;
    assert!(sheet.body.contains("svg.icon:has(use[href$=\"#house\"])"));
    assert!(
        !sheet
            .body
            .contains(":root:not(.a11y-contrast) .letter-icon")
    );
    let page = server.get(&mut admin, "/admin/look").await;
    assert!(
        page.body.contains("name=\"icons\" value=\"many\" checked"),
        "{}",
        page.body
    );
    let one = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", "standard"),
                Part::Text("accent", ""),
                Part::Text("font", "theme"),
                Part::Text("corners", "theme"),
                Part::Text("icons", "one"),
            ],
        )
        .await;
    assert_eq!(one.status, StatusCode::SEE_OTHER, "{}", one.body);
    let live = server.auth.look().await.unwrap();
    assert_eq!(live.icons.as_deref(), Some("one"));
    let sheet = server.get(&mut admin, "/static/theme.css?v=2").await;
    assert!(
        sheet
            .body
            .contains(":root:not(.a11y-contrast) .letter-icon")
    );
    // Undo puts many colours back.
    server.post(&mut admin, "/admin/look/undo", "").await;
    assert_eq!(server.auth.look().await.unwrap().icons, None);
    // Anything else is refused.
    let odd = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", "standard"),
                Part::Text("accent", ""),
                Part::Text("font", "theme"),
                Part::Text("corners", "theme"),
                Part::Text("icons", "rainbow"),
            ],
        )
        .await;
    assert_eq!(odd.status, StatusCode::OK);
    assert_eq!(server.auth.look().await.unwrap().icons, None);
}

#[tokio::test]
async fn members_and_visitors_never_reach_the_look_routes() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;
    for path in ["/admin/look", "/admin/look/preview", "/admin/look/draft"] {
        assert_eq!(
            server.get(&mut robin, path).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    for path in ["/admin/look/undo"] {
        assert_eq!(
            server.post(&mut robin, path, "").await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    let sent = server
        .look_form(&mut robin, "midnight", "", "theme", "theme")
        .await;
    assert_eq!(sent.status, StatusCode::FORBIDDEN);
    assert_eq!(server.auth.look().await.unwrap().theme, "standard");
}

// ----- the background picture (task 7) --------------------------------------

#[tokio::test]
async fn a_background_picture_is_applied_and_shown_on_the_sign_in_screen() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    let with_picture = |name: &'static str, bytes: &'static [u8]| {
        vec![
            Part::Text("theme", "standard"),
            Part::Text("accent", ""),
            Part::Text("font", "theme"),
            Part::Text("corners", "theme"),
            Part::File("background", name, bytes),
        ]
    };

    // Not a picture Bottleship shows: refused, nothing saved.
    for (name, bytes) in [
        (
            "evil.svg",
            &b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>"[..],
        ),
        ("moving.gif", &b"GIF89a\x01\0\x01\0"[..]),
        ("notes.png", &b"just words"[..]),
    ] {
        let sent = server
            .upload(&mut admin, "/admin/look/apply", &with_picture(name, bytes))
            .await;
        assert_eq!(sent.status, StatusCode::OK, "{name}");
        assert!(sent.body.contains("PNG, JPEG or WebP"), "{name}");
    }
    assert!(!server.auth.look().await.unwrap().has_background);

    let sent = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &with_picture("sea.png", PNG),
        )
        .await;
    assert_eq!(
        sent.location(),
        "/admin/look?notice=applied",
        "{}",
        sent.body
    );
    let live = server.get(&mut visitor, "/site-background?v=2").await;
    assert_eq!(live.status, StatusCode::OK);
    assert_eq!(live.header("content-type"), "image/png");
    assert_eq!(live.header("x-content-type-options"), "nosniff");
    assert_eq!(live.bytes, PNG);
    let sign_in = server.get(&mut visitor, "/login").await;
    assert!(
        sign_in.body.contains("<body class=\"public"),
        "{}",
        sign_in.body
    );
    let sheet = server.get(&mut visitor, "/static/theme.css?v=2").await;
    assert!(sheet.body.contains("/site-background?v=2"));

    // A later Apply keeps the picture; one that takes it away removes it.
    let kept = server
        .look_form(&mut admin, "paper", "", "theme", "theme")
        .await;
    assert_eq!(kept.location(), "/admin/look?notice=applied");
    assert!(server.auth.look().await.unwrap().has_background);
    let removed = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", "paper"),
                Part::Text("accent", ""),
                Part::Text("font", "theme"),
                Part::Text("corners", "theme"),
                Part::Text("remove_background", "1"),
            ],
        )
        .await;
    assert_eq!(removed.location(), "/admin/look?notice=applied");
    assert!(!server.auth.look().await.unwrap().has_background);
    // Undo brings the picture back.
    let undone = server.post(&mut admin, "/admin/look/undo", "").await;
    assert_eq!(undone.location(), "/admin/look?notice=undone");
    assert!(server.auth.look().await.unwrap().has_background);
}

#[tokio::test]
async fn the_look_page_loads_its_live_accent_help() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin/look").await;
    assert!(page.body.contains("<script src=\"/static/look.js\" defer>"));
    assert!(
        // Default's grey light side, then its dark side (#478; darker grey 12-14).
        page.body
            .contains("data-grounds=\"#9aa0ac,#a7adb8;#0b0c14,#13151f\""),
        "{}",
        page.body
    );
    let script = server.get(&mut Browser::default(), "/static/look.js").await;
    assert_eq!(script.status, StatusCode::OK);
    assert!(script.header("content-type").starts_with("text/javascript"));
    assert!(script.body.contains("0.2126"));
}

// ----- plugins (step 27), which bring themes -------------------------------

fn lagoon_json(change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../themes/paper/theme.json")).unwrap();
    value["key"] = "lagoon".into();
    value["name"] = "Lagoon".into();
    value["description"] = "Blue and teal.".into();
    change(&mut value);
    serde_json::to_vec(&value).unwrap()
}

impl Server {
    /// Sam, signed in, with two-factor set up on this browser's session:
    /// the Plugins page needs it.
    async fn sam_with_two_factor(&self) -> Browser {
        use bottleship::auth::{SetUpConfirm, SetUpStart};
        let mut browser = self.signed_in("Sam", PASSWORD).await;
        let sam = self.sam(&browser).await;
        let SetUpStart::Started(details) = self
            .auth
            .start_second_step(&sam.as_member(), now())
            .await
            .unwrap()
        else {
            panic!("expected set-up to start");
        };
        let token = browser
            .cookies
            .get(BOTTLESHIP)
            .unwrap()
            .split("; ")
            .find_map(|pair| pair.strip_prefix("bottleship_session="))
            .unwrap()
            .to_string();
        let code = details.secret.code_at(now()).unwrap();
        let SetUpConfirm::Done { result, .. } = self
            .auth
            .confirm_second_step(&token, &code, address(), now())
            .await
            .unwrap()
        else {
            panic!("expected set-up to finish");
        };
        if let Some(jar) = browser.cookies.get_mut(BOTTLESHIP) {
            *jar = jar.replace(
                &format!("bottleship_session={token}"),
                &format!("bottleship_session={}", result.token),
            );
        }
        browser
    }

    /// Uploads a plugin; on the "wants to" page, gives the code its
    /// Install form carries.
    async fn check_plugin(&self, admin: &mut Browser, plugin: &[u8]) -> (Answer, Option<String>) {
        let parts = vec![Part::File("plugin", "plugin.zip", plugin)];
        let answer = self.upload(admin, "/admin/plugins", &parts).await;
        let code = answer
            .body
            .split("name=\"code\" value=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .map(str::to_string);
        (answer, code)
    }
}

fn club_plugin() -> Vec<u8> {
    zip(&[
        (
            "plugin.json",
            br#"{"format": 1, "interface": 1, "key": "club", "name": "Club pages", "version": "1.0.0", "author": "Sam"}"#,
        ),
        ("themes/lagoon/theme.json", &lagoon_json(|_| {})),
        ("themes/lagoon/preview.png", PNG),
        (
            "templates/events.json",
            br#"{"name": "Events", "description": "What's on.", "body": "Coming up\n\n![The hall](hall.png)"}"#,
        ),
        ("pictures/hall.png", PNG),
        ("style.css", b".bs-plugin-club { outline: 1px solid; }"),
    ])
}

#[tokio::test]
async fn a_plugin_is_checked_shown_then_installed_after_confirm_its_you() {
    let server = Server::new().await;
    let mut admin = server.sam_with_two_factor().await;

    // Some time after signing in, adding asks to confirm first.
    an_hour_later(&server).await;
    let page = server.get(&mut admin, "/admin/plugins").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body.contains("action=\"/admin/plugins/confirm\""),
        "{}",
        page.body
    );
    let (refused, _) = server.check_plugin(&mut admin, &club_plugin()).await;
    assert_eq!(refused.location(), "/admin/plugins#add");
    let confirmed = server
        .post(
            &mut admin,
            "/admin/plugins/confirm",
            &format!("confirm_it_is_you={}", PASSWORD.replace(' ', "+")),
        )
        .await;
    assert_eq!(confirmed.location(), "/admin/plugins#add");

    // The "wants to" page lists what the files bring; nothing is stored yet.
    let (wants, code) = server.check_plugin(&mut admin, &club_plugin()).await;
    assert_eq!(wants.status, StatusCode::OK, "{}", wants.body);
    for words in [
        "This plugin wants to",
        "Add a theme:",
        "Lagoon",
        "Add a page template:",
        "Events",
        "Keep a picture",
        "Add its own CSS (1 KB) to every page",
    ] {
        assert!(wants.body.contains(words), "{words}: {}", wants.body);
    }
    assert!(server.auth.plugins().await.unwrap().is_empty());
    let code = code.unwrap();

    // Install: the plugin, its theme on the Look page, its CSS in the site's sheet.
    let installed = server
        .post(
            &mut admin,
            "/admin/plugins/install",
            &format!("code={code}"),
        )
        .await;
    assert_eq!(
        installed.location(),
        "/admin/plugins?notice=installed",
        "{}",
        installed.body
    );
    let page = server.get(&mut admin, "/admin/plugins").await;
    assert!(page.body.contains("Club pages"));
    assert!(page.body.contains("Lagoon"));
    let look = server.get(&mut admin, "/admin/look").await;
    assert!(look.body.contains("id=\"theme-lagoon\""));
    // Its CSS is a stylesheet of its own, linked on every page.
    let home = server.get(&mut admin, "/home").await;
    assert!(
        home.body.contains("/static/plugins/club.css?v="),
        "{}",
        home.body
    );
    let sheet = server.get(&mut admin, "/static/plugins/club.css").await;
    assert!(sheet.body.contains(".bs-plugin-club"), "{}", sheet.body);
    assert_eq!(sheet.header("content-type"), "text/css; charset=utf-8");
    // The code works once.
    let twice = server
        .post(
            &mut admin,
            "/admin/plugins/install",
            &format!("code={code}"),
        )
        .await;
    assert_eq!(twice.location(), "/admin/plugins?notice=expired");

    // Switched off: its theme and CSS stop; on again after confirming.
    let off = server
        .post(&mut admin, "/admin/plugins/off", "key=club")
        .await;
    assert_eq!(off.location(), "/admin/plugins?notice=off");
    let look = server.get(&mut admin, "/admin/look").await;
    assert!(!look.body.contains("id=\"theme-lagoon\""));
    assert!(server.auth.look().await.unwrap().plugin_css.is_empty());
    let sheet = server.get(&mut admin, "/static/plugins/club.css").await;
    assert_eq!(sheet.status, StatusCode::NOT_FOUND);
    let on = server
        .post(&mut admin, "/admin/plugins/on", "key=club")
        .await;
    assert_eq!(on.location(), "/admin/plugins?notice=on");

    // Removed.
    let removed = server
        .post(&mut admin, "/admin/plugins/remove", "key=club")
        .await;
    assert_eq!(removed.location(), "/admin/plugins?notice=removed");
    assert!(server.auth.plugins().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_theme_package_installs_as_a_plugin_and_refusals_say_why() {
    let server = Server::new().await;
    let mut admin = server.sam_with_two_factor().await;
    let package = zip(&[("theme.json", &lagoon_json(|_| {})), ("preview.png", PNG)]);
    let (wants, code) = server.check_plugin(&mut admin, &package).await;
    assert!(wants.body.contains("Add a theme:"), "{}", wants.body);
    server
        .post(
            &mut admin,
            "/admin/plugins/install",
            &format!("code={}", code.unwrap()),
        )
        .await;
    let plugins = server.auth.plugins().await.unwrap();
    assert_eq!(plugins[0].key, "lagoon");
    let preview = server
        .get(&mut admin, "/admin/look/package-preview?key=lagoon")
        .await;
    assert_eq!(preview.header("content-type"), "image/png");

    for (plugin, words) in [
        (b"not a zip".to_vec(), "not a .zip"),
        (
            zip(&[
                ("theme.json", &lagoon_json(|_| {})),
                ("app.js", b"alert(1)"),
            ]),
            "such as a script",
        ),
        (
            zip(&[(
                "theme.json",
                &lagoon_json(|value| value["light"]["link"] = "#f0e6d8".into()),
            )]),
            "they need 4.5 to 1",
        ),
        (
            zip(&[(
                "theme.json",
                &lagoon_json(|value| value["key"] = "standard".into()),
            )]),
            "built-in theme",
        ),
        (
            zip(&[
                (
                    "plugin.json",
                    br#"{"format": 1, "interface": 9, "key": "x", "name": "X", "version": "1"}"#,
                ),
                ("style.css", b"a{}"),
            ]),
            "plugin interface 9",
        ),
    ] {
        let (sent, code) = server.check_plugin(&mut admin, &plugin).await;
        assert_eq!(sent.status, StatusCode::OK, "{words}");
        assert!(sent.body.contains(words), "{words}: {}", sent.body);
        assert_eq!(code, None, "{words}");
    }
}

#[tokio::test]
async fn an_empty_list_says_where_to_start() {
    // DESIGN.md, Components: an empty state says what is missing and how to
    // add the first one, in one box (design review 2026-11-23, #201).
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    for (path, how) in [
        (
            "/admin/redirects",
            r##"under <a href="#redirect-add">Add a redirect</a>."##,
        ),
        (
            "/admin/collections",
            r##"under <a href="#table-new">Add a table</a>."##,
        ),
        ("/admin/messages", "when someone sends a contact form"),
    ] {
        let page = server.get(&mut sam, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(
            page.body.contains("class=\"empty-state\""),
            "{path}: {}",
            page.body
        );
        assert!(page.body.contains(how), "{path}: {}", page.body);
    }
}

#[tokio::test]
async fn plugins_need_an_admin_with_two_factor_and_a_code_is_only_its_admins() {
    let server = Server::new().await;
    // An admin with only a password.
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut sam, "/admin/plugins").await;
    assert_ne!(page.status, StatusCode::OK);
    // The refusal keeps the page's own name and gives its own reason, with
    // the way to set up two-factor (design review 2026-11-23, #201).
    assert!(page.body.contains("<h1>Plugins</h1>"), "{}", page.body);
    assert!(
        page.body.contains("some run their own code"),
        "{}",
        page.body
    );
    assert!(page.body.contains("Set up two-factor"), "{}", page.body);
    // Another two-step page keeps the general words.
    let page = server.get(&mut sam, "/admin/machinesX").await;
    assert!(
        !page.body.contains("restart their services"),
        "{}",
        page.body
    );
    // Looking at Machines needs an admin only (2026-11-28); its logs
    // and every change still need the second step.
    let page = server.get(&mut sam, "/admin/machines").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    for (path, title, reason) in [
        (
            "/admin/machines/logs?machine=1",
            "<h1>Hosts</h1>",
            "restart their services",
        ),
        (
            "/admin/containers",
            "<h1>Containers</h1>",
            "what runs on each host",
        ),
    ] {
        let page = server.get(&mut sam, path).await;
        assert_eq!(page.status, StatusCode::FORBIDDEN, "{path}");
        assert!(page.body.contains(title), "{path}: {}", page.body);
        assert!(page.body.contains(reason), "{path}: {}", page.body);
    }
    let (sent, code) = server.check_plugin(&mut sam, &club_plugin()).await;
    assert_ne!(sent.status, StatusCode::OK);
    assert_eq!(code, None);
    assert!(server.auth.plugins().await.unwrap().is_empty());

    // Members never reach any of it.
    let mut robin = server.member(&mut sam, "robin").await;
    for path in [
        "/admin/plugins/install",
        "/admin/plugins/remove",
        "/admin/plugins/off",
    ] {
        let sent = server.post(&mut robin, path, "key=club&code=x").await;
        assert_eq!(sent.status, StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn a_plugin_template_makes_a_page_that_stays_the_owners() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    let plugin = bottleship::plugins::read(&club_plugin()).unwrap();
    server
        .auth
        .install_plugin(&sam, plugin, false, address(), now())
        .await
        .unwrap()
        .unwrap();

    let form = server.get(&mut admin, "/admin/pages").await;
    assert!(
        form.body.contains("value=\"plugin:club/events\""),
        "{}",
        form.body
    );
    let made = server
        .post(
            &mut admin,
            "/admin/pages",
            "template=plugin%3Aclub%2Fevents&title=",
        )
        .await;
    assert!(
        made.location().starts_with("/admin/page?id="),
        "{}",
        made.body
    );
    let id: i64 = made.location()["/admin/page?id=".len()..]
        .split('&')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let page = bottleship::content::PageId::new(id);
    let pages = bottleship::content::Pages::new(server.db.clone());
    let made = pages.get(&sam, page).await.unwrap().unwrap();
    assert_eq!(made.title, "Events");
    assert!(made.body.contains("![The hall](hall.png)"));
    assert_eq!(pages.picture_names(page).await.unwrap(), ["hall.png"]);

    // Removing the plugin leaves the page and its picture.
    server
        .auth
        .remove_plugin(&sam, "club", address(), now())
        .await
        .unwrap();
    assert!(pages.get(&sam, page).await.unwrap().is_some());
    assert_eq!(pages.picture_names(page).await.unwrap(), ["hall.png"]);
    let form = server.get(&mut admin, "/admin/pages").await;
    assert!(!form.body.contains("plugin:club/events"));
}

#[tokio::test]
async fn the_way_out_switches_plugins_off_from_the_server_or_one_browser() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    let plugin = bottleship::plugins::read(&club_plugin()).unwrap();
    server
        .auth
        .install_plugin(&sam, plugin, false, address(), now())
        .await
        .unwrap()
        .unwrap();
    // In one browser: /plugins-off, like /theme-off, leaves out the CSS.
    let home = server.get(&mut admin, "/home").await;
    assert!(
        home.body.contains("/static/plugins/club.css"),
        "{}",
        home.body
    );
    let off = server.get(&mut admin, "/plugins-off").await;
    assert!(off.header("set-cookie").contains("bottleship_plain_look"));
    let home = server.get(&mut admin, "/home").await;
    assert!(!home.body.contains("/static/plugins/club.css"));

    // From the server: every plugin off, logged without an account.
    #[expect(clippy::disallowed_methods, reason = "this is the bottleship command")]
    let switched = server
        .auth
        .plugins_off_from_server(None, now())
        .await
        .unwrap();
    assert_eq!(switched, 1);
    assert!(!server.auth.plugins().await.unwrap()[0].enabled);
    assert!(server.auth.look().await.unwrap().plugin_css.is_empty());
    #[expect(clippy::disallowed_methods, reason = "this is the bottleship command")]
    let again = server
        .auth
        .plugins_off_from_server(Some("club".into()), now())
        .await
        .unwrap();
    assert_eq!(again, 0);
    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Switched a plugin off"), "{}", log.body);
    assert!(log.body.contains("Installed a plugin"));
}

/// 2026-11-17 review: a plugin's CSS that ends in an open comment or block
/// can't swallow the admin's own CSS (each is a stylesheet of its own), and
/// an admin has one upload waiting at most.
#[tokio::test]
async fn a_broken_plugin_stylesheet_stays_in_its_own_file_and_uploads_dont_pile_up() {
    let server = Server::new().await;
    let mut admin = server.sam_with_two_factor().await;
    let sam = server.sam(&admin).await;
    let broken = zip(&[
        (
            "plugin.json",
            br#"{"format": 1, "interface": 1, "key": "broken", "name": "Broken", "version": "1"}"#,
        ),
        (
            "style.css",
            b"h1 { color: red } @media print { /* never closed",
        ),
    ]);
    let plugin = bottleship::plugins::read(&broken).unwrap();
    server
        .auth
        .install_plugin(&sam, plugin, false, address(), now())
        .await
        .unwrap()
        .unwrap();
    server
        .auth
        .set_custom_css(
            &sam,
            Some("main { outline: 1px solid; }".into()),
            address(),
            now(),
        )
        .await
        .unwrap();
    let version = server
        .auth
        .look()
        .await
        .unwrap()
        .custom_css_version
        .unwrap();
    let own = server
        .get(&mut admin, &format!("/static/custom.css?v={version}"))
        .await;
    assert_eq!(own.body, "main { outline: 1px solid; }");
    let page = server.get(&mut admin, "/home").await;
    let plugin_at = page.body.find("/static/plugins/broken.css").unwrap();
    let own_at = page.body.find("/static/custom.css").unwrap();
    assert!(plugin_at < own_at, "the admin's CSS comes last");

    // Checking again replaces the waiting upload.
    for _ in 0..3 {
        server.check_plugin(&mut admin, &club_plugin()).await;
    }
    let waiting: i64 = server
        .db
        .call(|db| db.query_row("SELECT COUNT(*) FROM plugin_uploads", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(waiting, 1);
}

// ----- personal switches on the account page (task 10) ----------------------

#[tokio::test]
async fn each_person_sets_their_own_switches_on_the_account_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;

    let page = server.get(&mut robin, "/account").await;
    assert!(page.body.contains("How Bottleship looks for me"));
    assert!(page.body.contains("action=\"/account/look\""));
    let saved = server
        .post(
            &mut robin,
            "/account/look",
            "look=high_contrast&look=less_motion",
        )
        .await;
    assert_eq!(saved.location(), "/account?notice=look_saved#look-heading");

    let robins = server.get(&mut robin, "/account").await;
    assert!(
        robins.body.contains("class=\"a11y-contrast a11y-calm\""),
        "{}",
        robins.body
    );
    assert!(
        robins
            .body
            .contains("value=\"high_contrast\" autocomplete=\"off\" checked")
    );
    // Nobody else is affected.
    let sams = server.get(&mut admin, "/account").await;
    assert!(!sams.body.contains("a11y-"), "{}", sams.body);
    let visitors = server.get(&mut Browser::default(), "/login").await;
    assert!(!visitors.body.contains("a11y-"));

    // Admins have them too; unticking everything turns them off.
    server
        .post(&mut admin, "/account/look", "look=larger_text")
        .await;
    assert!(
        server
            .get(&mut admin, "/account")
            .await
            .body
            .contains("class=\"a11y-large\"")
    );
    server.post(&mut robin, "/account/look", "").await;
    assert!(
        !server
            .get(&mut robin, "/account")
            .await
            .body
            .contains("a11y-")
    );

    // Only from Bottleship's own pages, and only when signed in.
    let mut stranger = Browser::default();
    let refused = server
        .post(&mut stranger, "/account/look", "look=high_contrast")
        .await;
    assert_ne!(refused.status, StatusCode::OK);
}

#[tokio::test]
async fn the_account_menu_switches_a_fun_theme_s_colours_and_keeps_the_other_switches() {
    use bottleship::auth::BackgroundChange;
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "robin").await;

    // An everyday theme has no colour sets, so the menu has none.
    let plain = server.get(&mut robin, "/account").await;
    assert!(!plain.body.contains("action=\"/account/colours\""));

    let sam = server.sam(&admin).await;
    server
        .auth
        .apply_look(
            &sam,
            choice("gothic"),
            BackgroundChange::Keep,
            address(),
            now(),
        )
        .await
        .unwrap();

    // Every Gothic set is in the menu on any page, the first one shown.
    let page = server.get(&mut robin, "/").await;
    assert!(
        page.body.contains("action=\"/account/colours\""),
        "{}",
        page.body
    );
    for key in ["nevermore", "blood-moon", "poison", "raven"] {
        assert!(page.body.contains(&format!("value=\"{key}\"")), "{key}");
    }
    assert!(page.body.contains("data-set=\"nevermore\""));
    assert!(page.body.contains("value=\"site\""));

    // Robin's high contrast stays on when a colour is picked.
    server
        .post(&mut robin, "/account/look", "look=high_contrast")
        .await;
    let picked = server
        .post(
            &mut robin,
            "/account/colours",
            "colour_set=raven&back=%2Faccount",
        )
        .await;
    assert_eq!(picked.location(), "/account");
    let after = server.get(&mut robin, "/account").await;
    assert!(after.body.contains("data-set=\"raven\""), "{}", after.body);
    assert!(after.body.contains("a11y-contrast"));
    assert!(
        after
            .body
            .contains("value=\"raven\" aria-label=\"Raven\" title=\"Raven\" aria-pressed=\"true\"")
    );

    // Only Robin sees it; the site's choice goes back.
    let sams = server.get(&mut admin, "/").await;
    assert!(sams.body.contains("data-set=\"nevermore\""));
    server
        .post(&mut robin, "/account/colours", "colour_set=site&back=%2F")
        .await;
    assert!(
        server
            .get(&mut robin, "/")
            .await
            .body
            .contains("data-set=\"nevermore\"")
    );

    // A set of another theme, a made-up one, or none at all is refused.
    for body in ["colour_set=ultraviolet", "colour_set=nope", "back=%2F"] {
        let refused = server.post(&mut robin, "/account/colours", body).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}");
    }
    // Signed out: never.
    let refused = server
        .post(
            &mut Browser::default(),
            "/account/colours",
            "colour_set=raven",
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
    assert_eq!(
        server
            .auth
            .personal_colour_set(sam.account_id())
            .await
            .unwrap(),
        None
    );
}

/// #442: every theme keeps its place whichever is in use, has its own Apply
/// (which sends the rest of the form with it) and a picture in its own
/// colours that doesn't change with the theme in use.
#[tokio::test]
async fn themes_keep_their_place_and_each_has_its_own_apply_and_picture() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    an_hour_later(&server).await;
    let order = |body: &str| -> Vec<String> {
        body.match_indices("class=\"theme-card")
            .map(|(at, _)| {
                let rest = &body[at..];
                let from = rest.find("data-theme=\"").unwrap() + 12;
                rest[from..from + rest[from..].find('"').unwrap()].to_string()
            })
            .collect()
    };
    let before = server.get(&mut admin, "/admin/look").await;
    let first = order(&before.body);
    assert!(first.len() > 10, "{first:?}");
    let paper_picture = {
        let at = before.body.find("id=\"theme-paper\"").unwrap();
        let rest = &before.body[at..];
        // Its screenshot (#469), up to the end of its pictures.
        rest[..rest.find("</div>").unwrap()].to_string()
    };
    // Paper's own Apply, with an accent typed elsewhere on the form.
    let applied = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", "standard"),
                Part::Text("apply_theme", "paper"),
                Part::Text("accent", "#1a4fbf"),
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
    let live = server.auth.look().await.unwrap();
    assert_eq!(live.theme, "paper");
    assert_eq!(live.accent.as_deref(), Some("#1a4fbf"));
    let after = server.get(&mut admin, "/admin/look").await;
    assert_eq!(order(&after.body), first, "Paper must not move");
    assert!(
        after.body.contains(&paper_picture),
        "Paper's picture changed"
    );
    assert!(
        after
            .body
            .contains("class=\"theme-card in-use\" id=\"theme-paper\"")
    );
    assert!(!after.body.contains("name=\"apply_theme\" value=\"paper\""));
    assert!(
        after
            .body
            .contains("name=\"apply_theme\" value=\"standard\"")
    );
    assert!(!after.body.contains("Use this theme"));
    // The bottom Apply keeps the theme in use.
    assert!(
        after
            .body
            .contains("id=\"look-theme\" type=\"hidden\" name=\"theme\" value=\"paper\"")
    );
}

/// Starship waits for 0.0.5 (2026-12-14): it is not on the Look page's
/// list, but a site already on it keeps it, sees it there and can save.
#[tokio::test]
async fn a_held_back_theme_is_off_the_list_but_a_site_on_it_keeps_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    an_hour_later(&server).await;
    let before = server.get(&mut admin, "/admin/look").await;
    assert!(before.body.contains("id=\"theme-paper\""));
    assert!(!before.body.contains("id=\"theme-starship\""));

    let starship = [
        Part::Text("theme", "starship"),
        Part::Text("accent", ""),
        Part::Text("font", "theme"),
        Part::Text("corners", "theme"),
    ];
    let applied = server
        .upload(&mut admin, "/admin/look/apply", &starship)
        .await;
    assert_eq!(
        applied.location(),
        "/admin/look?notice=applied",
        "{}",
        applied.body
    );
    assert_eq!(server.auth.look().await.unwrap().theme, "starship");
    let on_it = server.get(&mut admin, "/admin/look").await;
    assert!(on_it.body.contains("id=\"theme-starship\""));
    // Saving again keeps it.
    let again = server
        .upload(&mut admin, "/admin/look/apply", &starship)
        .await;
    assert_eq!(again.location(), "/admin/look?notice=applied");
}

#[tokio::test]
async fn the_look_page_picks_a_colour_set_with_its_own_theme() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    an_hour_later(&server).await;

    // Each fun theme lists its own sets, under its own name.
    let page = server.get(&mut admin, "/admin/look").await;
    for value in [
        "gothic/blood-moon",
        "pirate/blood-moon",
        "cyberpunk/ultraviolet",
        "punk/hot-pink",
        "glitter/hot-pink",
    ] {
        assert!(page.body.contains(&format!("value=\"{value}\"")), "{value}");
    }
    assert!(page.body.contains("value=\"paper\""));
    assert!(!page.body.contains("<select id=\"colour_set\""));

    // Cyberpunk was live; picking Gothic's Blood moon brings Gothic with it.
    let first = server
        .look_form(&mut admin, "cyberpunk/ice", "", "theme", "theme")
        .await;
    assert_eq!(
        first.location(),
        "/admin/look?notice=applied",
        "{}",
        first.body
    );
    let picked = server
        .look_form(&mut admin, "gothic/blood-moon", "", "theme", "theme")
        .await;
    assert_eq!(
        picked.location(),
        "/admin/look?notice=applied",
        "{}",
        picked.body
    );
    let live = server.auth.look().await.unwrap();
    assert_eq!(
        (live.theme.as_str(), live.colour_set.as_deref()),
        ("gothic", Some("blood-moon"))
    );
    // The same name in Pirate is Pirate's.
    server
        .look_form(&mut admin, "pirate/blood-moon", "", "theme", "theme")
        .await;
    let live = server.auth.look().await.unwrap();
    assert_eq!(
        (live.theme.as_str(), live.colour_set.as_deref()),
        ("pirate", Some("blood-moon"))
    );
    // The page shows what is live: "In use" in place of its Apply (#442).
    let page = server.get(&mut admin, "/admin/look").await;
    let in_use = |value: &str| {
        page.body.contains(&format!(
            "class=\"set-choice in-use\" data-theme=\"{value}\""
        ))
    };
    assert!(in_use("pirate/blood-moon"), "{}", page.body);
    assert!(!in_use("gothic/blood-moon"));
    assert!(
        !page
            .body
            .contains("name=\"apply_theme\" value=\"pirate/blood-moon\"")
    );
    assert!(
        page.body
            .contains("name=\"apply_theme\" value=\"gothic/blood-moon\"")
    );

    // A set from another theme is still refused, and nothing changes.
    let refused = server
        .look_form(&mut admin, "cyberpunk/raven", "", "theme", "theme")
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(refused.body.contains("field-problem"), "{}", refused.body);
    assert_eq!(server.auth.look().await.unwrap().theme, "pirate");
    // An everyday theme takes no set.
    server
        .look_form(&mut admin, "paper", "", "theme", "theme")
        .await;
    let live = server.auth.look().await.unwrap();
    assert_eq!((live.theme.as_str(), live.colour_set), ("paper", None));
}

// ----- the way out still works (task 11) ------------------------------------

#[tokio::test]
async fn theme_off_skips_the_whole_look_but_keeps_a_persons_own_switches() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let sent = server
        .upload(
            &mut admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", "midnight"),
                Part::Text("accent", "#8ec5ff"),
                Part::Text("font", "nunito"),
                Part::Text("corners", "square"),
                Part::File("background", "sea.png", PNG),
            ],
        )
        .await;
    assert_eq!(
        sent.location(),
        "/admin/look?notice=applied",
        "{}",
        sent.body
    );
    server
        .post(&mut admin, "/account/look", "look=larger_text")
        .await;

    server.get(&mut admin, "/theme-off").await;
    let page = server.get(&mut admin, "/account").await;
    assert!(
        page.body.contains("/static/theme.css?name=standard"),
        "{}",
        page.body
    );
    assert!(page.body.contains("class=\"a11y-large\""));
    let plain = server
        .get(&mut admin, "/static/theme.css?name=standard")
        .await;
    for gone in [
        "#8ec5ff",
        "nunito",
        "site-background",
        "--corner-radius: 0;",
    ] {
        assert!(!plain.body.contains(gone), "{gone}");
    }
    // Back on.
    server.get(&mut admin, "/theme-on").await;
    let page = server.get(&mut admin, "/account").await;
    assert!(page.body.contains("/static/theme.css?v=2"));
}

// ----- review fixes ---------------------------------------------------------

#[tokio::test]
async fn an_unreadable_theme_is_served_as_standard_and_its_plugin_can_be_removed() {
    let server = Server::new().await;
    let mut admin = server.sam_with_two_factor().await;
    // As if a later Bottleship checked theme.json more strictly: stored, in use.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO plugins (key, name, version, interface, manifest, installed_at)
                 VALUES ('oldie', 'Oldie', '1.0.0', 1, '{}', 1)",
                [],
            )?;
            db.execute(
                "INSERT INTO theme_packages (key, manifest, installed_at, plugin)
                 VALUES ('oldie', '{\"format\": 1, \"key\": \"oldie\"}', 1, 'oldie')",
                [],
            )?;
            db.execute("UPDATE site_looks SET theme = 'oldie' WHERE id = 1", [])
        })
        .await
        .unwrap();
    let page = server.get(&mut admin, "/admin/look").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("id=\"theme-oldie\""));
    // Served as Default: dark, with its light grey side to switch to
    // (#478).
    assert!(page.body.contains("mode-form"));
    let sheet = server.get(&mut admin, "/static/theme.css?v=1").await;
    assert!(sheet.body.contains("--background: #0b0c14;"));
    // Listed on the Plugins page, and removable.
    let page = server.get(&mut admin, "/admin/plugins").await;
    assert!(page.body.contains("<code>oldie</code>"), "{}", page.body);
    let removed = server
        .post(&mut admin, "/admin/plugins/remove", "key=oldie")
        .await;
    assert_eq!(removed.location(), "/admin/plugins?notice=removed");
    assert!(server.auth.packages().await.unwrap().is_empty());
    assert_eq!(server.auth.look().await.unwrap().theme, "standard");
}

/// Another site can't switch someone's look off or on behind their back
/// (2026-11-12 build review).
#[tokio::test]
async fn the_way_out_refuses_visits_sent_by_another_site() {
    let server = Server::new().await;
    let mut visitor = Browser::default();
    for site in ["cross-site", "same-site"] {
        let sent = server
            .send(
                &mut visitor,
                Method::GET,
                BOTTLESHIP,
                "/theme-off",
                &[("sec-fetch-site", site)],
                Vec::new(),
            )
            .await;
        assert_eq!(sent.status, StatusCode::SEE_OTHER, "{site}");
        assert!(sent.header("set-cookie").is_empty(), "{site}");
    }
    let typed = server
        .send(
            &mut visitor,
            Method::GET,
            BOTTLESHIP,
            "/theme-off",
            &[("sec-fetch-site", "none")],
            Vec::new(),
        )
        .await;
    assert_eq!(typed.status, StatusCode::OK);
    assert!(typed.header("set-cookie").contains("bottleship_plain_look"));
}

/// The eight plain colour themes are Plain's colour sets now (#470): a look
/// stored with an old key shows Plain with that set, in the same colours,
/// and still follows each person's light or dark.
#[tokio::test]
async fn an_old_plain_colour_theme_is_plain_with_its_own_set() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    an_hour_later(&server).await;
    let saved = server
        .look_form(&mut admin, "paper", "", "theme", "theme")
        .await;
    assert_eq!(
        saved.location(),
        "/admin/look?notice=applied",
        "{}",
        saved.body
    );
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE site_looks SET theme = 'meadow', colour_set = NULL WHERE id = 1",
                [],
            )
        })
        .await
        .unwrap();

    let live = server.auth.look().await.unwrap();
    assert_eq!(
        (live.theme.as_str(), live.colour_set.as_deref()),
        ("plain", Some("meadow"))
    );
    let page = server.get(&mut admin, "/admin/look").await;
    assert!(page.body.contains("data-set=\"meadow\""), "{}", page.body);
    // The light/dark switch stays for Plain; no scene is drawn.
    assert!(page.body.contains("mode-form"), "{}", page.body);
    assert!(!page.body.contains("class=\"scene\""));
    // Plain is one theme, with the eight sets; the old themes are gone.
    for set in [
        "slate", "meadow", "blossom", "lavender", "ember", "tide", "sunshine", "cherry",
    ] {
        assert!(
            page.body.contains(&format!("value=\"plain/{set}\"")),
            "{set}"
        );
        assert!(!page.body.contains(&format!("id=\"theme-{set}\"")), "{set}");
    }
    // The same colours as the old Meadow theme had, light and dark.
    let sheet = server.get(&mut admin, "/static/theme.css?v=1").await;
    let meadow = &bottleship::theme::scene::sets("plain")[1];
    assert_eq!(meadow.key, "meadow");
    let dark = meadow.dark.as_ref().unwrap();
    for colour in [&meadow.colours.background, &dark.background, &dark.button] {
        assert!(sheet.body.contains(colour.as_str()), "{colour}");
    }

    // Each person may pick another of Plain's sets for themselves.
    let picked = server
        .post(&mut admin, "/account/colours", "colour_set=tide&back=/")
        .await;
    assert_eq!(picked.status, StatusCode::SEE_OTHER, "{}", picked.body);
    let page = server.get(&mut admin, "/").await;
    assert!(page.body.contains("data-set=\"tide\""), "{}", page.body);
}

// ----- the official library (step 32) --------------------------------------

mod library {
    use super::*;
    use base64::Engine;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use rustls_pki_types::pem::PemObject;
    use rustls_pki_types::{CertificateDer, PrivateKeyDer};
    use sha2::Digest;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn list(serial: u64, zip: &[u8]) -> String {
        format!(
            r#"{{"format":1,"serial":{serial},"made":"2026-11-18T08:00:00Z","plugins":[{{"key":"club","name":"Club pages","version":"1.0.0","file":"club-1.0.0.zip","sha256":"{}","bytes":{}}}]}}"#,
            bottleship::auth::hex(&sha2::Sha256::digest(zip)),
            zip.len()
        )
    }

    /// A pretend library over https: its files can be swapped while it
    /// runs, and every request is counted.
    struct Pretend {
        files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        hits: Arc<AtomicUsize>,
        library: bottleship::library::Library,
    }

    impl Pretend {
        async fn new() -> Self {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
            let cert = CertificateDer::from_pem_file(format!("{folder}test-app.crt")).unwrap();
            let key = PrivateKeyDer::from_pem_file(format!("{folder}test-app.key")).unwrap();
            let fingerprint = sha2::Sha256::digest(cert.as_ref()).to_vec();
            let config = rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
            let hits = Arc::new(AtomicUsize::new(0));
            let (served, counted) = (files.clone(), hits.clone());
            tokio::spawn(async move {
                while let Ok((tcp, _)) = listener.accept().await {
                    counted.fetch_add(1, Ordering::SeqCst);
                    let (acceptor, served) = (acceptor.clone(), served.clone());
                    tokio::spawn(async move {
                        let Ok(mut tls) = acceptor.accept(tcp).await else {
                            return;
                        };
                        let mut buffer = vec![0; 4096];
                        let n = tls.read(&mut buffer).await.unwrap_or(0);
                        let head = String::from_utf8_lossy(&buffer[..n]).to_string();
                        let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                        let body = served.lock().unwrap().get(&path).cloned();
                        let answer = match body {
                            Some(body) => {
                                let mut out = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    body.len()
                                )
                                .into_bytes();
                                out.extend_from_slice(&body);
                                out
                            }
                            None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        };
                        let _ = tls.write_all(&answer).await;
                        let _ = tls.shutdown().await;
                    });
                }
            });
            let pair = signer();
            let public =
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
            let library = bottleship::library::Library::for_tests(
                &format!("https://localhost:{port}/lib"),
                &public,
                fingerprint,
            );
            Self {
                files,
                hits,
                library,
            }
        }

        /// Publishes a list (signed by `by`) and the zip.
        fn publish(&self, serial: u64, zip: &[u8], by: &Ed25519KeyPair) {
            let index = list(serial, zip);
            let signature = by.sign(index.as_bytes()).as_ref().to_vec();
            let mut files = self.files.lock().unwrap();
            files.insert("/lib/index.json".into(), index.into_bytes());
            files.insert("/lib/index.json.sig".into(), signature);
            files.insert("/lib/club-1.0.0.zip".into(), zip.to_vec());
        }

        fn hits(&self) -> usize {
            self.hits.load(Ordering::SeqCst)
        }
    }

    fn signer() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[11u8; 32]).unwrap()
    }

    async fn confirm(server: &Server, admin: &mut Browser) {
        let confirmed = server
            .post(
                admin,
                "/admin/plugins/confirm",
                &format!("confirm_it_is_you={}", PASSWORD.replace(' ', "+")),
            )
            .await;
        assert_eq!(
            confirmed.status,
            StatusCode::SEE_OTHER,
            "{}",
            confirmed.body
        );
    }

    #[tokio::test]
    async fn the_library_is_open_only_to_a_confirmed_two_step_admin_and_asks_no_server() {
        let pretend = Pretend::new().await;
        pretend.publish(1, &club_plugin(), &signer());
        let server = Server::with_library(Some(pretend.library.clone())).await;

        // An admin without two-factor: refused, nothing asked.
        let mut one_step = server.signed_in("Sam", PASSWORD).await;
        for path in ["/admin/plugins/library", "/admin/plugins/library/get"] {
            let answer = server.post(&mut one_step, path, "key=club").await;
            assert_ne!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
        }
        assert_eq!(pretend.hits(), 0);

        // Two-step, but not confirmed lately: sent to confirm, nothing asked.
        let mut admin = server.sam_with_two_factor().await;
        an_hour_later(&server).await;
        for path in ["/admin/plugins/library", "/admin/plugins/library/get"] {
            let answer = server.post(&mut admin, path, "key=club").await;
            assert_eq!(
                answer.location(),
                "/admin/plugins?notice=confirm#add",
                "{path}"
            );
        }
        assert_eq!(pretend.hits(), 0);

        // From another site: refused, nothing asked.
        confirm(&server, &mut admin).await;
        let cross = server
            .send(
                &mut admin,
                Method::POST,
                BOTTLESHIP,
                "/admin/plugins/library",
                &[("sec-fetch-site", "cross-site")],
                Vec::new(),
            )
            .await;
        assert_eq!(cross.status, StatusCode::FORBIDDEN);
        assert_eq!(pretend.hits(), 0);

        // The library comes inside Bottleship (#426): seeing it and getting
        // a plugin never contact any server.
        let page = server.get(&mut admin, "/admin/plugins").await;
        assert!(page.body.contains("See the library"), "{}", page.body);
        let seen = server.post(&mut admin, "/admin/plugins/library", "").await;
        assert!(
            seen.body.contains("come with this version of Bottleship"),
            "{}",
            seen.body
        );
        assert!(seen.body.contains("value=\"goals\""), "{}", seen.body);
        let wants = server
            .post(&mut admin, "/admin/plugins/library/get", "key=goals")
            .await;
        assert!(
            wants.body.contains("This plugin wants to"),
            "{}",
            wants.body
        );
        assert!(server.auth.plugins().await.unwrap().is_empty());
        // Only built-in plugins: one published online isn't offered.
        let online = server
            .post(&mut admin, "/admin/plugins/library/get", "key=club")
            .await;
        assert!(
            online.body.contains("isn't in the library any more"),
            "{}",
            online.body
        );
        assert_eq!(pretend.hits(), 0);
    }
}
