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

// ----- themes made in the browser (0.0.5) --------------------------------------

/// Default under another name, as the editor would send it.
fn made(name: &str) -> bottleship::auth::NewTemplate {
    let mut manifest = bottleship::theme::builtin::standard().clone();
    manifest.name = name.to_string();
    bottleship::auth::NewTemplate {
        manifest,
        light: None,
        dark: None,
        behind_pages: false,
        dimming: 0,
    }
}

fn white_picture() -> bottleship::theme::template::picture::Drawn {
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::from(image::RgbImage::from_pixel(8, 8, image::Rgb([255; 3])))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    bottleship::theme::template::picture::draw(&png.into_inner(), [0; 3]).unwrap()
}

#[tokio::test]
async fn a_template_is_kept_applied_and_drawn_on_defaults_layout() {
    use bottleship::auth::BackgroundChange;
    use bottleship::theme::template::Side;
    let server = Server::new().await;
    let admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    let auth = &server.auth;
    let mut visitor = Browser::default();

    let mut new = made("Lagoon");
    new.manifest.light.link = "#0b1a8e".to_string();
    new.dark = Some(white_picture());
    let key = auth
        .add_template(&sam, new, address(), now())
        .await
        .unwrap()
        .unwrap();
    let kept = auth.template(&key).await.unwrap().unwrap();
    assert_eq!(
        (kept.manifest.name.as_str(), &kept.manifest.key),
        ("Lagoon", &key)
    );
    // Not live yet: nobody sees its picture.
    let picture = "/site-background?side=dark";
    let hidden = server.get(&mut visitor, picture).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);

    auth.apply_look(&sam, choice(&key), BackgroundChange::Keep, address(), now())
        .await
        .unwrap();
    let css = server.get(&mut visitor, "/static/theme.css").await.body;
    assert!(css.contains("--link: #0b1a8e;"), "its own colour");
    assert!(css.contains("--glint-a: var(--button)"), "Default's layout");
    assert!(css.contains(":root .sidebar {"), "Default's layout");
    assert!(css.contains("/site-background?side=dark&v="));
    assert!(!css.contains("/site-background?side=light"));
    let shown = server.get(&mut visitor, picture).await;
    assert_eq!(
        (shown.status, shown.header("content-type")),
        (StatusCode::OK, "image/jpeg")
    );
    for other in ["light", "both", ""] {
        let path = format!("/site-background?side={other}");
        assert_eq!(
            server.get(&mut visitor, &path).await.status,
            StatusCode::NOT_FOUND
        );
    }

    // A change shows at once: the stylesheet's address moves.
    let before = auth.look().await.unwrap().version;
    let mut manifest = kept.manifest.clone();
    manifest.name = "Lagoon two".to_string();
    auth.save_template(&sam, &key, manifest, true, 200, address(), now())
        .await
        .unwrap()
        .unwrap();
    auth.set_template_picture(
        &sam,
        &key,
        Side::Light,
        Some(white_picture()),
        address(),
        now(),
    )
    .await
    .unwrap()
    .unwrap();
    let saved = auth.template(&key).await.unwrap().unwrap();
    assert_eq!((saved.behind_pages, saved.dimming), (true, 95));
    assert!(auth.look().await.unwrap().version > before);

    // Deleting the live one is Default again, with nothing to undo to it.
    assert!(
        auth.delete_template(&sam, &key, address(), now())
            .await
            .unwrap()
    );
    assert!(
        !auth
            .delete_template(&sam, &key, address(), now())
            .await
            .unwrap()
    );
    assert_eq!(auth.look().await.unwrap().theme, "standard");
    assert!(auth.templates().await.unwrap().is_empty());
}

#[tokio::test]
async fn templates_are_checked_counted_and_stay_on_their_own_site() {
    use bottleship::auth::{MAX_TEMPLATES, TemplateRefused};
    let server = Server::new().await;
    let admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    let auth = &server.auth;

    let mut faint = made("Faint");
    faint.manifest.light.text = faint.manifest.light.background.clone();
    let mut nameless = made("  ");
    nameless.manifest.name = "  ".to_string();
    for bad in [faint, nameless] {
        let refused = auth
            .add_template(&sam, bad, address(), now())
            .await
            .unwrap();
        assert_eq!(refused, Err(TemplateRefused::Unfit));
    }

    let first = auth
        .add_template(&sam, made("One"), address(), now())
        .await
        .unwrap()
        .unwrap();
    let copy = auth
        .copy_template(&sam, &first, "One again", address(), now())
        .await
        .unwrap()
        .unwrap();
    assert_ne!(first, copy);
    for _ in 2..MAX_TEMPLATES {
        auth.add_template(&sam, made("More"), address(), now())
            .await
            .unwrap()
            .unwrap();
    }
    let full = auth
        .add_template(&sam, made("Over"), address(), now())
        .await
        .unwrap();
    assert_eq!(full, Err(TemplateRefused::Full));
    let full = auth
        .copy_template(&sam, &first, "Over", address(), now())
        .await
        .unwrap();
    assert_eq!(full, Err(TemplateRefused::Full));

    // Another site sees none of them.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO hub_sites (id, name, domain, created) VALUES (7, 'Orchard', 'orchard.example.com', 0)",
                [],
            )
            .map(|_| ())
        })
        .await
        .unwrap();
    let other = auth.in_site(bottleship::hub_site::HubSiteId(7));
    assert!(other.templates().await.unwrap().is_empty());
    assert!(other.template(&first).await.unwrap().is_none());
    assert!(
        !other
            .delete_template(&sam, &first, address(), now())
            .await
            .unwrap()
    );
    assert!(auth.template(&first).await.unwrap().is_some());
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
        top_bar: None,
        globe: None,
        board: None,
        motion: None,
    }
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

async fn apply_top_bar(server: &Server, admin: &mut Browser, way: &str) -> Answer {
    server
        .upload(
            admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", "standard"),
                Part::Text("accent", ""),
                Part::Text("font", "theme"),
                Part::Text("corners", "theme"),
                Part::Text("top_bar", way),
            ],
        )
        .await
}

/// The top bar's strip (pages and subdomains) names its items one of three
/// ways, picked on the Look page (2026-12-18): a letter and the name (the
/// default), a letter with the name on hover, or the name only.
#[tokio::test]
async fn the_top_bar_names_its_items_the_way_the_look_page_says() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    an_hour_later(&server).await;
    for (label, link) in [
        ("Docs", "https%3A%2F%2Fexample.com%2Fdocs"),
        ("Wiki", "https%3A%2F%2Fexample.com%2Fwiki"),
    ] {
        let added = server
            .post(
                &mut admin,
                "/admin/pages/menu/link",
                &format!("link_label={label}&link_url={link}"),
            )
            .await;
        assert_eq!(added.location(), "/admin/pages/menu?notice=link_added");
    }
    let strip = |body: &str| {
        let start = body.find("<nav class=\"top-tabs\"").expect("a strip");
        let rest = &body[start..];
        rest[..rest.find("</nav>").unwrap_or(rest.len())].to_string()
    };
    // A letter and the name unless the admin says otherwise.
    let page = server.get(&mut admin, "/admin/look").await;
    assert!(
        page.body
            .contains("name=\"top_bar\" value=\"both\" checked"),
        "{}",
        page.body
    );
    for way in ["letter", "name"] {
        assert!(
            page.body
                .contains(&format!("name=\"top_bar\" value=\"{way}\""))
        );
    }
    let shown = strip(&server.get(&mut admin, "/dashboards?all=1").await.body);
    assert!(shown.contains("data-style=\"both\""), "{shown}");
    assert!(
        shown.contains("letter-icon") && shown.contains(">Docs<"),
        "{shown}"
    );

    // The name only: no letter, the name stays.
    assert_eq!(
        apply_top_bar(&server, &mut admin, "name").await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        server.auth.look().await.unwrap().top_bar.as_deref(),
        Some("name")
    );
    let shown = strip(&server.get(&mut admin, "/dashboards?all=1").await.body);
    assert!(shown.contains("data-style=\"name\""), "{shown}");
    assert!(
        !shown.contains("letter-icon") && shown.contains(">Docs<"),
        "{shown}"
    );

    // A letter: the name is still in the page (for readers and for hover).
    assert_eq!(
        apply_top_bar(&server, &mut admin, "letter").await.status,
        StatusCode::SEE_OTHER
    );
    let shown = strip(&server.get(&mut admin, "/dashboards?all=1").await.body);
    assert!(shown.contains("data-style=\"letter\""), "{shown}");
    assert!(
        shown.contains("letter-icon") && shown.contains(">Docs<"),
        "{shown}"
    );

    // "both" is stored as nothing, and something else is refused.
    assert_eq!(
        apply_top_bar(&server, &mut admin, "both").await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(server.auth.look().await.unwrap().top_bar, None);
    let refused = apply_top_bar(&server, &mut admin, "sideways").await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.body.contains("Error:"), "{}", refused.body);
    assert_eq!(server.auth.look().await.unwrap().top_bar, None);
}

#[tokio::test]
async fn defaults_icons_can_be_on_many_colours_or_one() {
    // 2026-11-29: many colours is Default's own; one colour is a choice.
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let sheet = server.get(&mut admin, "/static/theme.css?v=1").await;
    // Every page icon in its own colour (Default's look, 0.0.5).
    assert!(sheet.body.contains("svg.icon:has(> use[href$=\"#house\"])"));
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

// ----- the background picture (task 7) --------------------------------------

#[tokio::test]
async fn the_look_page_loads_its_live_accent_help() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin/look").await;
    assert!(page.body.contains("<script src=\"/static/look.js\" defer>"));
    assert!(
        // Default's grey light side, then its dark side (#478; darker grey 12-14).
        page.body
            .contains("data-grounds=\"#9da0a9,#aaadb6;#0b0c12,#0f1119\""),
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
        serde_json::from_str(include_str!("../themes/standard/theme.json")).unwrap();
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

// ----- the way out still works (task 11) ------------------------------------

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
    assert!(sheet.body.contains("--background: #0b0c12;"));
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

// ----- the Theme Template tab (0.0.5) ----------------------------------------

const TEMPLATE: &str = "/admin/look/template";

/// A PNG that really decodes.
fn real_png(colour: [u8; 3]) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::from(image::RgbImage::from_pixel(16, 9, image::Rgb(colour)))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

/// The easy form for a template, as its page sends it.
fn easy(key: &str, light: [&str; 3], dark: [&str; 3]) -> String {
    let side = |side: &str, [background, surface, accent]: [&str; 3]| {
        format!(
            "{side}_background={}&{side}_surface={}&{side}_accent={}",
            encoded(background),
            encoded(surface),
            encoded(accent)
        )
    };
    format!(
        "key={key}&name=Deep+Sea&font=nunito&corners=small&{}&{}",
        side("light", light),
        side("dark", dark)
    )
}

const LIGHT: [&str; 3] = ["#f0f6f8", "#ffffff", "#0b5c8a"];
const DARK: [&str; 3] = ["#04141c", "#0a2230", "#5ac8e8"];

#[tokio::test]
async fn an_admin_makes_a_theme_in_the_browser_from_start_to_finish() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let nameless = server
        .post(
            &mut admin,
            &format!("{TEMPLATE}/new"),
            "name=+&start=standard",
        )
        .await;
    assert!(nameless.body.contains("id=\"name-problem\""));
    let made = server
        .post(
            &mut admin,
            &format!("{TEMPLATE}/new"),
            "name=Sea&start=gothic%2Fpoison",
        )
        .await;
    let key = made
        .location()
        .split("key=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    let edit = format!("{TEMPLATE}/edit?key={key}");
    let page = server.get(&mut admin, &edit).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains("name=\"light_accent\"")
            && page.body.contains("name=\"all_dark_button-text\"")
    );

    // Easy mode: three a side, the rest worked out.
    let save = format!("{TEMPLATE}/save");
    let saved = server
        .post(&mut admin, &save, &easy(&key, LIGHT, DARK))
        .await;
    assert!(
        saved.location().ends_with("&notice=saved"),
        "{}",
        saved.location()
    );
    let kept = server.auth.template(&key).await.unwrap().unwrap();
    assert_eq!(kept.manifest.name, "Deep Sea");
    assert_eq!(kept.manifest.light.link, "#0b5c8a");
    assert_eq!(kept.manifest.dark.as_ref().unwrap().background, "#04141c");
    // A faint accent is moved, and the page says so.
    let faint = ["#f0f6f8", "#ffffff", "#ffe066"];
    let saved = server
        .post(&mut admin, &save, &easy(&key, faint, DARK))
        .await;
    assert!(saved.location().ends_with("&notice=moved"));
    // No words read on both: refused, nothing changed, what was typed stays.
    let before = server.auth.template(&key).await.unwrap().unwrap();
    let apart = ["#000000", "#ffffff", "#0b5c8a"];
    let refused = server
        .post(&mut admin, &save, &easy(&key, apart, DARK))
        .await;
    assert!(refused.body.contains("Make the two more alike"));
    assert!(
        refused
            .body
            .contains("value=\"#000000\" data-part=\"background\"")
    );
    assert_eq!(server.auth.template(&key).await.unwrap().unwrap(), before);

    // Every colour by itself: one that can't be read names the nearest.
    let all = |muted: &str| {
        let mut form = format!("key={key}");
        for (side, palette) in [
            ("light", &before.manifest.light),
            ("dark", before.manifest.dark.as_ref().unwrap()),
        ] {
            for (part, colour) in palette.entries() {
                let colour = if (side, part) == ("dark", "muted") {
                    muted
                } else {
                    colour
                };
                form.push_str(&format!("&all_{side}_{part}={}", encoded(colour)));
            }
        }
        form
    };
    let refused = server
        .post(&mut admin, &format!("{TEMPLATE}/all"), &all("#0a2231"))
        .await;
    assert!(
        refused
            .body
            .contains("The nearest colour that reads well is #")
    );
    let fine = server
        .post(&mut admin, &format!("{TEMPLATE}/all"), &all("#cfe8f0"))
        .await;
    assert!(fine.location().ends_with("&notice=saved"), "{}", fine.body);
    let one_by_one = server.auth.template(&key).await.unwrap().unwrap();
    assert_eq!(one_by_one.manifest.dark.as_ref().unwrap().muted, "#cfe8f0");
    // Saving the easy form with its three colours as they are keeps it.
    let light = &one_by_one.manifest.light;
    let same = [&*light.background, &*light.surface, &*light.link];
    server
        .post(&mut admin, &save, &easy(&key, same, DARK))
        .await;
    let kept = server.auth.template(&key).await.unwrap().unwrap();
    assert_eq!(kept.manifest.dark.as_ref().unwrap().muted, "#cfe8f0");

    // A picture a side.
    let bytes = real_png([250, 250, 250]);
    let path = format!("{TEMPLATE}/picture");
    let parts = [
        Part::Text("key", &key),
        Part::Text("side", "dark"),
        Part::File("picture_dark", "sea.png", &bytes),
    ];
    let sent = server.upload(&mut admin, &path, &parts).await;
    assert!(
        sent.location().ends_with("&notice=picture"),
        "{}",
        sent.body
    );
    let parts = [
        Part::Text("key", &key),
        Part::Text("side", "light"),
        Part::File(
            "picture_light",
            "sea.svg",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
        ),
    ];
    let refused = server.upload(&mut admin, &path, &parts).await;
    assert!(refused.body.contains("id=\"picture_light-problem\""));
    let shown = format!("{TEMPLATE}/shown?key={key}&side=dark");
    assert_eq!(
        server.get(&mut admin, &shown).await.header("content-type"),
        "image/jpeg"
    );

    // Applied, like any theme.
    let applied = server
        .post(
            &mut admin,
            &format!("{TEMPLATE}/apply"),
            &format!("key={key}"),
        )
        .await;
    assert_eq!(applied.location(), "/admin/look?notice=applied");
    assert_eq!(server.auth.look().await.unwrap().theme, key);
    let theme_tab = server.get(&mut admin, "/admin/look").await;
    assert!(theme_tab.body.contains(&format!("id=\"theme-{key}\"")));

    // Saved as a file and opened again: the same colours and picture.
    let file = server
        .get(&mut admin, &format!("{TEMPLATE}/export?key={key}"))
        .await;
    assert!(file.header("content-disposition").contains("deep-sea.zip"));
    let opened = server
        .upload(
            &mut admin,
            &format!("{TEMPLATE}/import"),
            &[Part::File("package", "deep-sea.zip", &file.bytes)],
        )
        .await;
    assert!(
        opened.location().ends_with("&notice=made"),
        "{}",
        opened.body
    );
    let all = server.auth.templates().await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].manifest.dark, all[1].manifest.dark);
    assert!(all[1].dark.is_some() && all[1].light.is_none());
    let refused = server
        .upload(
            &mut admin,
            &format!("{TEMPLATE}/import"),
            &[Part::File("package", "x.zip", b"nope")],
        )
        .await;
    assert!(refused.body.contains("id=\"package-problem\""));

    // An AI's answer, pasted with the words around it.
    let example = bottleship::theme::ai::THEME_RULES
        .split("```")
        .nth(1)
        .unwrap();
    let answer = ["Here is your theme:\n```", example, "```\nEnjoy!"].concat();
    let path = format!("{TEMPLATE}/import");
    let pasted = server
        .upload(&mut admin, &path, &[Part::Text("pasted", &answer)])
        .await;
    assert!(
        pasted.location().ends_with("&notice=made"),
        "{}",
        pasted.body
    );
    let names: Vec<_> = server
        .auth
        .templates()
        .await
        .unwrap()
        .into_iter()
        .map(|made| made.manifest.name)
        .collect();
    assert!(names.contains(&"Lagoon".to_string()));
    let faint = answer.replace("\"text\": \"#14161c\"", "\"text\": \"#f0f0f0\"");
    let refused = server
        .upload(&mut admin, &path, &[Part::Text("pasted", &faint)])
        .await;
    assert!(refused.body.contains("id=\"package-problem\""));
    // Both texts to copy are on their pages.
    let list = server.get(&mut admin, TEMPLATE).await;
    assert!(list.body.contains("id=\"theme-ai\""));
    let look = server.get(&mut admin, "/admin/look").await;
    assert!(look.body.contains("id=\"css-ai\"") && look.body.contains("--button-text"));

    // A copy, then the live one deleted.
    let copied = server
        .post(
            &mut admin,
            &format!("{TEMPLATE}/copy"),
            &format!("key={key}"),
        )
        .await;
    assert!(copied.location().ends_with("&notice=made"));
    let gone = server
        .post(
            &mut admin,
            &format!("{TEMPLATE}/delete"),
            &format!("key={key}"),
        )
        .await;
    assert_eq!(gone.location(), format!("{TEMPLATE}?notice=deleted"));
    assert_eq!(server.auth.look().await.unwrap().theme, "standard");
    let late = server
        .post(&mut admin, &save, &easy(&key, LIGHT, DARK))
        .await;
    assert_eq!(late.location(), format!("{TEMPLATE}?notice=gone"));
}

#[tokio::test]
async fn the_live_sample_asks_for_worked_out_colours_and_members_never_reach_any_of_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let ask = |background: &str, accent: &str| {
        format!(
            "{TEMPLATE}/colours?background={}&surface=%23ffffff&accent={}",
            background.replace('#', "%23"),
            accent.replace('#', "%23")
        )
    };
    let fine = server.get(&mut admin, &ask("#f0f6f8", "#0b5c8a")).await;
    let found: serde_json::Value = serde_json::from_str(&fine.body).unwrap();
    assert_eq!(found["colours"]["link"], "#0b5c8a");
    assert_eq!(found["colours"].as_object().unwrap().len(), 13);
    for bad in ["#000000", "red", "%3C/style%3E"] {
        let none = server.get(&mut admin, &ask(bad, "#0b5c8a")).await;
        let found: serde_json::Value = serde_json::from_str(&none.body).unwrap();
        assert!(found.get("colours").is_none(), "{bad}");
    }

    let mut robin = server.member(&mut admin, "Robin").await;
    let mut visitor = Browser::default();
    for person in [&mut robin, &mut visitor] {
        for path in ["", "/edit", "/sample.css", "/colours", "/shown", "/export"] {
            let answer = server.get(person, &format!("{TEMPLATE}{path}")).await;
            assert_ne!(answer.status, StatusCode::OK, "{path}");
        }
        for path in [
            "new",
            "save",
            "all",
            "picture/remove",
            "apply",
            "copy",
            "delete",
        ] {
            let answer = server
                .post(
                    person,
                    &format!("{TEMPLATE}/{path}"),
                    "key=x&name=x&start=standard",
                )
                .await;
            assert!(!answer.status.is_success(), "{path}");
        }
    }
    assert!(server.auth.templates().await.unwrap().is_empty());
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
        .look_form(&mut robin, "standard", "", "theme", "theme")
        .await;
    assert_eq!(sent.status, StatusCode::FORBIDDEN);
    assert_eq!(server.auth.look().await.unwrap().theme, "standard");
}
