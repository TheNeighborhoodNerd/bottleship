//! Step 48a: more than one site in one Bottleship, from a browser's side: the
//! settings menu, `?site=` on a site's own pages, adding, renaming and
//! removing a site, and who may.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, LoginOutcome, SecretKey, SetUpConfirm, SetUpStart};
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

    /// Like [`Server::signed_in`], for an admin who set up two-factor and
    /// signed in with a code (some pages need that).
    async fn signed_in_two_step(&self, username: &str, password: &str) -> Browser {
        let from = "192.168.1.20".parse().unwrap();
        let at = bottleship::web::now();
        let LoginOutcome::LoggedIn(done) = self
            .auth
            .start_login(username, password, from, at)
            .await
            .unwrap()
        else {
            panic!("expected to be signed in");
        };
        let bottleship::auth::Session::Admin(admin) = &done.session else {
            panic!("expected an admin");
        };
        let SetUpStart::Started(details) = self
            .auth
            .start_second_step(&admin.as_member(), at)
            .await
            .unwrap()
        else {
            panic!("expected set-up to start");
        };
        let code = details.secret.code_at(at).unwrap();
        let SetUpConfirm::Done { .. } = self
            .auth
            .confirm_second_step(&done.token, &code, from, at)
            .await
            .unwrap()
        else {
            panic!("expected set-up to finish");
        };
        let mut browser = Browser::default();
        let first = self
            .post(
                &mut browser,
                "/login",
                &format!(
                    "username={username}&password={}",
                    password.replace(' ', "+")
                ),
            )
            .await;
        let pending = first
            .body
            .split("name=\"pending\" value=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("no code step: {}", first.body))
            .to_string();
        let code = details.secret.code_at(at + 30).unwrap();
        let second = self
            .post(
                &mut browser,
                "/login/code",
                &format!("pending={pending}&code={code}"),
            )
            .await;
        assert_eq!(second.status, StatusCode::SEE_OTHER, "{}", second.body);
        browser
    }

    /// The admin's session, for calls made straight to the library.
    async fn session_of(&self, browser: &Browser) -> bottleship::auth::AdminSession {
        let cookie = browser.cookies.get(self.home_or_online()).unwrap();
        let token = cookie
            .split("; ")
            .find_map(|pair| pair.strip_prefix("bottleship_session="))
            .unwrap();
        match self.auth.session_for_token(token, now()).await.unwrap() {
            Some(bottleship::auth::Session::Admin(admin)) => admin,
            Some(bottleship::auth::Session::TwoStepAdmin(admin)) => admin.as_admin(),
            other => panic!("expected an admin, got {other:?}"),
        }
    }

    /// A Co-Admin with their own password, signed in.
    async fn co_admin(&self, admin: &Browser, name: &str) -> Browser {
        let session = self.session_of(admin).await;
        self.auth
            .create_account_in_groups(
                &session,
                name,
                PASSWORD,
                bottleship::auth::Rank::CoAdmin,
                Vec::new(),
                None,
                bottleship::auth::SpacesAllowed::No,
                now(),
            )
            .await
            .unwrap();
        let mut browser = self.signed_in(name, PASSWORD).await;
        let chosen = self
            .post(
                &mut browser,
                "/account/password",
                &format!(
                    "current_password={}&new_password={1}&new_password_again={1}",
                    encoded(PASSWORD),
                    encoded(ROBIN_PASSWORD)
                ),
            )
            .await;
        assert_eq!(chosen.location(), "/account?notice=password_changed");
        browser
    }

    /// Adds a site through the page and gives its number.
    async fn add_site(&self, admin: &mut Browser, name: &str, domain: &str) -> i64 {
        let done = self
            .post(
                admin,
                "/admin/sites/new",
                &format!("name={}&domain={domain}", encoded(name)),
            )
            .await;
        assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
        done.location()
            .trim_start_matches("/admin/site?site=")
            .trim_end_matches("&notice=added")
            .parse()
            .unwrap()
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

    async fn count(&self, sql: &'static str) -> i64 {
        self.db
            .read(move |db| db.query_row(sql, [], |row| row.get(0)))
            .await
            .unwrap()
    }
}

fn menu_of(body: &str) -> &str {
    let start = body.find("<nav class=\"settings-menu\"").unwrap();
    let rest = &body[start..];
    let end = rest.find("</nav>").map_or(rest.len(), |at| at + 6);
    &rest[..end]
}

/// The `<details>` tags of the site groups in the menu.
fn groups_of(menu: &str) -> Vec<&str> {
    menu.match_indices("<details class=\"site-group")
        .map(|(at, _)| &menu[at..at + menu[at..].find('>').unwrap()])
        .collect()
}

#[tokio::test]
async fn one_site_shows_its_name_and_a_plus_and_nothing_to_fold() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/admin/look").await;
    assert_eq!(page.status, StatusCode::OK);
    let menu = menu_of(&page.body);
    assert!(!menu.contains("<details"), "{menu}");
    // SITE in the group style, the name under it in plain type (#234), and
    // the + as a link whose visible words are its name.
    assert!(menu.contains("class=\"settings-group\">Site</p>"), "{menu}");
    assert!(menu.contains("class=\"site-current-name\""), "{menu}");
    assert!(menu.contains("Bottleship</p>"), "{menu}");
    assert!(
        menu.contains("href=\"/admin/sites/new\"") && menu.contains(">Add site</span>"),
        "{menu}"
    );
    // Its pages, with plain addresses; shared pages in their own group.
    assert!(menu.contains("href=\"/admin/site\""), "{menu}");
    assert!(menu.contains("href=\"/admin/look\""), "{menu}");
    assert!(!menu.contains("site="), "{menu}");
    let all_sites = menu.find("All sites").unwrap();
    assert!(menu[all_sites..].contains("/admin/messages"), "{menu}");
    assert!(menu[all_sites..].contains("/admin/collections"), "{menu}");
    // No "For ..." line, and the title is as before.
    assert!(!page.body.contains("class=\"site-for\""));
    assert!(
        page.body
            .contains("<title>Appearance \u{2013} Bottleship</title>"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn several_sites_fold_and_the_chosen_one_is_open() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    let acorn = server.add_site(&mut admin, "Acorn", "acorn.example").await;
    assert_eq!((orchard, acorn), (2, 3));

    let page = server
        .get(&mut admin, &format!("/admin/look?site={orchard}"))
        .await;
    let menu = menu_of(&page.body);
    let groups = groups_of(menu);
    assert_eq!(groups.len(), 3, "{menu}");
    let open: Vec<bool> = groups.iter().map(|tag| tag.contains(" open")).collect();
    assert_eq!(open, [false, true, false], "{groups:?}");
    assert!(menu.contains("SITES") || menu.contains(">Sites<"), "{menu}");
    // Links carry the site, the main site's too; the current page is marked
    // in the chosen site's group only.
    assert!(menu.contains("href=\"/admin/look?site=1\""), "{menu}");
    assert!(menu.contains("href=\"/admin/look?site=2\""), "{menu}");
    let marked: Vec<&str> = menu
        .match_indices("aria-current=\"page\"")
        .map(|(at, _)| &menu[at.saturating_sub(120)..at])
        .collect();
    assert!(
        marked
            .iter()
            .any(|before| before.contains("/admin/look?site=2")),
        "{marked:?}"
    );
    assert!(
        !marked
            .iter()
            .any(|before| before.contains("/admin/look?site=3")
                || before.contains("/admin/look?site=1")),
        "{marked:?}"
    );
    // The domain and words that never rely on colour.
    assert!(menu.contains("orchard.example"), "{menu}");
    assert!(menu.contains("Not live yet"), "{menu}");
    assert!(menu.contains("Main"), "{menu}");
    // The page says which site it is for, in the heading area and the tab.
    assert!(page.body.contains("class=\"site-for\""), "{}", page.body);
    assert!(
        page.body.contains("For <strong>Orchard</strong>"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("<title>Appearance \u{2013} Orchard \u{2013} Bottleship</title>"),
        "{}",
        page.body
    );
    // The phone's site row and chips.
    assert!(page.body.contains("class=\"site-picker\""));
    assert!(page.body.contains("class=\"site-chips\""));
}

#[tokio::test]
async fn a_folded_group_is_remembered_for_that_admin_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut kit = server.co_admin(&admin, "Kit").await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    // Opened by Sam, so it stays open on a page for the main site.
    let saved = server
        .post(
            &mut admin,
            "/admin/sites/fold",
            &format!("site={orchard}&open=1"),
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT);
    let page = server.get(&mut admin, "/admin/look").await;
    let open: Vec<bool> = groups_of(menu_of(&page.body))
        .iter()
        .map(|tag| tag.contains(" open"))
        .collect();
    assert_eq!(open, [true, true]);
    let page = server.get(&mut kit, "/admin/look").await;
    let open: Vec<bool> = groups_of(menu_of(&page.body))
        .iter()
        .map(|tag| tag.contains(" open"))
        .collect();
    assert_eq!(open, [true, false]);
    // And folded again.
    server
        .post(
            &mut admin,
            "/admin/sites/fold",
            &format!("site={orchard}&open=0"),
        )
        .await;
    let page = server.get(&mut admin, "/admin/look").await;
    let open: Vec<bool> = groups_of(menu_of(&page.body))
        .iter()
        .map(|tag| tag.contains(" open"))
        .collect();
    assert_eq!(open, [true, false]);
    // A site that isn't there is not remembered, and nothing breaks.
    let nothing = server
        .post(&mut admin, "/admin/sites/fold", "site=99&open=1")
        .await;
    assert_eq!(nothing.status, StatusCode::NO_CONTENT);
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_site_folds").await, 1);
}

#[tokio::test]
async fn an_unknown_or_missing_site_means_the_main_site_never_an_error() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    for query in [
        "",
        "?site=",
        "?site=99",
        "?site=abc",
        "?site=-1",
        "?site=2x",
        "?site=1",
    ] {
        for path in [
            "/admin/look",
            "/admin/pages",
            "/admin/branding",
            "/admin/redirects",
            "/admin/landing",
            "/admin/dashboards",
            "/admin/announcements",
            "/admin/site",
        ] {
            let page = server.get(&mut admin, &format!("{path}{query}")).await;
            assert_eq!(page.status, StatusCode::OK, "{path}{query}");
            assert!(
                page.body.contains("For <strong>Bottleship</strong>"),
                "{path}{query}"
            );
        }
    }
}

#[tokio::test]
async fn editing_a_second_sites_look_leaves_the_first_alone() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    // The form keeps the site, and so does the redirect after it.
    let look = server
        .get(&mut admin, &format!("/admin/look?site={orchard}"))
        .await;
    assert!(
        look.body
            .contains(&format!("action=\"/admin/look/apply?site={orchard}\"")),
        "{}",
        look.body
    );
    let theme = look
        .body
        .split("name=\"apply_theme\" value=\"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap())
        .find(|theme| *theme != "standard")
        .unwrap()
        .to_string();
    let applied = server
        .upload(
            &mut admin,
            &format!("/admin/look/apply?site={orchard}"),
            &[
                Part::Text("theme", &theme),
                Part::Text("accent", "#7a3a00"),
                Part::Text("font", "literata"),
                Part::Text("corners", "small"),
            ],
        )
        .await;
    assert_eq!(applied.status, StatusCode::SEE_OTHER, "{}", applied.body);
    assert!(
        applied.location().contains(&format!("site={orchard}")),
        "{}",
        applied.location()
    );
    let themes: Vec<(i64, String)> = server
        .db
        .read(|db| {
            db.prepare(
                "SELECT hub_site_id, theme FROM site_looks WHERE id = 1 ORDER BY hub_site_id",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
        })
        .await
        .unwrap();
    assert!(
        themes
            .iter()
            .any(|(site, found)| *site == orchard && *found == theme),
        "{themes:?}"
    );
    assert!(
        !themes
            .iter()
            .any(|(site, found)| *site == 1 && *found == theme),
        "{themes:?}"
    );
    // And the live look of the main site is still the Default one.
    let live = server.auth.look().await.unwrap();
    assert_ne!(live.theme, theme);
    assert_eq!(
        server
            .auth
            .in_site(bottleship::hub_site::HubSiteId(orchard))
            .look()
            .await
            .unwrap()
            .theme,
        theme
    );
}

#[tokio::test]
async fn pages_and_the_rest_belong_to_the_chosen_site() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    // The same page name works on both sites.
    let main_page = server.make_page(&mut admin, "blank", "About").await;
    let made = server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=About",
        )
        .await;
    assert!(
        made.location().contains(&format!("site={orchard}")),
        "{}",
        made.location()
    );
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM pages WHERE hub_site_id = 2")
            .await,
        1
    );
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM pages WHERE hub_site_id = 1")
            .await,
        1
    );
    // The list for a site shows only its own; a page of another site is not
    // found through this one (the by-id rule).
    let list = server
        .get(&mut admin, &format!("/admin/pages?site={orchard}"))
        .await;
    assert!(list.body.contains("About"));
    let other = server
        .get(
            &mut admin,
            &format!("/admin/page?id={main_page}&site={orchard}"),
        )
        .await;
    assert_ne!(other.status, StatusCode::OK, "{}", other.body);
    // A redirect, a notice and a dashboard are the site's too.
    let done = server
        .post(
            &mut admin,
            &format!("/admin/redirects?site={orchard}"),
            "place=bottleship&from=/old&to=/new&kind=permanent",
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM redirects WHERE hub_site_id = 2")
            .await,
        1
    );
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM redirects WHERE hub_site_id = 1")
            .await,
        0
    );
    let board = server
        .post(
            &mut admin,
            &format!("/admin/dashboards?site={orchard}"),
            "add=1&name=Lab",
        )
        .await;
    assert_eq!(board.status, StatusCode::SEE_OTHER, "{}", board.body);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM dashboards WHERE hub_site_id = 2")
            .await,
        1
    );
    // Branding: the name and the tagline.
    let branded = server
        .post(
            &mut admin,
            &format!("/admin/branding?site={orchard}"),
            "site_name=Orchard&tagline=Hello",
        )
        .await;
    assert_eq!(branded.status, StatusCode::SEE_OTHER, "{}", branded.body);
    let names: Vec<(i64, String)> = server
        .db
        .read(|db| {
            db.prepare("SELECT hub_site_id, value FROM hub_site_settings WHERE key = 'site_name' ORDER BY hub_site_id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(names.last(), Some(&(2, "Orchard".to_string())));
    assert!(
        names
            .iter()
            .all(|(site, name)| *site != 1 || name == "Bottleship"),
        "{names:?}"
    );
    // The menu's name for it follows.
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM hub_sites WHERE name = 'Orchard'")
            .await,
        1
    );
}

#[tokio::test]
async fn adding_a_site_checks_the_name_and_the_domain() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute("INSERT INTO settings (key, value) VALUES ('caddy_domain', 'example.com')", [])?;
            db.execute("INSERT INTO sites (address, created_at, position) VALUES ('blog.example.org', 0, 1)", [])?;
            db.execute("INSERT INTO apps (name, address, upstream, created_at) VALUES ('Tv', 'tv.example.org', 'http://tv:80', 0)", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let form = server.get(&mut admin, "/admin/sites/new").await;
    assert_eq!(form.status, StatusCode::OK);
    for word in ["Name", "Domain", "Add site"] {
        assert!(form.body.contains(word), "{word}");
    }
    let tries: [(&str, &str, &str); 12] = [
        ("", "fine.org", "Enter a name for the site."),
        ("   ", "fine.org", "Enter a name for the site."),
        (&"x".repeat(61), "fine.org", "Use 60 characters or fewer."),
        (
            "Bottleship",
            "fine.org",
            "Another site already has this name",
        ),
        (
            "BOTTLESHIP",
            "fine.org",
            "Another site already has this name",
        ),
        ("Fine", "", "Enter a web address"),
        ("Fine", "nodots", "with a dot in it"),
        ("Fine", "bottleship.lan", "only works on your home network"),
        (
            "Fine",
            "blog.example.org",
            "A subdomain already uses this address",
        ),
        ("Fine", "tv.example.org", "An app already uses this address"),
        (
            "Fine",
            "example.com",
            "Bottleship or another site already uses",
        ),
        ("Fine", "shop.example.com", "subdomain of one of your sites"),
    ];
    for (name, domain, problem) in tries {
        let answer = server
            .post(
                &mut admin,
                "/admin/sites/new",
                &format!("name={}&domain={domain}", encoded(name)),
            )
            .await;
        assert_eq!(
            answer.status,
            StatusCode::OK,
            "{name}/{domain}: {}",
            answer.body
        );
        assert!(
            answer.body.contains(problem),
            "{name}/{domain}: {}",
            answer.body
        );
        assert!(answer.body.contains("aria-describedby"), "{name}/{domain}");
    }
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 1);
    // Good: the new site, its Details with "Not live yet", and a group in the menu.
    let id = server
        .add_site(&mut admin, "Orchard", "Orchard.EXAMPLE")
        .await;
    let details = server
        .get(&mut admin, &format!("/admin/site?site={id}&notice=added"))
        .await;
    assert!(details.body.contains("orchard.example"), "{}", details.body);
    assert!(details.body.contains("Not live yet"), "{}", details.body);
    assert_eq!(groups_of(menu_of(&details.body)).len(), 2);
    // Its domain is taken now, from every side.
    let again = server
        .post(
            &mut admin,
            "/admin/sites/new",
            "name=Other&domain=orchard.example",
        )
        .await;
    assert!(
        again
            .body
            .contains("Bottleship or another site already uses"),
        "{}",
        again.body
    );
    let site_on_it = server
        .db
        .call(|db| {
            bottleship::addresses::in_use(
                db,
                "orchard.example",
                bottleship::addresses::Saving::Website,
            )
        })
        .await
        .unwrap();
    assert_eq!(site_on_it, Some(bottleship::addresses::InUse::Bottleship));
    // A new site starts with the Default look, no pages and an empty homepage.
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM pages WHERE hub_site_id = 2")
            .await,
        0
    );
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM site_looks WHERE hub_site_id = 2")
            .await,
        0
    );
    let live = server
        .auth
        .in_site(bottleship::hub_site::HubSiteId(id))
        .look()
        .await
        .unwrap();
    assert_eq!(live.theme, "standard");
    let home = server
        .get(&mut admin, &format!("/admin/landing?site={id}"))
        .await;
    assert_eq!(home.status, StatusCode::OK);
}

#[tokio::test]
async fn the_cloudflare_words_say_how_another_sites_record_is_made() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let without = server.get(&mut admin, "/admin/sites/new").await;
    assert!(without.body.contains("where you bought the domain"));
    assert!(!without.body.contains("Its DNS record"));
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE cloudflare SET token = x'0102', zone_name = 'family.example' WHERE id = 1",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let with = server.get(&mut admin, "/admin/sites/new").await;
    assert!(with.body.contains("Its DNS record"), "{}", with.body);
    assert!(
        with.body.contains("Cloudflare here manages family.example"),
        "{}",
        with.body
    );
    // Adding a site never makes a record by itself: the new name waits to
    // be agreed to on the Cloudflare page, like any other.
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM cloudflare_records")
            .await,
        0
    );
}

#[tokio::test]
async fn a_member_cannot_add_rename_or_remove_a_site_and_a_co_admin_can_with_the_admin_told() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut member = server.member(&mut admin, "Robin").await;
    for path in ["/admin/sites/new", "/admin/site", "/admin/site/remove"] {
        let page = server.get(&mut member, path).await;
        assert_eq!(page.status, StatusCode::FORBIDDEN, "{path}");
        assert!(!page.body.contains("settings-menu"), "{path}");
    }
    for (path, form) in [
        ("/admin/sites/new", "name=Mine&domain=mine.org"),
        ("/admin/site", "name=Mine"),
        ("/admin/site/remove", ""),
        ("/admin/sites/fold", "site=1&open=1"),
    ] {
        let sent = server.post(&mut member, path, form).await;
        assert_eq!(sent.status, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 1);
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_site_folds").await, 0);

    // The Admin adds: nobody is told.
    let own = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM event_outbox WHERE kind = 'co_admin_action'")
            .await,
        0
    );
    // A Co-Admin adds, renames and removes: allowed, logged, and the Admin is told each time.
    server.co_admin(&admin, "Kit").await;
    let mut kit = server.signed_in_two_step("Kit", ROBIN_PASSWORD).await;
    let theirs = server.add_site(&mut kit, "Cats", "cats.org").await;
    let renamed = server
        .post(
            &mut kit,
            &format!("/admin/site?site={theirs}"),
            "name=Cats+too",
        )
        .await;
    assert_eq!(renamed.status, StatusCode::SEE_OTHER, "{}", renamed.body);
    let gone = server
        .post(&mut kit, &format!("/admin/site/remove?site={theirs}"), "")
        .await;
    assert_eq!(gone.status, StatusCode::SEE_OTHER, "{}", gone.body);
    let told: Vec<String> = server
        .db
        .read(|db| {
            db.prepare(
                "SELECT subject FROM event_outbox WHERE kind = 'co_admin_action' ORDER BY id",
            )?
            .query_map([], |row| row.get(0))?
            .collect()
        })
        .await
        .unwrap();
    assert_eq!(
        told,
        [
            "Kit changed the sites (added a site). See the activity log.",
            "Kit changed the sites (renamed a site). See the activity log.",
            "Kit changed the sites (removed a site). See the activity log.",
        ]
    );
    let logged = server
        .count("SELECT COUNT(*) FROM activity WHERE subject = 'sites' AND actor_name = 'Kit'")
        .await;
    assert_eq!(logged, 3);
    // The Admin's own site is still there.
    assert_eq!(own, 2);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM hub_sites WHERE id = 2")
            .await,
        1
    );
}

#[tokio::test]
async fn adding_and_removing_need_the_same_origin_and_confirming_it_is_you() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // A form from another website is refused.
    let host = server.home_or_online();
    let cross = server
        .send(
            &mut admin,
            Method::POST,
            host,
            "/admin/sites/new",
            &[("sec-fetch-site", "cross-site")],
            b"name=Evil&domain=evil.org".to_vec(),
        )
        .await;
    assert_eq!(cross.status, StatusCode::FORBIDDEN);
    let none = server
        .send(
            &mut admin,
            Method::POST,
            host,
            "/admin/sites/new",
            &[],
            b"name=Evil&domain=evil.org".to_vec(),
        )
        .await;
    assert_eq!(none.status, StatusCode::FORBIDDEN);
    let fold = server
        .send(
            &mut admin,
            Method::POST,
            host,
            "/admin/sites/fold",
            &[("sec-fetch-site", "cross-site")],
            b"site=1&open=1".to_vec(),
        )
        .await;
    assert_eq!(fold.status, StatusCode::FORBIDDEN);
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 1);
    // An old confirmation (a sign-in long ago) asks for the password again,
    // with the form riding along in hidden fields, and saves nothing yet.
    server
        .db
        .call(|db| {
            db.execute("UPDATE sessions SET confirmed_at = 0, created_at = 0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let asked = server
        .post(
            &mut admin,
            "/admin/sites/new",
            "name=Orchard&domain=orchard.example",
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    assert!(asked.body.contains("confirm_it_is_you"), "{}", asked.body);
    assert!(
        asked.body.contains("value=\"orchard.example\""),
        "{}",
        asked.body
    );
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 1);
    let done = server
        .post(
            &mut admin,
            "/admin/sites/new",
            &format!(
                "name=Orchard&domain=orchard.example&confirm_it_is_you={}",
                encoded(PASSWORD)
            ),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 2);
}

#[tokio::test]
async fn removing_a_site_deletes_only_its_own_rows_after_listing_them() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    // Things on both sites.
    server.make_page(&mut admin, "blank", "Mine").await;
    server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=Theirs",
        )
        .await;
    server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=Theirs+two",
        )
        .await;
    server
        .post(&mut admin, "/admin/dashboards", "add=1&name=Mine")
        .await;
    server
        .post(
            &mut admin,
            &format!("/admin/dashboards?site={orchard}"),
            "add=1&name=Theirs",
        )
        .await;
    server
        .post(
            &mut admin,
            &format!("/admin/redirects?site={orchard}"),
            "place=bottleship&from=/a&to=/b&kind=permanent",
        )
        .await;
    server
        .post(
            &mut admin,
            "/admin/redirects",
            "place=bottleship&from=/c&to=/d&kind=permanent",
        )
        .await;
    server
        .db
        .call(|db| {
            db.execute("INSERT INTO sites (address, created_at, position, hub_site_id) VALUES ('blog.orchard.example', 0, 1, 2)", [])?;
            db.execute("INSERT INTO sites (address, created_at, position, hub_site_id) VALUES ('blog.example.org', 0, 2, 1)", [])?;
            db.execute("INSERT INTO apps (name, address, upstream, created_at, hub_site_id) VALUES ('Tv', 'tv.orchard.example', 'http://tv:80', 0, 2)", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let before_main: i64 = server
        .count("SELECT (SELECT COUNT(*) FROM pages WHERE hub_site_id = 1) * 1000 + (SELECT COUNT(*) FROM dashboards WHERE hub_site_id = 1) * 100 + (SELECT COUNT(*) FROM redirects WHERE hub_site_id = 1) * 10 + (SELECT COUNT(*) FROM sites WHERE hub_site_id = 1)")
        .await;

    let ask = server
        .get(&mut admin, &format!("/admin/site/remove?site={orchard}"))
        .await;
    assert_eq!(ask.status, StatusCode::OK);
    for line in [
        "Orchard",
        "2 pages",
        "1 dashboard",
        "1 subdomain",
        "1 app",
        "0 messages in the Inbox",
    ] {
        assert!(ask.body.contains(line), "{line}: {}", ask.body);
    }
    // Asking changes nothing.
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 2);
    // The main site can't be removed, by either path.
    let main_ask = server.get(&mut admin, "/admin/site/remove").await;
    assert_eq!(main_ask.status, StatusCode::SEE_OTHER);
    let main_do = server.post(&mut admin, "/admin/site/remove", "").await;
    assert_eq!(main_do.status, StatusCode::SEE_OTHER);
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 2);
    // Removing: everything of the site goes; the main site's rows stay.
    let done = server
        .post(
            &mut admin,
            &format!("/admin/site/remove?site={orchard}"),
            "",
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    for table in [
        "pages",
        "dashboards",
        "redirects",
        "sites",
        "apps",
        "sidebar_items",
        "announcements",
        "home_versions",
        "contact_messages",
    ] {
        let left: i64 = server
            .db
            .read(move |db| {
                db.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE hub_site_id = 2"),
                    [],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(left, 0, "{table}");
    }
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM hub_site_settings WHERE hub_site_id = 2")
            .await,
        0
    );
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 1);
    let after_main: i64 = server
        .count("SELECT (SELECT COUNT(*) FROM pages WHERE hub_site_id = 1) * 1000 + (SELECT COUNT(*) FROM dashboards WHERE hub_site_id = 1) * 100 + (SELECT COUNT(*) FROM redirects WHERE hub_site_id = 1) * 10 + (SELECT COUNT(*) FROM sites WHERE hub_site_id = 1)")
        .await;
    assert_eq!(before_main, after_main);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM sites WHERE address = 'blog.example.org'")
            .await,
        1
    );
    // The site's address is free again, and the menu is back to one site.
    let page = server.get(&mut admin, "/admin/look").await;
    assert!(groups_of(menu_of(&page.body)).is_empty());
}

#[tokio::test]
async fn one_site_pages_are_as_before_apart_from_the_group_label() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for path in [
        "/admin",
        "/admin/look",
        "/admin/pages",
        "/admin/branding",
        "/admin/redirects",
        "/admin/landing",
        "/admin/dashboards",
        "/admin/announcements",
    ] {
        let page = server.get(&mut admin, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        // No address on these pages carries a site number, and nothing says
        // which site it is for.
        assert!(!page.body.contains("site="), "{path}");
        assert!(!page.body.contains("site-for"), "{path}");
        assert!(!page.body.contains("<details class=\"site-group"), "{path}");
    }
    // The overview's group is the site's name instead of "Site".
    let overview = server.get(&mut admin, "/admin").await;
    assert!(
        overview.body.contains("<h3>Bottleship</h3>"),
        "{}",
        overview.body
    );
}

#[tokio::test]
async fn the_overview_lists_each_site_as_a_card_with_its_status() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    let overview = server.get(&mut admin, "/admin").await;
    assert!(
        overview.body.contains("orchard.example"),
        "{}",
        overview.body
    );
    assert!(overview.body.contains("Not live yet"), "{}", overview.body);
    assert!(
        overview.body.contains("/admin/look?site=2"),
        "{}",
        overview.body
    );
    assert!(
        overview.body.contains("/admin/look?site=1"),
        "{}",
        overview.body
    );
}

#[tokio::test]
async fn removing_a_site_needs_two_factor_because_its_apps_go_too() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    let refused = server
        .post(
            &mut admin,
            &format!("/admin/site/remove?site={orchard}"),
            "",
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert_eq!(server.count("SELECT COUNT(*) FROM hub_sites").await, 2);
}

#[tokio::test]
async fn saving_the_homepage_on_a_second_site_leaves_the_main_sites_alone() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    server
        .post(&mut admin, "/admin/dashboards?site=1", "add=1&name=Mine")
        .await;
    let main_board = server
        .count("SELECT id FROM dashboards WHERE hub_site_id = 1")
        .await;
    server
        .post(
            &mut admin,
            &format!("/admin/dashboards?site={orchard}"),
            "add=1&name=Theirs",
        )
        .await;
    let their_board = server
        .count("SELECT id FROM dashboards WHERE hub_site_id = 2")
        .await;
    let saved = server
        .post(
            &mut admin,
            &format!("/admin/landing?site={orchard}"),
            &format!("home_welcome=Hello+there&home_admins=dashboard:{main_board}&home_users=dashboard:{their_board}"),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    let rows: Vec<(i64, String, String)> = server
        .db
        .read(|db| {
            db.prepare("SELECT hub_site_id, key, value FROM hub_site_settings WHERE key LIKE 'home_%' ORDER BY hub_site_id, key")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect()
        })
        .await
        .unwrap();
    // Nothing of the main site changed.
    assert!(
        rows.iter()
            .filter(|(site, _, _)| *site == 1)
            .all(|(_, key, value)| key != "home_welcome" || value.is_empty()),
        "{rows:?}"
    );
    assert!(
        !rows
            .iter()
            .any(|(site, _, value)| *site == 1 && value.contains("Hello")),
        "{rows:?}"
    );
    let value = |site: i64, key: &str| {
        rows.iter()
            .find(|(s, k, _)| *s == site && k == key)
            .map(|(_, _, v)| v.clone())
    };
    assert_eq!(value(2, "home_welcome").as_deref(), Some("Hello there"));
    // The other site's dashboard is refused (back to the default); its own works.
    assert_ne!(
        value(2, "home_admins"),
        Some(format!("dashboard:{main_board}"))
    );
    assert_eq!(
        value(2, "home_users"),
        Some(format!("dashboard:{their_board}"))
    );
    assert_ne!(
        value(1, "home_users"),
        Some(format!("dashboard:{their_board}"))
    );
}

#[tokio::test]
async fn viewing_a_second_sites_menu_page_fills_only_its_own_items() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    server.make_page(&mut admin, "blank", "Mine").await;
    server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=Theirs",
        )
        .await;
    server
        .db
        .call(|db| {
            db.execute("UPDATE pages SET draft = 0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let page = server
        .get(&mut admin, &format!("/admin/pages/menu?site={orchard}"))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    let items: Vec<(i64, i64)> = server
        .db
        .read(|db| {
            db.prepare("SELECT hub_site_id, target FROM sidebar_items WHERE kind = 'page' ORDER BY hub_site_id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
        .unwrap();
    let theirs: i64 = server
        .count("SELECT id FROM pages WHERE hub_site_id = 2")
        .await;
    assert_eq!(items, [(2, theirs)], "{items:?}");
}

#[tokio::test]
async fn a_tile_of_another_site_is_not_found_through_this_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    server
        .post(&mut admin, "/admin/dashboards", "add=1&name=Mine")
        .await;
    server
        .db
        .call(|db| {
            db.execute("INSERT INTO tiles (dashboard_id, kind, title) SELECT id, 'link', 'Wiki' FROM dashboards", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let tile = bottleship::dashboards::TileId::new(server.count("SELECT id FROM tiles").await);
    let who = server.session_of(&admin).await;
    let boards =
        || bottleship::dashboards::Dashboards::new(server.db.clone(), server.auth.widget_sealer());
    assert!(boards().tile_title(&who, tile).await.unwrap().is_some());
    assert!(boards().tile_kind(&who, tile).await.unwrap().is_some());
    let other = boards().in_site(bottleship::hub_site::HubSiteId(orchard));
    assert!(other.tile_title(&who, tile).await.unwrap().is_none());
    assert!(other.tile_kind(&who, tile).await.unwrap().is_none());
    let set = other
        .set_tile_icon(&who, tile, Some("house"))
        .await
        .unwrap();
    assert!(set.is_err());
    let icon: Option<String> = server
        .db
        .read(|db| db.query_row("SELECT icon FROM tiles", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(icon, None);
}

#[tokio::test]
async fn branding_cannot_give_a_site_a_name_another_site_has() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    for name in ["Bottleship", "bottleship"] {
        let refused = server
            .post(
                &mut admin,
                &format!("/admin/branding?site={orchard}"),
                &format!("site_name={name}&tagline="),
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
        assert!(
            refused.body.contains("Another site already has this name"),
            "{}",
            refused.body
        );
    }
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM hub_sites WHERE name = 'Orchard'")
            .await,
        1
    );
    let renamed = server
        .post(
            &mut admin,
            &format!("/admin/branding?site={orchard}"),
            "site_name=Orchard&tagline=",
        )
        .await;
    assert_eq!(renamed.status, StatusCode::SEE_OTHER, "{}", renamed.body);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM hub_sites WHERE name = 'Orchard'")
            .await,
        1
    );
}

#[tokio::test]
async fn a_new_domain_may_not_nest_with_an_address_in_either_direction() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute("INSERT INTO apps (name, address, upstream, created_at) VALUES ('Tv', 'tv.deep.example.org', 'http://tv:80', 0)", [])?;
            db.execute("INSERT INTO sites (address, created_at, position) VALUES ('blog.cats.net', 0, 1)", [])?;
            Ok(())
        })
        .await
        .unwrap();
    for (domain, problem) in [
        ("example.org", "Addresses you already use sit under"),
        ("deep.example.org", "Addresses you already use sit under"),
        ("cats.net", "Addresses you already use sit under"),
        ("x.tv.deep.example.org", "subdomain of one of your sites"),
        ("a.blog.cats.net", "subdomain of one of your sites"),
    ] {
        let answer = server
            .post(
                &mut admin,
                "/admin/sites/new",
                &format!("name=Fine&domain={domain}"),
            )
            .await;
        assert_eq!(answer.status, StatusCode::OK, "{domain}");
        assert!(answer.body.contains(problem), "{domain}: {}", answer.body);
    }
    // A side-by-side domain is fine.
    server
        .add_site(&mut admin, "Fine", "other.example.org")
        .await;
}

#[tokio::test]
async fn only_a_sites_own_pages_read_the_site_number() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    for path in [
        "/admin/users?site=2",
        "/admin/sites/new?site=2",
        "/admin?site=2",
    ] {
        let page = server.get(&mut admin, path).await;
        let open: Vec<bool> = groups_of(menu_of(&page.body))
            .iter()
            .map(|tag| tag.contains(" open"))
            .collect();
        assert_eq!(open, [true, false], "{path}");
    }
}

// ----- step 48c: each site answers at its own domain ------------------------

const ORCHARD: &str = "orchard.example";

/// Two sites, each with a public page called About (different words), and
/// Bottleship online at example.com.
async fn two_sites_online() -> (Server, Browser, i64) {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server.add_site(&mut admin, "Orchard", ORCHARD).await;
    server.make_page(&mut admin, "blank", "About").await;
    let made = server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=About",
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    // A redirect on the second site only.
    let done = server
        .post(
            &mut admin,
            &format!("/admin/redirects?site={orchard}"),
            "place=bottleship&from=/old&to=/new&kind=permanent",
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE pages SET visibility = 'everyone', draft = 0,
                     title = CASE hub_site_id WHEN 1 THEN 'Main about' ELSE 'Orchard about' END",
                [],
            )?;
            db.execute(
                "UPDATE hub_site_settings SET value = 'Orchard Club'
                 WHERE hub_site_id = 2 AND key = 'site_name'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    server.go_online().await;
    (server, admin, orchard)
}

async fn slug_of(server: &Server, site: i64) -> String {
    server
        .db
        .read(move |db| {
            db.query_row(
                "SELECT slug FROM pages WHERE hub_site_id = ?1",
                [site],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn each_domain_shows_its_own_sites_pages_and_name() {
    let (server, _admin, orchard) = two_sites_online().await;
    let main_slug = slug_of(&server, 1).await;
    let orchard_slug = slug_of(&server, orchard).await;
    let mut visitor = Browser::default();
    let there = server
        .get_at(&mut visitor, ORCHARD, &format!("/p/{orchard_slug}"))
        .await;
    assert_eq!(there.status, StatusCode::OK, "{}", there.body);
    assert!(there.body.contains("Orchard about"), "{}", there.body);
    assert!(there.body.contains("Orchard Club"), "{}", there.body);
    assert!(!there.body.contains("Main about"));
    // Its homepage wears its own name too.
    let front = server.get_at(&mut visitor, ORCHARD, "/").await;
    assert_eq!(
        front.status,
        StatusCode::OK,
        "{:?}",
        front.headers.get("location")
    );
    assert!(front.body.contains("Orchard Club"), "{}", front.body);
    // The main site's page is not found through the other domain, and the
    // other way round.
    if main_slug != orchard_slug {
        let crossed = server
            .get_at(&mut visitor, ORCHARD, &format!("/p/{main_slug}"))
            .await;
        assert_eq!(crossed.status, StatusCode::NOT_FOUND, "{}", crossed.body);
    }
    let main = server
        .get_at(&mut visitor, ONLINE, &format!("/p/{main_slug}"))
        .await;
    assert_eq!(main.status, StatusCode::OK, "{}", main.body);
    assert!(main.body.contains("Main about"));
    assert!(!main.body.contains("Orchard Club"));
    if main_slug != orchard_slug {
        let crossed = server
            .get_at(&mut visitor, ONLINE, &format!("/p/{orchard_slug}"))
            .await;
        assert_eq!(crossed.status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn an_unknown_name_is_refused_online_and_home_is_always_the_main_site() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server.add_site(&mut admin, "Orchard", ORCHARD).await;
    // At home, by any name, it is the main site, as before.
    let mut visitor = Browser::default();
    let home = server.get_at(&mut visitor, ORCHARD, "/").await;
    assert_ne!(home.status, StatusCode::MISDIRECTED_REQUEST);
    assert!(!home.body.contains("Orchard"), "{}", home.body);
    server.go_online().await;
    let unknown = server.get_at(&mut visitor, "nobody.example", "/").await;
    assert_eq!(unknown.status, StatusCode::MISDIRECTED_REQUEST);
    // A name that only starts or ends like a site's is not that site.
    for near in ["www.orchard.example", "orchard.example.evil.example"] {
        let answer = server.get_at(&mut visitor, near, "/").await;
        assert_eq!(answer.status, StatusCode::MISDIRECTED_REQUEST, "{near}");
    }
    let known = server.get_at(&mut visitor, ORCHARD, "/").await;
    assert_ne!(
        known.status,
        StatusCode::MISDIRECTED_REQUEST,
        "{}",
        known.body
    );
    let _ = orchard;
}

#[tokio::test]
async fn signing_in_accounts_and_settings_are_only_on_the_main_domain() {
    let (server, admin, _orchard) = two_sites_online().await;
    // Even a browser that sends the admin's sign-in cookie to the other
    // domain gets nothing from it there.
    let mut leaked = Browser::default();
    if let Some(cookie) = admin.cookies.get(BOTTLESHIP) {
        leaked.cookies.insert(ORCHARD.to_string(), cookie.clone());
    }
    // Signing in there starts the hop through the main domain (48d).
    let hop = server.get_at(&mut leaked, ORCHARD, "/login").await;
    assert_eq!(hop.status, StatusCode::SEE_OTHER);
    assert!(
        hop.location()
            .starts_with("https://example.com/sites/hub-enter?site=2&"),
        "{}",
        hop.location()
    );
    for path in ["/account", "/admin", "/admin/look", "/join", "/sites"] {
        let answer = server.get_at(&mut leaked, ORCHARD, path).await;
        assert_eq!(
            answer.status,
            StatusCode::SEE_OTHER,
            "{path}: {}",
            answer.body
        );
        assert_eq!(
            answer.location(),
            format!("https://{ONLINE}{path}"),
            "{path}"
        );
    }
    for path in [
        "/setup",
        "/healthz",
        "/api/sites/blog/upload",
        "/email/confirm",
    ] {
        let answer = server.get_at(&mut leaked, ORCHARD, path).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
    }
    let posted = server
        .send(
            &mut leaked,
            Method::POST,
            ORCHARD,
            "/login",
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("origin", "https://orchard.example"),
            ],
            b"username=Sam&password=x".to_vec(),
        )
        .await;
    assert_eq!(posted.status, StatusCode::NOT_FOUND);
    // The homepage there is for visitors: no admin frame.
    let home = server.get_at(&mut leaked, ORCHARD, "/").await;
    assert!(!home.body.contains("settings-menu"), "{}", home.body);
}

#[tokio::test]
async fn robots_and_the_sitemap_name_the_sites_own_domain() {
    let (server, _admin, orchard) = two_sites_online().await;
    let orchard_slug = slug_of(&server, orchard).await;
    let mut visitor = Browser::default();
    let robots = server.get_at(&mut visitor, ORCHARD, "/robots.txt").await;
    assert!(
        robots
            .body
            .contains("Sitemap: https://orchard.example/sitemap.xml"),
        "{}",
        robots.body
    );
    // A forged Host can't change it: the domain is the stored one.
    let map = server.get_at(&mut visitor, ORCHARD, "/sitemap.xml").await;
    assert_eq!(map.status, StatusCode::OK, "{}", map.body);
    assert!(
        map.body
            .contains(&format!("https://orchard.example/p/{orchard_slug}")),
        "{}",
        map.body
    );
    assert!(!map.body.contains("/login"), "{}", map.body);
    assert!(!map.body.contains(ONLINE), "{}", map.body);
    let main_map = server.get_at(&mut visitor, ONLINE, "/sitemap.xml").await;
    assert!(main_map.body.contains("https://example.com/login"));
    assert!(!main_map.body.contains(ORCHARD));
}

#[tokio::test]
async fn a_redirect_works_only_on_its_own_sites_domain() {
    let (server, _admin, _orchard) = two_sites_online().await;
    let mut visitor = Browser::default();
    let there = server.get_at(&mut visitor, ORCHARD, "/old").await;
    assert_eq!(
        there.status,
        StatusCode::MOVED_PERMANENTLY,
        "{}",
        there.body
    );
    let main = server.get_at(&mut visitor, ONLINE, "/old").await;
    assert_ne!(main.status, StatusCode::MOVED_PERMANENTLY);
}

// ----- step 48d: signing in on another site's domain ------------------------

/// The address part of a whole `https://host/path` link.
fn path_of(link: &str, host: &str) -> String {
    link.strip_prefix(&format!("https://{host}"))
        .unwrap_or_else(|| panic!("{link} is not on {host}"))
        .to_string()
}

/// Two sites online, the second site's page only for signed-in people.
async fn two_sites_with_a_members_page() -> Server {
    let (server, _admin, _orchard) = two_sites_online().await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE pages SET visibility = 'signed_in' WHERE hub_site_id = 2",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    server
}

#[tokio::test]
async fn signing_in_on_another_domain_goes_through_the_main_one_and_back() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server.add_site(&mut admin, "Orchard", ORCHARD).await;
    let made = server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=Members",
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE pages SET visibility = 'signed_in', draft = 0, title = 'Members only'
                 WHERE hub_site_id = 2",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    server.member(&mut admin, "Robin").await;
    let slug = slug_of(&server, orchard).await;
    server.go_online().await;
    let mut robin = server.signed_in("Robin", ROBIN_PASSWORD).await;
    let page = format!("/p/{slug}");

    // Not signed in there: the page isn't shown.
    // Not signed in there: sent to sign in, which starts the hop.
    let before = server.get_at(&mut robin, ORCHARD, &page).await;
    assert_eq!(before.status, StatusCode::SEE_OTHER, "{}", before.body);
    assert!(
        before.location().starts_with("/login"),
        "{}",
        before.location()
    );

    // 1. Sign in on orchard.example: to the main domain, with a mark.
    let hop = server
        .get_at(&mut robin, ORCHARD, &format!("/login?next={page}"))
        .await;
    assert_eq!(hop.status, StatusCode::SEE_OTHER, "{}", hop.body);
    assert!(hop.header("set-cookie").contains("bottleship_bind"));
    let enter = path_of(hop.location(), ONLINE);
    assert!(enter.starts_with("/sites/hub-enter?site=2&"), "{enter}");

    // A background request from another site gets nothing.
    let quiet = server
        .send(
            &mut robin,
            Method::GET,
            ONLINE,
            &enter,
            &[("sec-fetch-mode", "cors")],
            Vec::new(),
        )
        .await;
    assert_eq!(quiet.status, StatusCode::NOT_FOUND);

    // 2. The main domain gives a ticket for this browser and moves on.
    let given = server
        .send(
            &mut robin,
            Method::GET,
            ONLINE,
            &enter,
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    assert_eq!(given.status, StatusCode::OK, "{}", given.body);
    assert_eq!(given.header("cache-control"), "no-store");
    let refresh = given.header("refresh").to_string();
    let link = refresh.trim_start_matches("0;url=");
    let swap = path_of(link, ORCHARD);
    assert!(swap.starts_with("/.bottleship/pass?ticket="), "{swap}");

    // Someone else's browser (no value) can't use the ticket.
    let mut thief = Browser::default();
    let stolen = server.get_at(&mut thief, ORCHARD, &swap).await;
    assert_eq!(stolen.status, StatusCode::FORBIDDEN);

    // 3. Swapped for this domain's own pass, then on to the page.
    let swapped = server.get_at(&mut robin, ORCHARD, &swap).await;
    assert_eq!(swapped.status, StatusCode::SEE_OTHER, "{}", swapped.body);
    assert_eq!(swapped.location(), page);
    let cookie = swapped.header("set-cookie");
    assert!(
        cookie.starts_with("__Host-bottleship_hub_pass="),
        "{cookie}"
    );
    assert!(
        cookie.contains("HttpOnly") && cookie.contains("Secure"),
        "{cookie}"
    );
    let shown = server.get_at(&mut robin, ORCHARD, &page).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert!(shown.body.contains("Members only"));
    // Still no Settings there.
    let admin_there = server.get_at(&mut robin, ORCHARD, "/account").await;
    assert_eq!(admin_there.status, StatusCode::SEE_OTHER);

    // The ticket again: refused, and the pass it gave is cancelled.
    let again = server.get_at(&mut robin, ORCHARD, &swap).await;
    assert_eq!(again.status, StatusCode::SEE_OTHER);
    assert!(again.location().starts_with("https://example.com/"));
    let after_replay = server.get_at(&mut robin, ORCHARD, &page).await;
    assert_eq!(after_replay.status, StatusCode::SEE_OTHER);
    assert!(after_replay.location().starts_with("/login"));
}

#[tokio::test]
async fn signing_out_on_the_main_domain_ends_the_pass_on_another() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server.add_site(&mut admin, "Orchard", ORCHARD).await;
    server.member(&mut admin, "Robin").await;
    let _ = orchard;
    server.go_online().await;
    let mut robin = server.signed_in("Robin", ROBIN_PASSWORD).await;
    let hop = server.get_at(&mut robin, ORCHARD, "/login").await;
    let enter = path_of(hop.location(), ONLINE);
    let given = server
        .send(
            &mut robin,
            Method::GET,
            ONLINE,
            &enter,
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    let swap = path_of(
        given.header("refresh").trim_start_matches("0;url="),
        ORCHARD,
    );
    let swapped = server.get_at(&mut robin, ORCHARD, &swap).await;
    assert!(
        swapped
            .header("set-cookie")
            .starts_with("__Host-bottleship_hub_pass=")
    );
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM hub_site_passes WHERE kind = 'pass'")
            .await,
        1
    );
    let out = server.post(&mut robin, "/logout", "").await;
    assert_eq!(out.status, StatusCode::SEE_OTHER, "{}", out.body);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM hub_site_passes WHERE kind = 'pass'")
            .await,
        0
    );
}

#[tokio::test]
async fn the_main_domain_gives_no_ticket_without_a_mark_or_for_the_main_site() {
    let server = two_sites_with_a_members_page().await;
    let mut visitor = Browser::default();
    for asked in [
        "/sites/hub-enter?site=2&path=/",
        "/sites/hub-enter?site=1&path=/&bind=00",
        "/sites/hub-enter?site=99&path=/",
    ] {
        let answer = server
            .send(
                &mut visitor,
                Method::GET,
                ONLINE,
                asked,
                &[("sec-fetch-mode", "navigate")],
                Vec::new(),
            )
            .await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{asked}");
    }
    assert_eq!(
        server.count("SELECT COUNT(*) FROM hub_site_passes").await,
        0
    );
}

#[tokio::test]
async fn page_access_and_the_not_found_page_are_each_sites_own() {
    // #182: Users > Page access and the "page not found" choice work on the
    // chosen site, not always the main one.
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    let made = server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=Lost",
        )
        .await;
    let id: String = made
        .location()
        .trim_start_matches("/admin/page?id=")
        .split('&')
        .next()
        .unwrap()
        .to_string();
    // The main site's page access doesn't list it; the site's does, with
    // a way to each site.
    let main = server.get(&mut admin, "/admin/users/access").await;
    assert!(!main.body.contains(">Lost<"), "{}", main.body);
    assert!(
        main.body
            .contains(&format!("/admin/users/access?site={orchard}"))
    );
    let theirs = server
        .get(&mut admin, &format!("/admin/users/access?site={orchard}"))
        .await;
    assert!(theirs.body.contains("Lost"), "{}", theirs.body);
    // Opened to everyone there, then chosen as that site's not-found page.
    let opened = server
        .post(
            &mut admin,
            &format!("/admin/users/access?site={orchard}"),
            &format!("kind=page&id={id}&access=everyone&open_ok=1"),
        )
        .await;
    assert_eq!(opened.status, StatusCode::SEE_OTHER, "{}", opened.body);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM pages WHERE hub_site_id = 2 AND visibility = 'everyone'")
            .await,
        1
    );
    let pages = server
        .get(&mut admin, &format!("/admin/pages?site={orchard}"))
        .await;
    assert!(pages.body.contains("not-found-heading"), "{}", pages.body);
    let chosen = server
        .post(
            &mut admin,
            &format!("/admin/settings/not-found?site={orchard}"),
            &format!("not_found_page={id}"),
        )
        .await;
    assert_eq!(chosen.status, StatusCode::SEE_OTHER, "{}", chosen.body);
    assert!(
        chosen.location().contains(&format!("site={orchard}")),
        "{}",
        chosen.location()
    );
}

/// Board forms name a board or item by number, but only this site's own
/// count: another site's board is as good as missing, and stays unchanged.
#[tokio::test]
async fn board_forms_refuse_another_sites_board_and_leave_it_unchanged() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server
        .add_site(&mut admin, "Orchard", "orchard.example")
        .await;
    server
        .post(&mut admin, "/admin/dashboards?site=1", "add=1&name=Mine")
        .await;
    let main_board = server
        .count("SELECT id FROM dashboards WHERE hub_site_id = 1")
        .await;
    let changes = server
        .count("SELECT changes FROM dashboards WHERE hub_site_id = 1")
        .await;
    let tab = server
        .count("SELECT id FROM board_sections WHERE kind = 'tab'")
        .await;

    // Adding a tab to the main site's board through the other site: refused.
    let refused = server
        .post(
            &mut admin,
            &format!("/admin/board/edit?site={orchard}"),
            &format!("do=tab&board={main_board}&changes={changes}&name=Intruder"),
        )
        .await;
    assert_eq!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
    assert!(
        refused.location().contains("edit_notice=bad"),
        "{}",
        refused.location()
    );
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM board_sections WHERE name = 'Intruder'")
            .await,
        0
    );
    assert_eq!(
        server
            .count("SELECT changes FROM dashboards WHERE hub_site_id = 1")
            .await,
        changes
    );

    // The same form on its own site works (so the refusal was the site).
    let added = server
        .post(
            &mut admin,
            "/admin/board/edit?site=1",
            &format!(
                "do=item&board={main_board}&changes={changes}&tab={tab}&kind=clock&title=Kitchen"
            ),
        )
        .await;
    assert!(
        added.location().starts_with("/admin/board/item?id="),
        "{}",
        added.location()
    );
    let tile = added
        .location()
        .trim_start_matches("/admin/board/item?id=")
        .to_string();

    // The item's settings, seen and saved through the other site: not found.
    let seen = server
        .get(
            &mut admin,
            &format!("/admin/board/item?id={tile}&site={orchard}"),
        )
        .await;
    assert_eq!(seen.status, StatusCode::SEE_OTHER, "{}", seen.body);
    assert!(
        seen.location().starts_with("/admin/dashboards"),
        "{}",
        seen.location()
    );
    let saved = server
        .post(
            &mut admin,
            &format!("/admin/board/item?site={orchard}"),
            &format!("id={tile}&title=Hacked"),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM tiles WHERE title = 'Hacked'")
            .await,
        0
    );
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM tiles WHERE title = 'Kitchen'")
            .await,
        1
    );

    // The board's look, the same.
    let seen = server
        .get(
            &mut admin,
            &format!("/admin/board/settings?id={main_board}&site={orchard}"),
        )
        .await;
    assert_eq!(seen.status, StatusCode::SEE_OTHER, "{}", seen.body);
    let saved = server
        .post(
            &mut admin,
            &format!("/admin/board/settings?site={orchard}"),
            &format!("id={main_board}&page_title=Hacked&opacity=100"),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    assert_eq!(
        server
            .count("SELECT COUNT(*) FROM dashboards WHERE page_title = 'Hacked'")
            .await,
        0
    );
}

/// A board's stylesheet is served on another site's own domain, as its page
/// is (an unknown board there is just not found, not sent to the main site).
#[tokio::test]
async fn a_boards_stylesheet_is_answered_on_another_sites_domain() {
    let (server, _admin, _orchard) = two_sites_online().await;
    let mut visitor = Browser::default();
    let css = server
        .get_at(&mut visitor, ORCHARD, "/dashboard/board.css?id=9999")
        .await;
    assert_eq!(css.status, StatusCode::NOT_FOUND, "{}", css.body);
}

/// #315: another site's pass is tied to the main sign-in, so when a member's
/// time runs out it stops at once, with no job run.
#[tokio::test]
async fn an_ended_members_pass_on_another_site_stops_at_once() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let orchard = server.add_site(&mut admin, "Orchard", ORCHARD).await;
    let made = server
        .post(
            &mut admin,
            &format!("/admin/pages?site={orchard}"),
            "template=blank&title=Members",
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE pages SET visibility = 'signed_in', draft = 0, title = 'Members only'
                 WHERE hub_site_id = 2",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    server.member(&mut admin, "Robin").await;
    let slug = slug_of(&server, orchard).await;
    server.go_online().await;
    let mut robin = server.signed_in("Robin", ROBIN_PASSWORD).await;
    let page = format!("/p/{slug}");

    // Through the main domain and back: Robin has this site's own pass.
    let hop = server
        .get_at(&mut robin, ORCHARD, &format!("/login?next={page}"))
        .await;
    let enter = path_of(hop.location(), ONLINE);
    let given = server
        .send(
            &mut robin,
            Method::GET,
            ONLINE,
            &enter,
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    let swap = path_of(
        given.header("refresh").trim_start_matches("0;url="),
        ORCHARD,
    );
    let swapped = server.get_at(&mut robin, ORCHARD, &swap).await;
    assert_eq!(swapped.status, StatusCode::SEE_OTHER, "{}", swapped.body);
    let shown = server.get_at(&mut robin, ORCHARD, &page).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert!(shown.body.contains("Members only"));

    // The time runs out: the next request on the other site is turned away.
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET access_until = 1 WHERE username = 'Robin'",
                [],
            )
        })
        .await
        .unwrap();
    let shut = server.get_at(&mut robin, ORCHARD, &page).await;
    assert_eq!(shut.status, StatusCode::SEE_OTHER, "{}", shut.body);
    assert!(shut.location().starts_with("/login"), "{}", shut.location());
    // And on the main domain too, where every session of the account is gone.
    let main = server.get_at(&mut robin, ONLINE, "/account").await;
    assert_eq!(main.status, StatusCode::UNAUTHORIZED, "{}", main.body);
    assert_eq!(
        server
            .count(
                "SELECT COUNT(*) FROM sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE a.username = 'Robin'"
            )
            .await,
        0
    );
}
