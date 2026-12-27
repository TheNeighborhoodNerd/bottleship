//! Roadmap step 7, from a browser's side: hosting a website.
//!
//! "Done when": you drop in a zipped site and it appears at its own address.
//! Upload a broken version, then go back to the previous one in one click.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, LoginOutcome, Role, SecretKey, SetUpConfirm, SetUpStart};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tower::ServiceExt;

const BOTTLESHIP: &str = "bottleship.lan:8585";
const BLOG: &str = "blog.bottleship.lan:8585";
const PASSWORD: &str = "correct horse battery";
const ADDRESS: &str = "192.168.1.20:50000";
const BOUNDARY: &str = "----bottleship-test-boundary";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    /// Where the answer sends the browser: a redirect, or a page that
    /// moves on by itself (`Refresh: 0;url=`).
    fn location(&self) -> &str {
        match self.headers.get("location") {
            Some(location) => location.to_str().unwrap(),
            None => self.headers["refresh"]
                .to_str()
                .unwrap()
                .strip_prefix("0;url=")
                .unwrap(),
        }
    }

    fn moves_on(&self) -> bool {
        self.headers.contains_key("location") || self.headers.contains_key("refresh")
    }

    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map(|value| value.to_str().unwrap())
            .unwrap_or("")
    }
}

/// One person's browser. Like a real one, it keeps each address's cookies
/// apart: Bottleship's login cookie is never sent to a website's address.
#[derive(Default)]
struct Browser {
    cookies: std::collections::HashMap<String, String>,
}

impl Browser {
    /// Bottleship's own login cookie, if signed in.
    fn bottleship_cookie(&self) -> Option<&str> {
        self.cookies.get(BOTTLESHIP).map(String::as_str)
    }
}

struct Server {
    app: Router,
    auth: Auth,
    db: bottleship::db::Db,
    icons: bottleship::icons::Icons,
    _folder: TempDir,
}

/// One part of a form that sends a file.
enum Part<'a> {
    Text(&'a str, &'a str),
    File(&'a str, &'a str, &'a [u8]),
}

fn multipart(parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match part {
            Part::Text(name, value) => {
                body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                        .as_bytes(),
                );
            }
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
    fn crc32(data: &[u8]) -> u32 {
        crc32fast::hash(data)
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let header = |signature: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&signature.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&[0; 2]); // flags
            h.extend_from_slice(&[0; 2]); // stored
            h.extend_from_slice(&[0; 4]); // time and date
            h.extend_from_slice(&crc32(data).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&[0; 2]); // extra
            if central {
                h.extend_from_slice(&[0; 10]); // comment, disk, attributes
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
        let icons = bottleship::icons::Icons::for_tests(db.clone(), fetch);
        let app = router(AppState {
            traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
            backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
            mail: bottleship::mail::Mail::new(
                db.clone(),
                auth.mail_sealer(),
                std::sync::Arc::new(bottleship::mail::Mailbox::default()),
            ),
            jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
            plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
            oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
            visits: bottleship::visits::Visits::new(),
            updates: bottleship::updates::Updates::new(db.clone()),
            icons: icons.clone(),
            caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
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
            icons,
            _folder: folder,
        }
    }

    /// Looks for the icons of every app waiting for one, as Bottleship does
    /// behind the pages.
    async fn give_icons(&self) {
        while self.icons.give_wanted().await.unwrap() {}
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
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(cookie) = browser.cookies.get(host) {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(body)).unwrap();
        let peer: SocketAddr = ADDRESS.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));

        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        // Each address keeps its cookies by name, like a browser (sent all
        // together, whatever their path).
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
        }
    }

    async fn get(&self, browser: &mut Browser, host: &str, path: &str) -> Answer {
        self.send(browser, Method::GET, host, path, &[], Vec::new())
            .await
    }

    /// As if a passkey had just confirmed it's them, for one high-risk change
    /// (#514; tests/high_risk.rs tests the asking).
    async fn proves_it(&self) {
        self.db
            .call(|db| {
                db.execute(
                    // Not a browser that signed in long ago.
                    "UPDATE sessions SET passkey_proof_at = CAST(strftime('%s', 'now') AS INTEGER)
                      WHERE created_at > CAST(strftime('%s', 'now') AS INTEGER) - 600",
                    [],
                )
            })
            .await
            .unwrap();
    }

    async fn post(&self, browser: &mut Browser, path: &str, form: &str) -> Answer {
        let high_risk = [
            "/admin/tokens",
            "/admin/backups/download",
            "/admin/caddy/online",
            "/admin/caddy/new-key",
            "/admin/plugins/install",
            "/admin/plugins/on",
            "/admin/plugins/unsigned",
            "/admin/users/email",
            "/admin/users/password",
        ];
        if high_risk.contains(&path) || form.contains("rank=co_admin") {
            self.proves_it().await;
        }
        self.send(
            browser,
            Method::POST,
            BOTTLESHIP,
            path,
            &[("sec-fetch-site", "same-origin")],
            form.as_bytes().to_vec(),
        )
        .await
    }

    async fn upload(&self, browser: &mut Browser, path: &str, parts: &[Part<'_>]) -> Answer {
        let kind = format!("multipart/form-data; boundary={BOUNDARY}");
        self.send(
            browser,
            Method::POST,
            BOTTLESHIP,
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
                &format!(
                    "username={username}&password={}",
                    password.replace(' ', "+")
                ),
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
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

    /// Adds blog.bottleship.lan with `site` as its first upload; returns its number.
    async fn add_blog(&self, admin: &mut Browser, site: &[u8]) -> String {
        let added = self
            .upload(
                admin,
                "/admin/pages/subdomains/website/add",
                &[
                    Part::Text("address", "blog.bottleship.lan"),
                    Part::File("site_file", "blog.zip", site),
                ],
            )
            .await;
        assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
        let location = added.location();
        assert!(location.ends_with("&notice=added"), "{location}");
        let id = location
            .trim_start_matches("/admin/pages/subdomains/website?id=")
            .trim_end_matches("&notice=added")
            .to_string();
        // A new site starts as admins-only (step 8); these step 7 tests are
        // about a public site.
        self.set_access(admin, &id, "everyone").await;
        id
    }

    /// Chooses who may open a site, on its admin page.
    async fn set_access(&self, admin: &mut Browser, id: &str, access: &str) {
        let saved = self
            .post(
                admin,
                "/admin/pages/subdomains/website/access",
                &format!("id={id}&access={access}"),
            )
            .await;
        assert_eq!(
            saved.location(),
            format!("/admin/pages/subdomains/website?id={id}&notice=access_saved")
        );
    }
}

fn now() -> i64 {
    bottleship::web::now()
}

/// The hidden `version` value of the "Use this version" button for a
/// version number, from the site's admin page.
fn version_button(page: &str, number: i64) -> String {
    let context = format!("version {number}</span>");
    let button = page.find(&context).unwrap();
    let before = &page[..button];
    let marker = "name=\"version\" value=\"";
    let start = before.rfind(marker).unwrap() + marker.len();
    let end = start + before[start..].find('"').unwrap();
    before[start..end].to_string()
}

// ----- "done when" ----------------------------------------------------------

#[tokio::test]
async fn a_zipped_site_appears_at_its_own_address_and_a_broken_upload_is_undone_in_one_click() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();

    // Drop in a zipped site (zipped as a folder, the way most people do).
    let good = zip(&[
        ("my-blog/index.html", b"<h1>Hello from the blog</h1>"),
        ("my-blog/about/index.html", b"<h1>About</h1>"),
        ("my-blog/css/site.css", b"h1 { color: teal }"),
    ]);
    let id = server.add_blog(&mut admin, &good).await;

    // It appears at its own address, to anyone on the home network.
    let home = server.get(&mut visitor, BLOG, "/").await;
    assert_eq!(home.status, StatusCode::OK);
    assert_eq!(home.body, "<h1>Hello from the blog</h1>");
    assert_eq!(home.header("content-type"), "text/html; charset=utf-8");
    let css = server.get(&mut visitor, BLOG, "/css/site.css").await;
    assert_eq!(css.header("content-type"), "text/css; charset=utf-8");
    // A folder without its closing "/" is sent to the address with it.
    let about = server.get(&mut visitor, BLOG, "/about").await;
    assert_eq!(about.status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(about.location(), "/about/");
    assert_eq!(
        server.get(&mut visitor, BLOG, "/about/").await.body,
        "<h1>About</h1>"
    );

    // Bottleship's own address is still Bottleship.
    let bottleship = server.get(&mut visitor, BOTTLESHIP, "/login").await;
    assert!(bottleship.body.contains("<form"), "{}", bottleship.body);

    // Upload a broken version: it goes live straight away.
    let broken = zip(&[("index.html", b"<h1>Oops, half a page")]);
    let uploaded = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/upload",
            &[
                Part::Text("id", &id),
                Part::File("site_file", "blog-v2.zip", &broken),
            ],
        )
        .await;
    assert_eq!(
        uploaded.location(),
        format!("/admin/pages/subdomains/website?id={id}&notice=uploaded&version=2")
    );
    assert_eq!(
        server.get(&mut visitor, BLOG, "/").await.body,
        "<h1>Oops, half a page"
    );

    // Go back to the previous one: one button on the site's page.
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/pages/subdomains/website?id={id}"),
        )
        .await;
    assert!(page.body.contains("Version 2"));
    let version_one = version_button(&page.body, 1);
    let back = server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/use-version",
            &format!("id={id}&version={version_one}"),
        )
        .await;
    assert_eq!(
        back.location(),
        format!("/admin/pages/subdomains/website?id={id}&notice=switched&version=1")
    );
    assert_eq!(
        server.get(&mut visitor, BLOG, "/").await.body,
        "<h1>Hello from the blog</h1>"
    );

    // And all of it is in the activity log.
    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    for event in [
        "Added a subdomain",
        "Uploaded a new version of a subdomain",
        "Changed which version of a subdomain is live",
    ] {
        assert!(log.body.contains(event), "{event} missing from the log");
    }
}

// ----- the site is the site, and only the site ------------------------------

#[tokio::test]
async fn a_site_address_never_reaches_bottleships_own_pages() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .add_blog(&mut admin, &zip(&[("index.html", b"blog")]))
        .await;

    // Even with the admin's own login cookie, /admin on the site's address
    // is the site's (missing) page, never Bottleship's admin.
    for path in ["/admin", "/login", "/static/bottleship.css", "/healthz"] {
        let answer = server.get(&mut admin, BLOG, path).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
        // The site's own "page not found" (step 21), never Bottleship's page.
        assert!(
            answer.body.contains("Page not found"),
            "{path}: {}",
            answer.body
        );
        assert!(
            !answer.body.contains("bottleship.css") && !answer.body.contains("password"),
            "{path}: {}",
            answer.body
        );
    }
    // Forms can't be sent to a site.
    let posted = server
        .send(&mut admin, Method::POST, BLOG, "/", &[], b"x=1".to_vec())
        .await;
    assert_eq!(posted.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn sites_get_their_own_safety_rules_and_a_cache_tag() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .add_blog(
            &mut admin,
            &zip(&[
                ("index.html", b"blog"),
                ("404.html", b"no such page"),
                ("setup.exe", b"MZ"),
            ]),
        )
        .await;
    let mut visitor = Browser::default();

    let home = server.get(&mut visitor, BLOG, "/").await;
    assert_eq!(home.header("x-content-type-options"), "nosniff");
    assert_eq!(home.header("x-frame-options"), "SAMEORIGIN");
    assert!(home.header("permissions-policy").contains("camera=()"));
    // Not Bottleship's own rule, which forbids all scripts.
    assert!(
        !home
            .header("content-security-policy")
            .contains("default-src 'none'")
    );

    // A browser that already has the file is told it's unchanged.
    let tag = home.header("etag").to_string();
    assert!(!tag.is_empty());
    let again = server
        .send(
            &mut visitor,
            Method::GET,
            BLOG,
            "/",
            &[("if-none-match", &tag)],
            Vec::new(),
        )
        .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.body.is_empty());

    // The site's own 404 page; unknown file types are downloads.
    let missing = server.get(&mut visitor, BLOG, "/nope").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body, "no such page");
    let exe = server.get(&mut visitor, BLOG, "/setup.exe").await;
    assert_eq!(exe.header("content-type"), "application/octet-stream");
    assert_eq!(exe.header("content-disposition"), "attachment");
}

// ----- what the admin is told -----------------------------------------------

#[tokio::test]
async fn bad_addresses_and_bad_uploads_are_explained_on_the_form() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let site = zip(&[("index.html", b"hi")]);

    let cases: [(&str, &str, &[u8], &str); 6] = [
        (
            "bottleship.lan",
            "a.zip",
            &site,
            "That is Bottleship's own address",
        ),
        ("blog", "a.zip", &site, "Enter a full address"),
        (
            "blog.bottleship.lan",
            "photo.jpg",
            b"\xFF\xD8\xFF",
            "Choose a .zip file or an .html file",
        ),
        (
            "blog.bottleship.lan",
            "a.zip",
            &zip(&[("about.html", b"x")]),
            "needs an index.html",
        ),
        (
            "blog.bottleship.lan",
            "a.zip",
            &zip(&[("../evil.html", b"x")]),
            "a name Bottleship can",
        ),
        (
            "blog.bottleship.lan",
            "a.zip",
            b"",
            "Choose a file to upload",
        ),
    ];
    for (address, file_name, data, message) in cases {
        let answer = server
            .upload(
                &mut admin,
                "/admin/pages/subdomains/website/add",
                &[
                    Part::Text("address", address),
                    Part::File("site_file", file_name, data),
                ],
            )
            .await;
        assert_eq!(answer.status, StatusCode::OK, "{address} {file_name}");
        assert!(answer.body.contains(message), "{message}\n{}", answer.body);
        // What was typed stays in the box.
        assert!(answer.body.contains(&format!("value=\"{address}\"")));
    }
    let list = server
        .get(&mut admin, BOTTLESHIP, "/admin/pages/subdomains")
        .await;
    assert!(list.body.contains("No subdomains yet."));

    // A single HTML file is a whole site.
    let added = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "https://Blog.Bottleship.Lan/"),
                Part::File("site_file", "page.html", b"<p>one page</p>"),
            ],
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER);
    let id = added
        .location()
        .trim_start_matches("/admin/pages/subdomains/website?id=")
        .trim_end_matches("&notice=added")
        .to_string();
    server.set_access(&mut admin, &id, "everyone").await;
    let mut visitor = Browser::default();
    assert_eq!(
        server.get(&mut visitor, BLOG, "/").await.body,
        "<p>one page</p>"
    );

    // The same address twice is refused.
    let again = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.bottleship.lan"),
                Part::File("site_file", "page.html", b"<p>two</p>"),
            ],
        )
        .await;
    assert!(
        again
            .body
            .contains("Another subdomain already uses that address")
    );
}

#[tokio::test]
async fn only_the_newest_versions_are_kept_but_never_the_live_one_is_dropped() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server
        .add_blog(&mut admin, &zip(&[("index.html", b"v1")]))
        .await;
    for number in 2..=7 {
        let page = format!("v{number}");
        server
            .upload(
                &mut admin,
                "/admin/pages/subdomains/website/upload",
                &[
                    Part::Text("id", &id),
                    Part::File(
                        "site_file",
                        "s.zip",
                        &zip(&[("index.html", page.as_bytes())]),
                    ),
                ],
            )
            .await;
    }
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/pages/subdomains/website?id={id}"),
        )
        .await;
    for kept in 3..=7 {
        assert!(page.body.contains(&format!("Version {kept}")), "{kept}");
    }
    assert!(!page.body.contains("Version 2<"));
    assert!(!page.body.contains("Version 1<"));
}

#[tokio::test]
async fn deleting_a_site_asks_first_and_hands_the_address_back() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server
        .add_blog(&mut admin, &zip(&[("index.html", b"blog")]))
        .await;

    // Opening the delete page changes nothing.
    let confirm = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/pages/subdomains/website/delete?id={id}"),
        )
        .await;
    assert!(confirm.body.contains("Delete this subdomain?"));
    let mut visitor = Browser::default();
    assert_eq!(server.get(&mut visitor, BLOG, "/").await.body, "blog");

    let deleted = server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/delete",
            &format!("id={id}"),
        )
        .await;
    assert_eq!(
        deleted.location(),
        "/admin/pages/subdomains?notice=site_deleted"
    );
    // The address is no longer a site.
    let after = server.get(&mut visitor, BLOG, "/").await;
    assert_ne!(after.body, "blog");
}

// ----- who may do it --------------------------------------------------------

#[tokio::test]
async fn members_strangers_and_other_sites_cannot_upload() {
    let server = Server::new().await;
    let admin_session = {
        let browser = server.signed_in("Sam", PASSWORD).await;
        let token = browser
            .bottleship_cookie()
            .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
            .unwrap()
            .to_string();
        match server.auth.session_for_token(&token, now()).await.unwrap() {
            Some(bottleship::auth::Session::Admin(admin)) => admin,
            other => panic!("{other:?}"),
        }
    };
    server
        .auth
        .create_account(
            &admin_session,
            "Robin",
            "robins own long password",
            Role::Member,
            now(),
        )
        .await
        .unwrap();

    let site = zip(&[("index.html", b"hi")]);
    let parts = [
        Part::Text("address", "blog.bottleship.lan"),
        Part::File("site_file", "a.zip", &site),
    ];
    let mut member = server.signed_in("Robin", "robins own long password").await;
    // Robin first chooses a password (an admin made the account).
    let chosen = server
        .post(
            &mut member,
            "/account/password",
            "current_password=robins+own+long+password&new_password=robins+chosen+one&new_password_again=robins+chosen+one",
        )
        .await;
    assert_eq!(chosen.location(), "/account?notice=password_changed");
    let refused = server
        .upload(&mut member, "/admin/pages/subdomains/website/add", &parts)
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let mut stranger = Browser::default();
    let refused = server
        .upload(&mut stranger, "/admin/pages/subdomains/website/add", &parts)
        .await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);

    // An admin's browser tricked by another site into sending the form.
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let kind = format!("multipart/form-data; boundary={BOUNDARY}");
    let forged = server
        .send(
            &mut admin,
            Method::POST,
            BOTTLESHIP,
            "/admin/pages/subdomains/website/add",
            &[
                ("sec-fetch-site", "same-site"),
                ("content-type", kind.as_str()),
            ],
            multipart(&parts),
        )
        .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);

    let mut visitor = Browser::default();
    assert_ne!(server.get(&mut visitor, BLOG, "/").await.body, "hi");
}

#[tokio::test]
async fn on_the_home_network_a_public_address_is_turned_away_and_the_admin_is_warned() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let added = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.example.com"),
                Part::File("site_file", "page.html", b"<p>public</p>"),
            ],
        )
        .await;
    let page = server.get(&mut admin, BOTTLESHIP, added.location()).await;
    assert!(
        page.body
            .contains("visitors to this address are turned away")
    );

    // The home-network rule from step 2 still holds for hosted sites.
    let mut visitor = Browser::default();
    let refused = server.get(&mut visitor, "blog.example.com", "/").await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_ne!(refused.body, "<p>public</p>");

    // A local address gets no warning.
    let local = server
        .add_blog(&mut admin, &zip(&[("index.html", b"local")]))
        .await;
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/pages/subdomains/website?id={local}"),
        )
        .await;
    assert!(!page.body.contains("turned away"));
}

// ----- step 8: who may open each website --------------------------------------
//
// "Done when": one page is visible to everyone, another only to a group; a
// guest can't open the private one even with its address.

const NEWS: &str = "news.bottleship.lan:8585";

/// Splits `http://host:port/path?query` into the host and the rest.
fn split_url(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    (host.to_string(), format!("/{path}"))
}

impl Server {
    /// Adds a site at `address` (public, like `add_blog`), returning its number.
    async fn add_site(&self, admin: &mut Browser, address: &str, page: &[u8]) -> String {
        let added = self
            .upload(
                admin,
                "/admin/pages/subdomains/website/add",
                &[
                    Part::Text("address", address),
                    Part::File("site_file", "site.zip", &zip(&[("index.html", page)])),
                ],
            )
            .await;
        let id = added
            .location()
            .trim_start_matches("/admin/pages/subdomains/website?id=")
            .trim_end_matches("&notice=added")
            .to_string();
        self.set_access(admin, &id, "everyone").await;
        id
    }

    async fn make_group(&self, admin: &mut Browser, name: &str) -> String {
        self.post(admin, "/admin/users/groups", &format!("name={name}"))
            .await;
        let page = self.get(admin, BOTTLESHIP, "/admin/users/new").await;
        let marker = "value=\"";
        let at = page.body.find(&format!(">{name}<")).unwrap();
        let before = &page.body[..at];
        let start = before.rfind(marker).unwrap() + marker.len();
        before[start..start + before[start..].find('"').unwrap()].to_string()
    }

    /// Makes a member (in `group`, if any), signs them in, and has them
    /// choose their own password, as a real first sign-in goes.
    async fn member(&self, admin: &mut Browser, name: &str, group: Option<&str>) -> Browser {
        let given = "a starting password";
        let group = group.map(|id| format!("&group={id}")).unwrap_or_default();
        let made = self
            .post(
                admin,
                "/admin/users/new",
                &format!(
                    "username={name}&password=a+starting+password&password_again=a+starting+password&role=member{group}"
                ),
            )
            .await;
        assert_eq!(made.location(), "/admin/users?notice=created");
        let mut browser = self.signed_in(name, given).await;
        let chosen = self
            .post(
                &mut browser,
                "/account/password",
                "current_password=a+starting+password&new_password=my+own+password&new_password_again=my+own+password",
            )
            .await;
        assert_eq!(chosen.location(), "/account?notice=password_changed");
        browser
    }

    /// A Co-Admin, Pat, signed in with a password only (no second step).
    /// Turning two-factor on signs out an account's other browsers (#390),
    /// so a password-only admin beside a two-step one is another person.
    async fn password_only_admin(&self, admin: &mut Browser) -> Browser {
        let pat = self.member(admin, "Pat", None).await;
        let id: i64 = self
            .db
            .call(|db| {
                db.query_row(
                    "SELECT id FROM accounts WHERE username = 'Pat'",
                    [],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap();
        let made = self
            .post(admin, "/admin/users", &format!("id={id}&rank=co_admin"))
            .await;
        assert_eq!(made.location(), "/admin/users?notice=saved");
        pat
    }

    /// Opens `/` on a private site the way a browser would: follows the
    /// redirect to Bottleship, then the ticket back, then the site. Returns what
    /// the browser finally shows.
    async fn open_private(&self, browser: &mut Browser, site: &str) -> Answer {
        let first = self.get(browser, site, "/").await;
        if first.status != StatusCode::SEE_OTHER {
            return first;
        }
        let (bottleship, enter) = split_url(first.location());
        assert_eq!(bottleship, BOTTLESHIP);
        let entered = self
            .send(
                browser,
                Method::GET,
                BOTTLESHIP,
                &enter,
                &[("sec-fetch-mode", "navigate")],
                Vec::new(),
            )
            .await;
        // Not signed in: sent to sign in (and back here afterwards).
        if !entered.moves_on() || entered.location().starts_with('/') {
            return entered;
        }
        let (back, pass_path) = split_url(entered.location());
        assert_eq!(back, site);
        let passed = self.get(browser, site, &pass_path).await;
        assert_eq!(passed.status, StatusCode::SEE_OTHER, "{}", passed.body);
        self.get(browser, site, passed.location()).await
    }
}

#[tokio::test]
async fn one_site_for_everyone_one_for_a_group_and_a_guest_cant_open_the_private_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Opening the admin home tells Bottleship its own address.
    server.get(&mut admin, BOTTLESHIP, "/admin").await;

    let family = server.make_group(&mut admin, "Family").await;
    server
        .add_site(&mut admin, "news.bottleship.lan", b"news for all")
        .await;
    let blog = server
        .add_site(&mut admin, "blog.bottleship.lan", b"family only")
        .await;
    server
        .set_access(&mut admin, &blog, &format!("groups&group={family}"))
        .await;
    let mut robin = server.member(&mut admin, "Robin", Some(&family)).await;
    let mut pat = server.member(&mut admin, "Pat", None).await;
    let mut guest = Browser::default();

    // Everyone opens the public one.
    for browser in [&mut guest, &mut robin, &mut pat] {
        assert_eq!(server.get(browser, NEWS, "/").await.body, "news for all");
    }

    // A guest typing the private address is sent to Bottleship, never shown it.
    let typed = server.get(&mut guest, BLOG, "/").await;
    assert_eq!(typed.status, StatusCode::SEE_OTHER);
    assert!(
        typed
            .location()
            .starts_with("http://bottleship.lan:8585/sites/enter?site=")
    );
    assert!(!typed.body.contains("family only"));
    let shown = server.open_private(&mut guest, BLOG).await;
    assert_eq!(shown.status, StatusCode::SEE_OTHER);
    assert!(
        shown
            .location()
            .starts_with("/login?next=/sites/enter%3Fsite%3D"),
        "{}",
        shown.location()
    );
    assert!(!shown.body.contains("family only"));

    // Robin, in Family, gets in through Bottleship and stays in.
    assert_eq!(
        server.open_private(&mut robin, BLOG).await.body,
        "family only"
    );
    assert_eq!(server.get(&mut robin, BLOG, "/").await.body, "family only");
    // Bottleship's login cookie never went to the site's address.
    assert!(!robin.cookies[BLOG].contains("bottleship_session"));

    // Pat, signed in but not in Family, is told there is no such site.
    let refused = server.open_private(&mut pat, BLOG).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
    assert!(!refused.body.contains("family only"));

    // Each person's menu lists only what they may open.
    let menu = |body: &str| {
        (
            body.contains("news.bottleship.lan"),
            body.contains("blog.bottleship.lan"),
        )
    };
    assert_eq!(
        menu(&server.get(&mut guest, BOTTLESHIP, "/sites").await.body),
        (true, false)
    );
    assert_eq!(
        menu(&server.get(&mut pat, BOTTLESHIP, "/sites").await.body),
        (true, false)
    );
    assert_eq!(
        menu(&server.get(&mut robin, BOTTLESHIP, "/sites").await.body),
        (true, true)
    );
    assert_eq!(
        menu(&server.get(&mut admin, BOTTLESHIP, "/sites").await.body),
        (true, true)
    );

    // Taking Robin out of Family closes the site at once, pass or not.
    // Robin was the first account made after Sam's.
    let robin_id = "2";
    server
        .post(&mut admin, "/admin/users", &format!("id={robin_id}"))
        .await;
    assert_eq!(
        server.get(&mut robin, BLOG, "/").await.status,
        StatusCode::NOT_FOUND
    );

    // And the log names who could open it, before and after.
    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("Changed who can open a subdomain"));
    assert!(log.body.contains("groups: Family"));
}

#[tokio::test]
async fn a_ticket_works_once_for_one_site_and_signing_out_closes_the_site() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut admin, BOTTLESHIP, "/admin").await;
    let blog = server
        .add_site(&mut admin, "blog.bottleship.lan", b"members")
        .await;
    server
        .add_site(&mut admin, "news.bottleship.lan", b"news")
        .await;
    server.set_access(&mut admin, &blog, "signed_in").await;
    let mut robin = server.member(&mut admin, "Robin", None).await;

    // Get a ticket by hand, and use it twice. Robin's browser first gets
    // its value at the website's address, which sends it to Bottleship.
    let typed = server.get(&mut robin, BLOG, "/").await;
    let (_, enter) = split_url(typed.location());
    assert!(enter.contains("&bind="), "{enter}");
    let entered = server
        .send(
            &mut robin,
            Method::GET,
            BOTTLESHIP,
            &enter.replace("&path=/&", "&path=%2F%2Fevil.example%2F&"),
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    let (_, pass_path) = split_url(entered.location());
    assert!(
        pass_path.starts_with("/.bottleship/pass?ticket="),
        "{pass_path}"
    );
    let mut other_browser = Browser::default();
    // On another site's address it is worthless.
    let elsewhere = server.get(&mut other_browser, NEWS, &pass_path).await;
    assert_eq!(elsewhere.status, StatusCode::NOT_FOUND);
    assert!(elsewhere.headers.get("set-cookie").is_none());
    let first = server.get(&mut robin, BLOG, &pass_path).await;
    assert_eq!(first.status, StatusCode::SEE_OTHER);
    // A path pointing at another address is turned into the front page.
    assert_eq!(first.location(), "/");
    let cookie = first.header("set-cookie").to_string();
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Lax"));
    // Used: back through Bottleship for a ticket of the visitor's own, never a
    // dead end, and no pass. (This browser had no value yet, so it first
    // shows it keeps one: see `a_website_sign_in_link_only_works_in_the_
    // browser_that_asked_for_it`.)
    let probe = server.get(&mut other_browser, BLOG, &pass_path).await;
    assert_eq!(probe.location(), "/.bottleship/pass?probe=1");
    let again = server
        .get(&mut other_browser, BLOG, "/.bottleship/pass?probe=1")
        .await;
    assert_eq!(again.status, StatusCode::SEE_OTHER);
    assert!(
        again
            .location()
            .starts_with("http://bottleship.lan:8585/sites/enter?site="),
        "{}",
        again.location()
    );
    assert!(
        !again.body.contains("members")
            && other_browser
                .cookies
                .get(BLOG)
                .is_none_or(|cookies| !cookies.contains("bottleship_site_pass=")),
        "{:?}",
        other_browser.cookies.get(BLOG)
    );

    // A background request from a script can't fetch a ticket.
    let sneaky = server
        .send(
            &mut robin,
            Method::GET,
            BOTTLESHIP,
            &format!("/sites/enter?site={blog}&path=%2F"),
            &[("sec-fetch-mode", "cors")],
            Vec::new(),
        )
        .await;
    assert_eq!(sneaky.status, StatusCode::NOT_FOUND);

    // The other browser's try with Robin's used link cancelled the pass it
    // gave (the link may have been copied), so Robin goes through Bottleship
    // once more and is let in with a fresh link.
    assert_eq!(
        server.get(&mut robin, BLOG, "/").await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(server.open_private(&mut robin, BLOG).await.body, "members");
    // Signing out of Bottleship ends the site pass too.
    server.post(&mut robin, "/logout", "").await;
    assert_eq!(
        server.get(&mut robin, BLOG, "/").await.status,
        StatusCode::SEE_OTHER
    );
}

/// A sign-in link for a private website only works in the browser that
/// asked for it. Sent to someone else, it would let them browse as the
/// sender (security review, 2026-11-13; fix it). They go through Bottleship for
/// a link of their own instead.
#[tokio::test]
async fn a_website_sign_in_link_only_works_in_the_browser_that_asked_for_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut admin, BOTTLESHIP, "/admin").await;
    let blog = server
        .add_site(&mut admin, "blog.bottleship.lan", b"members")
        .await;
    server.set_access(&mut admin, &blog, "signed_in").await;
    let mut robin = server.member(&mut admin, "Robin", None).await;

    // Robin's link, from Robin's browser.
    let typed = server.get(&mut robin, BLOG, "/").await;
    let (_, enter) = split_url(typed.location());
    let entered = server
        .send(
            &mut robin,
            Method::GET,
            BOTTLESHIP,
            &enter,
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    let (_, link) = split_url(entered.location());

    // Opened in a browser with no value at all: it is given one and comes
    // back once to show it kept it, then goes on through Bottleship.
    let mut stranger = Browser::default();
    let probe = server.get(&mut stranger, BLOG, &link).await;
    assert_eq!(probe.status, StatusCode::SEE_OTHER, "{}", probe.body);
    assert_eq!(probe.location(), "/.bottleship/pass?probe=1");
    assert!(
        stranger
            .cookies
            .get(BLOG)
            .is_some_and(|jar| jar.contains("bottleship_bind=")),
        "{:?}",
        stranger.cookies
    );
    let onward = server
        .get(&mut stranger, BLOG, "/.bottleship/pass?probe=1")
        .await;
    assert!(
        onward
            .location()
            .starts_with("http://bottleship.lan:8585/sites/enter?site="),
        "{}",
        onward.location()
    );
    // A browser that blocks the cookie is told so, instead of being sent
    // round for ever (dev-box, 2026-11-14).
    let mut blocking = Browser::default();
    let told = server
        .get(&mut blocking, BLOG, "/.bottleship/pass?probe=1")
        .await;
    assert_eq!(told.status, StatusCode::FORBIDDEN, "{}", told.body);
    assert!(
        told.body.contains("blocked Bottleship's cookie"),
        "{}",
        told.body
    );

    // Opened in Sam's browser, which has a value of its own.
    server.get(&mut admin, BLOG, "/").await;
    let forwarded = server.get(&mut admin, BLOG, &link).await;
    assert_eq!(forwarded.status, StatusCode::SEE_OTHER);
    assert!(
        forwarded
            .location()
            .starts_with("http://bottleship.lan:8585/sites/enter?site="),
        "{}",
        forwarded.location()
    );
    assert!(
        !admin
            .cookies
            .get(BLOG)
            .unwrap()
            .contains("bottleship_site_pass="),
        "no pass from Robin's link"
    );

    // An old link to Bottleship without the browser's mark goes to the website
    // first, which gives the browser its value.
    let unmarked = server
        .send(
            &mut robin,
            Method::GET,
            BOTTLESHIP,
            &format!("/sites/enter?site={blog}&path=%2Fnotes"),
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    assert_eq!(unmarked.location(), "http://blog.bottleship.lan:8585/notes");

    // Sam's try used the link up, so even Robin is sent back through Bottleship,
    // and gets in from there with a fresh link.
    let used = server.get(&mut robin, BLOG, &link).await;
    assert!(
        used.location()
            .starts_with("http://bottleship.lan:8585/sites/enter?site="),
        "{}",
        used.location()
    );
    assert_eq!(server.open_private(&mut robin, BLOG).await.body, "members");
}

/// A one-time link that comes back after it was used cancels the pass it
/// gave: it may have been copied (2026-11-14: best practice;
/// OAuth's rule for one-time codes, RFC 6749 4.1.2).
#[tokio::test]
async fn a_website_sign_in_link_used_twice_cancels_the_pass_it_gave() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut admin, BOTTLESHIP, "/admin").await;
    let blog = server
        .add_site(&mut admin, "blog.bottleship.lan", b"members")
        .await;
    server.set_access(&mut admin, &blog, "signed_in").await;
    let mut robin = server.member(&mut admin, "Robin", None).await;

    let typed = server.get(&mut robin, BLOG, "/").await;
    let (_, enter) = split_url(typed.location());
    let entered = server
        .send(
            &mut robin,
            Method::GET,
            BOTTLESHIP,
            &enter,
            &[("sec-fetch-mode", "navigate")],
            Vec::new(),
        )
        .await;
    let (_, link) = split_url(entered.location());
    let passed = server.get(&mut robin, BLOG, &link).await;
    assert_eq!(passed.status, StatusCode::SEE_OTHER, "{}", passed.body);
    assert_eq!(server.get(&mut robin, BLOG, "/").await.body, "members");

    // The same link again, from the same browser: no pass, back through
    // Bottleship, and the pass the first use gave stops working.
    let again = server.get(&mut robin, BLOG, &link).await;
    assert!(
        again
            .location()
            .starts_with("http://bottleship.lan:8585/sites/enter?site="),
        "{}",
        again.location()
    );
    let shut = server.get(&mut robin, BLOG, "/").await;
    assert_eq!(shut.status, StatusCode::SEE_OTHER, "{}", shut.body);
    assert_ne!(shut.body, "members");

    // Going back through Bottleship gets Robin in again, with a fresh link.
    assert_eq!(server.open_private(&mut robin, BLOG).await.body, "members");
}

#[tokio::test]
async fn a_new_site_is_for_admins_until_the_admin_says_otherwise() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut admin, BOTTLESHIP, "/admin").await;
    server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.bottleship.lan"),
                Part::File("site_file", "s.zip", &zip(&[("index.html", b"draft")])),
            ],
        )
        .await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    assert_eq!(
        server.open_private(&mut robin, BLOG).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(server.open_private(&mut admin, BLOG).await.body, "draft");
    // A tampered form can only make it narrower: an unknown choice is "admins only".
    server.set_access(&mut admin, "1", "everyone").await;
    server.set_access(&mut admin, "1", "made-up").await;
    let mut guest = Browser::default();
    assert_eq!(
        server.get(&mut guest, BLOG, "/").await.status,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn sites_can_be_ordered_and_hidden_from_the_menu() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let news = server
        .add_site(&mut admin, "news.bottleship.lan", b"news")
        .await;
    server
        .add_site(&mut admin, "blog.bottleship.lan", b"blog")
        .await;
    let mut guest = Browser::default();
    let order = |body: &str| {
        body.find("news.bottleship.lan").unwrap() < body.find("blog.bottleship.lan").unwrap()
    };

    assert!(order(
        &server.get(&mut guest, BOTTLESHIP, "/sites").await.body
    ));
    server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/move",
            &format!("id={news}&direction=down"),
        )
        .await;
    assert!(!order(
        &server.get(&mut guest, BOTTLESHIP, "/sites").await.body
    ));

    server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/hidden",
            &format!("id={news}&hidden=1"),
        )
        .await;
    let menu = server.get(&mut guest, BOTTLESHIP, "/sites").await;
    assert!(!menu.body.contains("news.bottleship.lan"));
    // Hidden from the menu only: who may open it is unchanged.
    assert_eq!(server.get(&mut guest, NEWS, "/").await.body, "news");
}

// ----- accounts -----------------------------------------------------------------

#[tokio::test]
async fn ranks_follow_organizr_and_nobody_touches_the_admin_or_themselves() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let robin_id = "2";

    let users = server.get(&mut admin, BOTTLESHIP, "/admin/users").await;
    // Sam installed Bottleship: the Admin. Robin starts as a User.
    assert!(users.body.contains("Installed Bottleship"));
    assert!(users.body.contains(">Admin<"));
    assert!(users.body.contains(">User<"));

    // Robin becomes a Co-Admin from the table, and can open the admin pages
    // at once.
    for name in ["Co-Admin", "Super User", "Power User", "Rank for Robin"] {
        assert!(users.body.contains(name), "{name}");
    }
    // Sam's own row has no rank box: nobody changes their own rank.
    assert!(!users.body.contains("Rank for Sam"));
    let made = server
        .post(
            &mut admin,
            "/admin/users",
            &format!("id={robin_id}&rank=co_admin"),
        )
        .await;
    assert_eq!(made.location(), "/admin/users?notice=saved");
    assert_eq!(
        server
            .get(&mut robin, BOTTLESHIP, "/admin/users")
            .await
            .status,
        StatusCode::OK
    );

    // A Co-Admin can't touch the Admin...
    for (path, form) in [
        ("/admin/users", "id=1&rank=user"),
        ("/admin/users/delete", "id=1"),
    ] {
        let refused = server.post(&mut robin, path, form).await;
        assert_eq!(refused.location(), "/admin/users?notice=owner", "{path}");
    }
    // ...nobody can be made the Admin (the rank is left as it was), and
    // nobody changes their own rank.
    server
        .post(
            &mut admin,
            "/admin/users",
            &format!("id={robin_id}&rank=admin"),
        )
        .await;
    assert_eq!(
        server
            .get(&mut robin, BOTTLESHIP, "/admin/users")
            .await
            .status,
        StatusCode::OK
    );
    let refused = server
        .post(
            &mut robin,
            "/admin/users",
            &format!("id={robin_id}&rank=user"),
        )
        .await;
    assert_eq!(refused.location(), "/admin/users?notice=yourself");

    // Back to Power User: no admin pages, but Power User sites open.
    server
        .post(
            &mut admin,
            "/admin/users",
            &format!("id={robin_id}&rank=power_user"),
        )
        .await;
    assert_eq!(
        server
            .get(&mut robin, BOTTLESHIP, "/admin/users")
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // Then the account is deleted, with a confirmation page first.
    let confirm = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/users/delete?id={robin_id}"),
        )
        .await;
    assert!(confirm.body.contains("Delete this account?"));
    let deleted = server
        .post(&mut admin, "/admin/users/delete", &format!("id={robin_id}"))
        .await;
    assert_eq!(deleted.location(), "/admin/users?notice=deleted");
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/account").await.status,
        StatusCode::UNAUTHORIZED
    );

    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("rank"));
    assert!(log.body.contains("Co-Admin"));
    assert!(log.body.contains("Deleted an account"));
}

#[tokio::test]
async fn a_site_for_power_users_and_above() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut admin, BOTTLESHIP, "/admin").await;
    let blog = server
        .add_site(&mut admin, "blog.bottleship.lan", b"for power users")
        .await;
    server.set_access(&mut admin, &blog, "power_users").await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let mut pat = server.member(&mut admin, "Pat", None).await;
    server
        .post(&mut admin, "/admin/users", "id=2&rank=power_user")
        .await;
    server
        .post(&mut admin, "/admin/users", "id=3&rank=user")
        .await;

    assert_eq!(
        server.open_private(&mut robin, BLOG).await.body,
        "for power users"
    );
    let pat_sees = server.open_private(&mut pat, BLOG).await;
    assert_eq!(pat_sees.status, StatusCode::NOT_FOUND, "{}", pat_sees.body);
    let list = server
        .get(&mut admin, BOTTLESHIP, "/admin/pages/subdomains")
        .await;
    assert!(list.body.contains("Power Users and above"));
}

#[tokio::test]
async fn after_signing_in_you_land_where_you_were_going() {
    let server = Server::new().await;
    let mut guest = Browser::default();
    let refused = server.get(&mut guest, BOTTLESHIP, "/admin/settings").await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert!(
        refused.body.contains("/login?next=/admin/settings"),
        "{}",
        refused.body
    );

    let signed_in = server
        .post(
            &mut guest,
            "/login",
            "username=Sam&password=correct+horse+battery&next=%2Fadmin%2Fsettings",
        )
        .await;
    assert_eq!(signed_in.location(), "/admin/settings");

    // Only pages on Bottleship itself: another address goes to the start page.
    let mut other = Browser::default();
    let away = server
        .post(
            &mut other,
            "/login",
            "username=Sam&password=correct+horse+battery&next=%2F%2Fevil.example%2F",
        )
        .await;
    assert_eq!(away.location(), "/");
}

#[tokio::test]
async fn an_admin_can_unblock_an_address() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Five wrong tries from this test's address block it...
    let mut kid = Browser::default();
    for _ in 0..5 {
        server
            .post(&mut kid, "/login", "username=Sam&password=oops+wrong")
            .await;
    }
    let stopped = server
        .post(
            &mut kid,
            "/login",
            "username=Sam&password=correct+horse+battery",
        )
        .await;
    assert_eq!(stopped.status, StatusCode::TOO_MANY_REQUESTS);

    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("192.168.1.20"));
    let lifted = server
        .post(
            &mut admin,
            "/admin/activity/unblock",
            "address=192.168.1.20",
        )
        .await;
    assert_eq!(lifted.location(), "/admin/activity?notice=unblocked");
    let back = server
        .post(
            &mut kid,
            "/login",
            "username=Sam&password=correct+horse+battery",
        )
        .await;
    assert_eq!(back.status, StatusCode::SEE_OTHER);
    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("Unblocked an address"));
}

#[tokio::test]
async fn every_page_says_when_bottleship_is_on_the_home_network_only() {
    let server = Server::new().await;
    let mut guest = Browser::default();
    assert!(
        server
            .get(&mut guest, BOTTLESHIP, "/login")
            .await
            .body
            .contains("Home network only")
    );
}

#[tokio::test]
async fn a_website_cant_take_bottleships_own_name_even_from_another_address() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Bottleship remembers it is "bottleship.lan" when the admin opens the admin home.
    server.get(&mut admin, BOTTLESHIP, "/admin").await;

    // The same admin, now using Bottleship by its number, tries to give a website
    // the name "bottleship.lan".
    let by_number = "192.168.1.5:8585";
    let cookie = admin.bottleship_cookie().unwrap().to_string();
    admin.cookies.insert(by_number.to_string(), cookie);
    let kind = format!("multipart/form-data; boundary={BOUNDARY}");
    let refused = server
        .send(
            &mut admin,
            Method::POST,
            by_number,
            "/admin/pages/subdomains/website/add",
            &[
                ("sec-fetch-site", "same-origin"),
                ("content-type", kind.as_str()),
            ],
            multipart(&[
                Part::Text("address", "bottleship.lan"),
                Part::File("site_file", "site.zip", &zip(&[("index.html", b"hi")])),
            ]),
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(
        refused.body.contains("own address. Choose a different one"),
        "{}",
        refused.body
    );
    // Bottleship still answers at its name.
    assert_eq!(
        server.get(&mut admin, BOTTLESHIP, "/admin").await.status,
        StatusCode::OK
    );
}

// ----- themes (step 9) -------------------------------------------------------

/// Picks a theme on the Look page and makes it live with Apply
/// (2026-11-20: no preview step).
async fn use_theme(server: &Server, admin: &mut Browser, theme: &str) -> String {
    let applied = server
        .upload(
            admin,
            "/admin/look/apply",
            &[
                Part::Text("theme", theme),
                Part::Text("accent", ""),
                Part::Text("font", "theme"),
                Part::Text("corners", "theme"),
            ],
        )
        .await;
    if applied.status != StatusCode::SEE_OTHER {
        return applied.body;
    }
    assert_eq!(applied.location(), "/admin/look?notice=applied");
    String::new()
}

#[tokio::test]
async fn a_theme_and_the_admins_own_css_reach_every_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut stranger = Browser::default();

    let theme_page = server.get(&mut admin, BOTTLESHIP, "/admin/look").await;
    assert!(theme_page.body.contains("Default"));
    // The old address still finds it.
    assert_eq!(
        server
            .get(&mut admin, BOTTLESHIP, "/admin/theme")
            .await
            .location(),
        "/admin/look"
    );

    // The admin applies a theme: even the sign-in page shows it.
    assert_eq!(use_theme(&server, &mut admin, "standard").await, "");
    let login = server.get(&mut stranger, BOTTLESHIP, "/login").await;
    assert!(login.body.contains("/static/theme.css?v=2"));
    let sheet = server
        .get(&mut stranger, BOTTLESHIP, "/static/theme.css?v=2")
        .await;
    assert!(sheet.body.contains("--background: #9da0a9;"));
    // A made-up theme changes nothing.
    let refused = use_theme(&server, &mut admin, "neon").await;
    assert!(refused.contains("Error:"), "{refused}");
    let login = server.get(&mut stranger, BOTTLESHIP, "/login").await;
    assert!(login.body.contains("/static/theme.css?v=2"));

    // The admin's own CSS comes last, on every page.
    let css = "body { outline: 0.2rem solid red; }";
    let uploaded = server
        .upload(
            &mut admin,
            "/admin/look/css",
            &[Part::File("css_file", "mine.css", css.as_bytes())],
        )
        .await;
    assert_eq!(uploaded.location(), "/admin/look?notice=css_saved");
    let served = server
        .get(&mut stranger, BOTTLESHIP, "/static/custom.css")
        .await;
    assert_eq!(served.body, css);
    let shown = server.get(&mut stranger, BOTTLESHIP, "/nothing-here").await;
    let theme_at = shown.body.find("/static/theme.css").unwrap();
    let custom_at = shown.body.find("/static/custom.css?v=").unwrap();
    let bottleship_at = shown.body.find("/static/bottleship.css").unwrap();
    assert!(theme_at < bottleship_at && bottleship_at < custom_at);
    // Not on sign-in or settings pages: only Bottleship's own rules there,
    // with the theme's colours (#213).
    let login = server.get(&mut stranger, BOTTLESHIP, "/login").await;
    assert!(login.body.contains("/static/theme.css"));
    assert!(!login.body.contains("/static/custom.css"));
    let settings = server.get(&mut admin, BOTTLESHIP, "/admin/look").await;
    assert!(
        !settings
            .body
            .contains(r#"rel="stylesheet" href="/static/custom.css"#)
    );

    // Not text: refused, and the CSS in use stays.
    let refused = server
        .upload(
            &mut admin,
            "/admin/look/css",
            &[Part::File(
                "css_file",
                "picture.css",
                &[0xff, 0xd8, 0xff, 0x00],
            )],
        )
        .await;
    assert!(refused.body.contains("Choose a plain-text .css file"));
    let empty = server
        .upload(
            &mut admin,
            "/admin/look/css",
            &[Part::File("css_file", "empty.css", b"   ")],
        )
        .await;
    assert!(empty.body.contains("Error:"));
    assert_eq!(
        server
            .get(&mut stranger, BOTTLESHIP, "/static/custom.css")
            .await
            .body,
        css
    );

    // Any browser can switch it all off for itself, signed in or not.
    let off = server.get(&mut stranger, BOTTLESHIP, "/theme-off").await;
    assert_eq!(off.status, StatusCode::OK);
    let plain = server.get(&mut stranger, BOTTLESHIP, "/login").await;
    assert!(plain.body.contains("/static/theme.css?name=standard"));
    assert!(!plain.body.contains("/static/custom.css"));
    // Nobody else is affected.
    let theme_page = server.get(&mut admin, BOTTLESHIP, "/nothing-here").await;
    assert!(theme_page.body.contains("/static/custom.css?v="));
    // And back on.
    server.get(&mut stranger, BOTTLESHIP, "/theme-on").await;
    let login = server.get(&mut stranger, BOTTLESHIP, "/login").await;
    assert!(login.body.contains("/static/theme.css?v=2"));

    // Members can't change the theme.
    let mut robin = server.member(&mut admin, "Robin", None).await;
    for path in [
        "/admin/look/apply",
        "/admin/look/undo",
        "/admin/look/css/remove",
    ] {
        let refused = server.post(&mut robin, path, "").await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }

    // Removing the CSS leaves the theme.
    let removed = server.post(&mut admin, "/admin/look/css/remove", "").await;
    assert_eq!(removed.location(), "/admin/look?notice=css_removed");
    assert_eq!(
        server
            .get(&mut stranger, BOTTLESHIP, "/static/custom.css")
            .await
            .body,
        ""
    );

    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("look"), "{}", log.body);
    assert!(log.body.contains("Custom CSS"));
}

// ----- dashboards (step 9) ------------------------------------------------------

/// Adds a dashboard as the admin and returns its number.
async fn add_dashboard(server: &Server, admin: &mut Browser, name: &str) -> String {
    let added = server
        .post(admin, "/admin/dashboards", &format!("add=1&name={name}"))
        .await;
    let location = added.location();
    assert!(location.ends_with("&notice=added"), "{location}");
    location
        .trim_start_matches("/admin/dashboard?id=")
        .trim_end_matches("&notice=added")
        .to_string()
}

/// App actions (step s64, 64f): for a two-factor admin, on an item that
/// offers them, from the built-in file, logged before and after.
#[tokio::test]
async fn app_actions_are_for_two_factor_admins_and_are_logged() {
    let server = Server::new().await;
    let mut plain = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut plain, BOTTLESHIP, "/admin").await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Media").await;
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={board}&name=Media&access=everyone&public_ok=1"),
        )
        .await;
    // A downloads item on a connection nothing answers at.
    let (tile, other) = server
        .db
        .call(move |db| {
            db.execute_batch(
                "INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
                     (71, 'qB', 'qbittorrent', 'http://127.0.0.1:9', 0),
                     (72, 'Pi', 'pihole', 'http://127.0.0.1:9', 0);
                 INSERT INTO tiles (id, dashboard_id, kind, title, options, visibility) VALUES
                     (81, (SELECT MAX(id) FROM dashboards), 'downloads', 'Loads', '{\"connections\":[71]}', 'same'),
                     (82, (SELECT MAX(id) FROM dashboards), 'note', 'Words', '{}', 'same');",
            )?;
            Ok((81, 82))
        })
        .await
        .unwrap();
    let page = format!("/admin/dashboards/actions?board={board}&tile={tile}");
    let ask = |connection: i64, action: &str| {
        format!("board={board}&tile={tile}&connection={connection}&action={action}")
    };
    let post = "/admin/dashboards/actions";

    // Only a two-factor admin sees the link or the page, or can ask.
    let url = format!("/dashboard?id={board}");
    let link = "/admin/dashboards/actions";
    assert!(
        server
            .get(&mut admin, BOTTLESHIP, &url)
            .await
            .body
            .contains(link)
    );
    let mut stranger = Browser::default();
    for browser in [&mut robin, &mut plain, &mut stranger] {
        let seen = server.get(browser, BOTTLESHIP, &url).await;
        assert!(!seen.body.contains(link));
        let shown = server.get(browser, BOTTLESHIP, &page).await;
        assert_ne!(shown.status, StatusCode::OK);
        let asked = server.post(browser, post, &ask(71, "pause")).await;
        assert!(
            asked.status == StatusCode::FORBIDDEN
                || asked.status == StatusCode::UNAUTHORIZED
                || asked.location().starts_with("/login"),
            "{}",
            asked.status
        );
    }
    let logged = || async {
        server
            .db
            .call(|db| {
                db.prepare(
                    "SELECT subject, after FROM activity WHERE event = 'app_asked' ORDER BY id",
                )?
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap()
    };
    assert!(logged().await.is_empty());

    let shown = server.get(&mut admin, BOTTLESHIP, &page).await;
    assert_eq!(shown.status, StatusCode::OK);
    assert!(shown.body.contains("Pause everything"), "{}", shown.body);
    // Not from another site, nor by opening a link.
    let cross = server
        .send(
            &mut admin,
            Method::POST,
            BOTTLESHIP,
            post,
            &[("sec-fetch-site", "cross-site")],
            ask(71, "pause").into_bytes(),
        )
        .await;
    assert_eq!(cross.status, StatusCode::FORBIDDEN);
    // Nothing that isn't this item's own: another connection, another app's
    // action, an item that offers none, a board that isn't there.
    for form in [
        ask(72, "off"),
        ask(71, "off"),
        ask(71, "nothing"),
        ask(99, "pause"),
        format!("board={board}&tile={other}&connection=71&action=pause"),
        format!("board=9999&tile={tile}&connection=71&action=pause"),
        "board=x&tile=y&connection=z&action=pause".to_string(),
    ] {
        let refused = server.post(&mut admin, post, &form).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{form}");
    }
    assert!(logged().await.is_empty());

    // Asked: no key is saved, so nothing was sent, and that is what it says.
    let asked = server.post(&mut admin, post, &ask(71, "pause")).await;
    assert_eq!(asked.location(), format!("{page}&said=not_sent"));
    let what = "qB: Pause everything".to_string();
    assert_eq!(
        logged().await,
        [
            (what.clone(), "asked".to_string()),
            (what, "not_sent".to_string())
        ]
    );
    let said = server.get(&mut admin, BOTTLESHIP, asked.location()).await;
    assert!(said.body.contains("Nothing was sent"));

    // Not while the integration is switched off, nor from a plugin's file.
    for sql in [
        "INSERT INTO integration_switches (key, on_, changed_at) VALUES ('qbittorrent', 0, 1)",
        "DELETE FROM integration_switches",
        "UPDATE app_connections SET kind = 'sonarr' WHERE id = 71",
        "UPDATE app_connections SET kind = 'qbittorrent' WHERE id = 71",
    ] {
        server.db.call(move |db| db.execute(sql, [])).await.unwrap();
        let works = sql.starts_with("DELETE") || sql.contains("'qbittorrent' WHERE");
        let shown = server.get(&mut admin, BOTTLESHIP, &page).await;
        assert_eq!(shown.body.contains("Pause everything"), works, "{sql}");
        if !works {
            let refused = server.post(&mut admin, post, &ask(71, "pause")).await;
            assert_eq!(refused.status, StatusCode::NOT_FOUND, "{sql}");
        }
    }
    assert_eq!(logged().await.len(), 2);

    // A plugin's copy takes the built-in file's place, and never acts.
    let copy = include_str!("../integrations/qbittorrent.json")
        .replace("\"on\": \"downloads\"", "\"method_\": 1");
    assert!(bottleship::integrations::read(copy.as_bytes()).is_err());
    let mut copy: serde_json::Value =
        serde_json::from_str(include_str!("../integrations/qbittorrent.json")).unwrap();
    for action in copy["actions"].as_array_mut().unwrap() {
        for key in ["or_path", "body", "form", "on"] {
            action.as_object_mut().unwrap().remove(key);
        }
    }
    // Two ways to sign in are for built-in files only.
    assert!(bottleship::integrations::read(copy.to_string().as_bytes()).is_err());
    copy["ask"].as_object_mut().unwrap().remove("other");
    let copy = copy.to_string();
    assert!(bottleship::integrations::read(copy.as_bytes()).is_ok());
    server
        .db
        .call(move |db| {
            db.execute_batch(
                "INSERT INTO plugins (key, name, version, interface, manifest, enabled, installed_at)
                 VALUES ('mine', 'Mine', '1', 1, '{}', 1, 0);",
            )?;
            db.execute(
                "INSERT INTO plugin_files (plugin, path, kind, content_type, data)
                 VALUES ('mine', 'integrations/qbittorrent.json', 'integration', 'application/json', ?1)",
                [copy.as_bytes()],
            )?;
            bottleship::capabilities::set_grants(
                db,
                &bottleship::capabilities::Holder::Plugin("mine".into()),
                &[bottleship::capabilities::Grant::new(
                    bottleship::capabilities::Capability::AskApp,
                    "kind:qbittorrent",
                )],
                0,
            )
        })
        .await
        .unwrap();
    let shown = server.get(&mut admin, BOTTLESHIP, &page).await;
    assert!(shown.body.contains("Nothing here can be asked"));
    let refused = server.post(&mut admin, post, &ask(71, "pause")).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
    server
        .db
        .call(|db| db.execute("DELETE FROM plugins WHERE key = 'mine'", []))
        .await
        .unwrap();
    assert_eq!(logged().await.len(), 2);

    // A Co-Admin's is told to the Admin; the Admin's own isn't.
    let alerts = || async {
        server
            .db
            .call(|db| {
                db.query_row(
                    "SELECT COUNT(*) FROM event_outbox WHERE kind = 'co_admin_action'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
            })
            .await
            .unwrap()
    };
    let told = alerts().await;
    for (owner, more) in [(0, 1), (1, 1)] {
        server
            .db
            .call(move |db| {
                db.execute(
                    "UPDATE accounts SET owner = ?1 WHERE username = 'Sam'",
                    [owner],
                )
            })
            .await
            .unwrap();
        server.post(&mut admin, post, &ask(71, "pause")).await;
        assert_eq!(alerts().await, told + more, "owner {owner}");
    }
    assert_eq!(logged().await.len(), 6);

    // At most ten in a minute, the ones that failed too.
    for _ in 0..7 {
        server.post(&mut admin, post, &ask(71, "pause")).await;
    }
    let stopped = server.post(&mut admin, post, &ask(71, "pause")).await;
    assert_eq!(stopped.location(), format!("{page}&said=too_many"));
    assert_eq!(logged().await.len(), 20);

    // An hour later it still goes through: an everyday action doesn't ask for
    // the password again (#636). It is logged like the others.
    server
        .db
        .call(|db| {
            db.execute("UPDATE activity SET at = at - 3600", [])?;
            db.execute("UPDATE sessions SET created_at = created_at - 3600, confirmed_at = confirmed_at - 3600", [])
        })
        .await
        .unwrap();
    let before = logged().await.len();
    let later = server.post(&mut admin, post, &ask(71, "pause")).await;
    assert_eq!(later.status, StatusCode::SEE_OTHER, "{}", later.body);
    assert_eq!(logged().await.len(), before + 2);
}

/// App actions (step s64, 64f): the app gets the one request, with an old
/// sign-in too (#636), and its key is nowhere else. At most ten in a minute,
/// however fast they are pressed.
#[tokio::test]
async fn an_app_action_is_sent_once_and_its_key_stays_out_of_sight() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const SECRET: &str = "hush-secret-99";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = std::sync::Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let log = std::sync::Arc::clone(&log);
            tokio::spawn(async move {
                let mut buffer = vec![0; 8192];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                log.lock().unwrap().push(request);
                // It says the key back, as an odd app might.
                let body = format!("{{\"result\":true,\"note\":\"{SECRET}\"}}");
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            });
        }
    });
    let sent = || {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|request| request.contains("pausedownload"))
            .count()
    };
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Media").await;
    let added = server
        .post(
            &mut admin,
            "/admin/connections",
            &format!(
                "name=NZB&kind=nzbget&address={}&secret=nzbget%3A{SECRET}",
                encoded(&address)
            ),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let connection: i64 = server
        .db
        .call(|db| {
            let id: i64 = db.query_row(
                "SELECT id FROM app_connections WHERE name = 'NZB'",
                [],
                |row| row.get(0),
            )?;
            db.execute(
                "INSERT INTO tiles (id, dashboard_id, kind, title, options, visibility)
                 VALUES (81, (SELECT MAX(id) FROM dashboards), 'downloads', 'Loads',
                         json_object('connections', json_array(?1)), 'same')",
                [id],
            )?;
            Ok(id)
        })
        .await
        .unwrap();
    let form = format!("board={board}&tile=81&connection={connection}&action=pause");
    let page = format!("/admin/dashboards/actions?board={board}&tile=81");
    let post = "/admin/dashboards/actions";
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE sessions SET created_at = created_at - 3600, confirmed_at = confirmed_at - 3600",
                [],
            )
        })
        .await
        .unwrap();
    let done = server.post(&mut admin, post, &form).await;
    assert_eq!(done.location(), format!("{page}&said=done"));
    assert_eq!(sent(), 1);
    let mut texts = vec![done.location().to_string()];
    for path in [
        page.as_str(),
        done.location(),
        "/admin/activity",
        "/admin/connections",
    ] {
        texts.push(server.get(&mut admin, BOTTLESHIP, path).await.body);
    }
    texts.push(
        server
            .db
            .call(|db| {
                db.query_row(
                    "SELECT group_concat(subject || before || after) FROM activity WHERE event = 'app_asked'",
                    [],
                    |row| row.get::<_, String>(0),
                )
            })
            .await
            .unwrap(),
    );
    for text in &texts {
        assert!(!text.contains(SECRET), "{text}");
    }

    // Pressed many times at once, the app gets nine more, not more.
    let press = || async {
        let mut browser = Browser {
            cookies: admin.cookies.clone(),
        };
        let came = server.post(&mut browser, post, &form).await;
        usize::from(came.location().ends_with("said=too_many"))
    };
    let mut too_many = 0;
    for _ in 0..3 {
        let (a, b, c, d, e) = tokio::join!(press(), press(), press(), press(), press());
        too_many += a + b + c + d + e;
    }
    assert_eq!((sent(), too_many), (10, 6));
}

/// Home boards (step s64): someone's own, then their groups' by order, then
/// the Homepage settings; one they may not see is passed over.
#[tokio::test]
async fn home_boards_follow_the_person_then_the_group_then_the_rank() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut admin, BOTTLESHIP, "/admin").await;
    let family = server.make_group(&mut admin, "Family").await;
    let band = server.make_group(&mut admin, "Band").await;
    let mut robin = server.member(&mut admin, "Robin", Some(&family)).await;
    let mut boards = Vec::new();
    for name in ["Own", "ForFamily", "ForBand", "Secret"] {
        boards.push(add_dashboard(&server, &mut admin, name).await);
    }
    let [own, for_family, for_band, secret] = <[String; 4]>::try_from(boards).unwrap();
    for board in [&own, &for_family, &for_band] {
        server
            .post(
                &mut admin,
                "/admin/dashboards",
                &format!("id={board}&name=B{board}&access=signed_in"),
            )
            .await;
    }
    let home = |board: &str| format!("/dashboard?id={board}");
    let set =
        |group: &str, board: &str, order: i64| format!("group={group}&board={board}&order={order}");
    let groups = "/admin/landing/groups";

    // Nothing chosen: Bottleship Home. A group's board, then.
    let plain = server.get(&mut robin, BOTTLESHIP, "/").await;
    assert_eq!(plain.status, StatusCode::OK);
    for (group, board, order) in [(&family, &for_family, 9), (&band, &for_band, 5)] {
        let saved = server
            .post(&mut admin, groups, &set(group, board, order))
            .await;
        assert_eq!(saved.location(), "/admin/landing?notice=group#group-homes");
    }
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.location(),
        home(&for_family)
    );
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/landing").await;
    assert!(page.body.contains("Home boards for groups"));
    // The admin is in no group.
    assert_eq!(
        server.get(&mut admin, BOTTLESHIP, "/").await.status,
        StatusCode::OK
    );
    // In both: the lowest order counts, and a change of order alone is logged.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO group_members (group_id, account_id)
                 SELECT g.id, a.id FROM groups g, accounts a
                  WHERE g.name = 'Band' AND a.username = 'Robin'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.location(),
        home(&for_band)
    );
    let logged = || async {
        server
            .db
            .call(|db| {
                db.query_row(
                    "SELECT COUNT(*) FROM activity WHERE subject LIKE 'home board of %'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
            })
            .await
            .unwrap()
    };
    assert_eq!(logged().await, 2);
    server
        .post(&mut admin, groups, &set(&band, &for_band, 7))
        .await;
    assert_eq!(logged().await, 3);
    // Saved again as it is: nothing to log.
    server
        .post(&mut admin, groups, &set(&band, &for_band, 7))
        .await;
    assert_eq!(logged().await, 3);
    // A group's board Robin may not see is passed over.
    server
        .post(&mut admin, groups, &set(&band, &secret, 5))
        .await;
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.location(),
        home(&for_family)
    );
    // One that isn't there changes nothing.
    for (group, board) in [
        (family.as_str(), "99999"),
        (family.as_str(), "x"),
        ("99999", for_band.as_str()),
        ("x", ""),
    ] {
        let refused = server.post(&mut admin, groups, &set(group, board, 1)).await;
        assert_eq!(refused.location(), "/admin/landing", "{group} {board}");
    }
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.location(),
        home(&for_family)
    );
    // Back to the choice for their rank.
    server.post(&mut admin, groups, &set(&band, "", 1)).await;

    // Robin's own comes first, and only a board they may see.
    let board = server.get(&mut robin, BOTTLESHIP, &home(&own)).await;
    assert!(board.body.contains("Make this my home"), "{}", board.body);
    let made = server
        .post(&mut robin, "/dashboard/home", &format!("id={own}"))
        .await;
    assert_eq!(made.location(), format!("{}&notice=home_set", home(&own)));
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.location(),
        home(&own)
    );
    for hidden in [secret.as_str(), "99999", "x", ""] {
        let refused = server
            .post(&mut robin, "/dashboard/home", &format!("id={hidden}"))
            .await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{hidden}");
    }
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.location(),
        home(&own)
    );
    // Passed over while it is for admins only, and back with the access.
    for (access, there) in [("admins", &for_family), ("signed_in", &own)] {
        server
            .post(
                &mut admin,
                "/admin/dashboards",
                &format!("id={own}&name=Own&access={access}"),
            )
            .await;
        assert_eq!(
            server.get(&mut robin, BOTTLESHIP, "/").await.location(),
            home(there),
            "{access}"
        );
    }
    let board = server.get(&mut robin, BOTTLESHIP, &home(&own)).await;
    assert!(board.body.contains("Stop using this as my home"));

    // Members can't set groups' boards, and strangers have no home board.
    let before = logged().await;
    let refused = server
        .post(&mut robin, groups, &set(&family, &own, 1))
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
    assert_eq!(logged().await, before);
    let mut stranger = Browser::default();
    server
        .post(&mut stranger, "/dashboard/home", &format!("id={own}"))
        .await;
    let chosen = server
        .db
        .call(|db| {
            db.query_row("SELECT COUNT(*) FROM account_home_boards", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(chosen, 1, "Robin's, and no one else's");

    let usual = server
        .post(&mut robin, "/dashboard/home", &format!("id={own}&usual=1"))
        .await;
    assert_eq!(
        usual.location(),
        format!("{}&notice=home_usual", home(&own))
    );
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.location(),
        home(&for_family)
    );
    // A deleted board is nobody's home.
    server
        .post(
            &mut admin,
            "/admin/dashboards/delete",
            &format!("id={for_family}"),
        )
        .await;
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.status,
        StatusCode::OK
    );
}

async fn add_tile(server: &Server, admin: &mut Browser, dashboard: &str, form: &str) -> Answer {
    server
        .post(
            admin,
            "/admin/dashboard/tile/add",
            &format!("dashboard={dashboard}&{form}"),
        )
        .await
}

/// The tile numbers on a page, in order.
fn tile_order(page: &str) -> Vec<String> {
    page.split("data-tile=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_string)
        .collect()
}

/// A pretend Sonarr on a free port: answers its calendar in chunks (as
/// the real one does) when the key is right, 401 otherwise. Returns its
/// address and the requests it saw.
async fn fake_sonarr(key: &'static str) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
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
            // Header names don't depend on case (Bottleship's client sends them in
            // lower case).
            let answer = if request
                .to_ascii_lowercase()
                .contains(&format!("x-api-key: {key}\r\n").to_ascii_lowercase())
            {
                let body = r#"[{"airDateUtc":"2099-01-02T01:00:00Z","seasonNumber":38,"episodeNumber":7,"title":"Dream Scenari-Moe","series":{"title":"The Simpsons"}}]"#;
                let (first, second) = body.split_at(40);
                format!(
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
                    first.len(),
                    second.len()
                )
            } else {
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_string()
            };
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    (address, seen)
}

#[tokio::test]
async fn app_widgets_show_an_apps_news_and_never_its_key() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, seen) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={board}&name=Home&access=signed_in"),
        )
        .await;

    // A widget needs its key: refused without one.
    let form = format!(
        "kind=widget&title=Coming+up&address=https%3A%2F%2Fsonarr.example.com&service=sonarr&access=same&fetch_from={}",
        encoded(&sonarr)
    );
    let refused = add_tile(&server, &mut admin, &board, &form).await;
    assert!(refused.body.contains("Enter the app"), "{}", refused.body);
    // With it: saved, and the key is never shown again.
    let added = add_tile(&server, &mut admin, &board, &format!("{form}&secret={KEY}")).await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    assert!(!editor.body.contains(KEY));
    assert!(
        editor
            .body
            .contains("One is saved: leave empty to keep it.")
    );
    // An admins-only widget, which Robin must never see.
    add_tile(
        &server,
        &mut admin,
        &board,
        &format!(
            "kind=widget&title=Admins+only&service=sonarr&fetch_from={}&access=admins",
            encoded(&sonarr)
        ),
    )
    .await;

    // Before Bottleship has asked: "?".
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    assert!(
        page.body.contains(
            "widget-note\" title=\"Not checked yet\"><span aria-hidden=\"true\">?</span>"
        ),
        "{}",
        page.body
    );

    let dashboards =
        bottleship::dashboards::Dashboards::new(server.db.clone(), server.auth.widget_sealer());
    bottleship::widgets::fetch_all(&dashboards, now()).await;
    // Bottleship asked Sonarr with the key, from the server.
    let requests = seen.lock().unwrap().clone();
    assert!(
        requests
            .iter()
            .any(|r| r.starts_with("GET /api/v3/calendar?start="))
    );

    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    assert!(
        page.body
            .contains("<span class=\"widget-main\">The Simpsons</span>"),
        "{}",
        page.body
    );
    assert!(page.body.contains("S38E07 · Dream Scenari-Moe"));
    assert!(page.body.contains("datetime=\"2099-01-02T01:00:00Z\""));
    assert!(!page.body.contains("Admins only"));
    assert!(!page.body.contains(KEY) && !page.body.contains(&sonarr));
    let status = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={board}"),
        )
        .await;
    assert!(
        status.body.contains("\"main\":\"The Simpsons\""),
        "{}",
        status.body
    );
    assert!(!status.body.contains(KEY) && !status.body.contains("127.0.0.1"));
    assert_eq!(status.body.matches("\"id\":").count(), 1, "{}", status.body);

    // A wrong key: the admin is told why; visitors keep the last news.
    // Both tiles share Sonarr's app connection (step 29), so its key is
    // changed on the Apps page.
    let saved = server
        .post(
            &mut admin,
            "/admin/connections/save",
            &format!(
                "id=1&name=Sonarr&kind=sonarr&address={}&secret=wrongkey0000000000000000",
                encoded(&sonarr)
            ),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    bottleship::widgets::fetch_all(&dashboards, now()).await;
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    assert!(editor.body.contains("refused the key"), "{}", editor.body);
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    assert!(!page.body.contains("refused"));

    // Keys live on the apps' connections (step 29): a key moved onto
    // another connection's row doesn't open there.
    let jobs = dashboards.widget_jobs().await.unwrap();
    assert!(jobs.iter().all(|job| job.secret.is_ok()));
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, secret, secret_for, created_at)
                 SELECT 'Copied', kind, address, secret, address, 0 FROM app_connections
                 WHERE secret IS NOT NULL ORDER BY id LIMIT 1",
                [],
            )?;
            db.execute(
                "UPDATE widgets SET connection_id = last_insert_rowid()
                 WHERE tile_id = (SELECT MAX(tile_id) FROM widgets)",
                [],
            )
        })
        .await
        .unwrap();
    let jobs = dashboards.widget_jobs().await.unwrap();
    assert!(jobs.iter().any(|job| job.secret.is_err()));
}

/// #644: a tile can pick a connected app, whose address and key are used;
/// boxes left empty by other kinds don't stand in the way.
#[tokio::test]
async fn a_tile_can_use_a_connected_app() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _seen) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    // The first widget makes the connection.
    add_tile(
        &server,
        &mut admin,
        &board,
        &format!(
            "kind=widget&title=One&service=sonarr&access=same&fetch_from={}&secret={KEY}",
            encoded(&sonarr)
        ),
    )
    .await;
    let connection: i64 = server
        .db
        .call(|db| db.query_row("SELECT id FROM app_connections", [], |row| row.get(0)))
        .await
        .unwrap();
    // No address and no key typed.
    let added = add_tile(
        &server,
        &mut admin,
        &board,
        &format!("kind=widget&title=Two&service=sonarr&access=same&connection={connection}"),
    )
    .await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );
    // Another app's connection is refused.
    let refused = add_tile(
        &server,
        &mut admin,
        &board,
        &format!("kind=widget&title=Three&service=radarr&access=same&connection={connection}"),
    )
    .await;
    assert!(
        refused.body.contains("is a different app"),
        "{}",
        refused.body
    );
    // A note with the list left on a connection is still just a note.
    let note = add_tile(
        &server,
        &mut admin,
        &board,
        &format!("kind=note&title=Four&body=Hi&access=same&service=sonarr&connection={connection}"),
    )
    .await;
    assert!(
        note.location().ends_with("notice=tile_added"),
        "{}",
        note.body
    );
}

/// #651: with two connections for one app at one address, the form's pick
/// is the connection the tile gets, not the first one at that address.
#[tokio::test]
async fn a_tile_gets_the_connection_picked_on_the_form() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _seen) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    add_tile(
        &server,
        &mut admin,
        &board,
        &format!(
            "kind=widget&title=One&service=sonarr&access=same&fetch_from={}&secret={KEY}",
            encoded(&sonarr)
        ),
    )
    .await;
    // A second connection for the same app and address, with no key.
    let second: i64 = server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 SELECT 'Second', kind, address, 0 FROM app_connections",
                [],
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
        .unwrap();
    // Picked without a key of its own: refused, where it used to be put
    // on the first connection without a word.
    let pick = format!("kind=widget&title=Two&service=sonarr&access=same&connection={second}");
    add_tile(&server, &mut admin, &board, &pick).await;
    let widgets: i64 = server
        .db
        .call(|db| db.query_row("SELECT COUNT(*) FROM widgets", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(widgets, 1);
    let on_second: i64 = server
        .db
        .call(move |db| {
            db.query_row(
                "SELECT COUNT(*) FROM widgets WHERE connection_id = ?1",
                [second],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(on_second, 0);
}

/// Typed once (0.0.7): only a key typed while saving sign-in reaches Apps, so an app removed
/// there stays removed when sign-in is saved as it was.
#[tokio::test]
async fn only_a_typed_sign_in_key_is_set_up_under_apps() {
    let server = Server::new().await;
    server
        .db
        .call(|db| db.execute("UPDATE accounts SET owner = 1 WHERE username = 'Sam'", []))
        .await
        .unwrap();
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    server.proves_it().await;
    let address = encoded("http://127.0.0.1:8096");
    for (typed, apps) in [("made-up-key", 1), ("", 0), ("made-up-key", 1)] {
        let form = format!("address={address}&api_key={typed}");
        let sent = server.post(&mut admin, "/admin/jellyfin", &form).await;
        assert!(sent.location().contains("jellyfin_saved"), "{}", sent.body);
        let found: i64 = server
            .db
            .call(|db| db.query_row("SELECT COUNT(*) FROM app_connections", [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(found, apps, "after saving with {typed:?}");
        server
            .db
            .call(|db| db.execute("DELETE FROM app_connections", []))
            .await
            .unwrap();
    }
}

/// With two of one app connected, an item with no app picked and nothing typed never guesses:
/// it takes the one at its own Address, or asks.
#[tokio::test]
async fn a_tile_never_guesses_between_two_connected_apps() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (first, _) = fake_sonarr(KEY).await;
    let (second, _) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    for (name, address) in [("First", &first), ("Second", &second)] {
        let added = server
            .post(
                &mut admin,
                "/admin/connections",
                &format!(
                    "name={name}&kind=sonarr&address={}&secret={KEY}",
                    encoded(address)
                ),
            )
            .await;
        assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    }
    for form in [
        "kind=widget&title=Two&service=sonarr&access=same",
        "kind=widget&title=Two&service=sonarr&access=same&address=https%3A%2F%2Ftv.example.org",
    ] {
        let asked = add_tile(&server, &mut admin, &board, form).await;
        assert!(
            asked.body.contains("Choose one under Connected app"),
            "{}",
            asked.body
        );
    }
    let form = format!(
        "kind=widget&title=Two&service=sonarr&access=same&address={}",
        encoded(&second)
    );
    let added = add_tile(&server, &mut admin, &board, &form).await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );
    let reads: Vec<String> = server
        .db
        .call(|db| {
            db.prepare(
                "SELECT c.name FROM widgets w JOIN app_connections c ON c.id = w.connection_id",
            )?
            .query_map([], |row| row.get(0))?
            .collect()
        })
        .await
        .unwrap();
    assert_eq!(reads, ["Second"]);
}

#[tokio::test]
async fn a_saved_widget_key_is_never_sent_somewhere_new() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _) = fake_sonarr(KEY).await;
    // Another machine, as an admin who wants the key might set up.
    let (elsewhere, seen_elsewhere) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    add_tile(
        &server,
        &mut admin,
        &board,
        &format!(
            "kind=widget&title=Coming+up&service=sonarr&access=same&fetch_from={}&secret={KEY}",
            encoded(&sonarr)
        ),
    )
    .await;
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    let tile = tile_order(&editor.body)[0].clone();
    let dashboards =
        bottleship::dashboards::Dashboards::new(server.db.clone(), server.auth.widget_sealer());
    let saved_from = |dashboards: bottleship::dashboards::Dashboards| async move {
        let jobs = dashboards.widget_jobs().await.unwrap();
        (jobs[0].fetch_from.clone(), jobs[0].secret.clone())
    };

    // Pointing it elsewhere (or at another app) without typing the key
    // again is refused, and the key stays where it was typed for.
    for (service, from) in [("sonarr", &elsewhere), ("radarr", &sonarr)] {
        let refused = server
            .post(
                &mut admin,
                "/admin/dashboard/tile",
                &format!(
                    "id={tile}&title=Coming+up&service={service}&access=same&fetch_from={}",
                    encoded(from)
                ),
            )
            .await;
        assert!(
            refused.body.contains("Enter its key again"),
            "{}",
            refused.body
        );
        assert_eq!(
            saved_from(dashboards.clone()).await,
            (sonarr.clone(), Ok(Some(KEY.to_string())))
        );
    }
    bottleship::widgets::fetch_all(&dashboards, now()).await;
    assert!(seen_elsewhere.lock().unwrap().is_empty());

    // Changing only the title keeps the key.
    let kept = server
        .post(
            &mut admin,
            "/admin/dashboard/tile",
            &format!(
                "id={tile}&title=Soon&service=sonarr&access=same&fetch_from={}",
                encoded(&sonarr)
            ),
        )
        .await;
    assert!(
        kept.location().ends_with("notice=tile_saved"),
        "{}",
        kept.body
    );
    assert_eq!(
        saved_from(dashboards.clone()).await.1,
        Ok(Some(KEY.to_string()))
    );

    // With the key typed again, the move is the admin's own doing.
    let moved = server
        .post(
            &mut admin,
            "/admin/dashboard/tile",
            &format!(
                "id={tile}&title=Soon&service=sonarr&access=same&fetch_from={}&secret={KEY}",
                encoded(&elsewhere)
            ),
        )
        .await;
    assert!(
        moved.location().ends_with("notice=tile_saved"),
        "{}",
        moved.body
    );
    assert_eq!(saved_from(dashboards.clone()).await.0, elsewhere);

    // News read from the old address, arriving after the move, is dropped.
    let asked = bottleship::dashboards::Asked {
        tile: bottleship::dashboards::TileId::new(tile.parse().unwrap()),
        service: bottleship::widgets::Service::from_key("sonarr").unwrap(),
        fetch_from: sonarr.clone(),
    };
    let old_news = vec![bottleship::widgets::Line::new("Old news", "", None)];
    dashboards
        .record_widgets(vec![(asked, Ok(old_news))], now())
        .await
        .unwrap();
    let stored: Option<String> = server
        .db
        .call(|db| db.query_row("SELECT result FROM widgets", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(stored, None);
    // While the same news from where it now reads is kept.
    let asked = bottleship::dashboards::Asked {
        tile: bottleship::dashboards::TileId::new(tile.parse().unwrap()),
        service: bottleship::widgets::Service::from_key("sonarr").unwrap(),
        fetch_from: elsewhere.clone(),
    };
    let news = vec![bottleship::widgets::Line::new("New news", "", None)];
    dashboards
        .record_widgets(vec![(asked, Ok(news))], now())
        .await
        .unwrap();
    let stored: Option<String> = server
        .db
        .call(|db| db.query_row("SELECT result FROM widgets", [], |row| row.get(0)))
        .await
        .unwrap();
    assert!(stored.unwrap().contains("New news"));
}

/// Default's top of a dashboard (0.0.5): how the apps this person sees there
/// are, and which were down in the last 24 hours, with no word of the ones
/// they don't; not in other themes, nor once the board's owner turns it off.
#[tokio::test]
async fn default_says_the_last_day_only_of_apps_the_viewer_sees() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={board}&name=Home&access=signed_in"),
        )
        .await;
    for (title, access) in [("Films", "same"), ("Vault", "admins")] {
        let added = add_tile(
            &server,
            &mut admin,
            &board,
            &format!(
                "kind=app&title={title}&address=http%3A%2F%2F{title}.lan&width=1&height=1&access={access}"
            ),
        )
        .await;
        assert!(
            added.location().contains("notice=tile_added"),
            "{}",
            added.body
        );
    }
    server
        .db
        .call(|db| {
            db.execute("UPDATE tiles SET up = 1", [])?;
            db.execute("UPDATE board_apps SET up = 1", [])?;
            let found: Vec<(String, String)> = db
                .prepare("SELECT name, address FROM board_apps")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(found.len(), 2);
            for (name, address) in found {
                let asked = bottleship::boards::apps::check_address(&address, "").unwrap();
                // Films lost one answer, which is no outage; then both were
                // down for ten minutes.
                let lost = if name == "Films" { 0 } else { 1 };
                for (ago, up) in [(9_000, lost), (8_940, 1), (1_200, 0), (900, 0), (600, 1)] {
                    db.execute(
                        "INSERT INTO uptime_checks (address, at, up) VALUES (?1, ?2, ?3)",
                        (&asked, now() - ago, up),
                    )?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();

    let page = format!("/dashboard?id={board}");
    let status = format!("/dashboard/status?id={board}");
    // Default is the theme of a new site.
    let mine = server.get(&mut robin, BOTTLESHIP, &page).await.body;
    assert!(mine.contains("data-day"), "{mine}");
    assert!(mine.contains("The app here is up"), "{mine}");
    assert!(
        mine.contains("Down in the last 24 hours: Films for 10 minutes."),
        "{mine}"
    );
    assert!(!mine.contains("Vault"), "{mine}");
    // No clock arc: words only.
    assert!(!mine.contains("day-arc"), "{mine}");
    let sent = server.get(&mut robin, BOTTLESHIP, &status).await.body;
    assert!(sent.contains("Films for 10 minutes") && !sent.contains("Vault"));

    let all = server.get(&mut admin, BOTTLESHIP, &page).await.body;
    assert!(all.contains("All 2 apps here are up"), "{all}");
    assert!(all.contains("Vault for 10 minutes"), "{all}");
    // While the board is being edited it says nothing; its room stays, for
    // the globe behind it.
    let editing = server
        .get(&mut admin, BOTTLESHIP, &format!("{page}&edit=1"))
        .await
        .body;
    assert!(editing.contains("data-day"), "{editing}");
    assert!(!editing.contains("day-words"), "{editing}");

    // The board's owner can turn it off, and back on.
    let settings = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/settings?id={board}"),
        )
        .await
        .body;
    assert!(settings.contains("name=\"top_off\""), "{settings}");
    server
        .post(
            &mut admin,
            "/admin/board/settings",
            &format!("id={board}&opacity=100&top_off=1"),
        )
        .await;
    let off = server.get(&mut robin, BOTTLESHIP, &page).await.body;
    assert!(!off.contains("data-day"), "{off}");
    let sent = server.get(&mut robin, BOTTLESHIP, &status).await.body;
    assert!(!sent.contains("\"day\""), "{sent}");
    server
        .post(
            &mut admin,
            "/admin/board/settings",
            &format!("id={board}&opacity=100"),
        )
        .await;
    let on = server.get(&mut robin, BOTTLESHIP, &page).await.body;
    assert!(on.contains("data-day"), "{on}");

    // The glow around the widgets has a switch of its own there, and it stays
    // as it was saved.
    assert!(
        settings.contains("name=\"glow_off\" value=\"1\" aria"),
        "{settings}"
    );
    server
        .post(
            &mut admin,
            "/admin/board/settings",
            &format!("id={board}&opacity=100&glow_off=1"),
        )
        .await;
    let saved = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/settings?id={board}"),
        )
        .await
        .body;
    assert!(
        saved.contains("name=\"glow_off\" value=\"1\" checked"),
        "{saved}"
    );
}

/// Step 49b: a widget's numbers are kept and graphed for admins, and a
/// private tile's history is never read for someone who can't see the tile.
#[tokio::test]
async fn widget_numbers_are_kept_and_graphed_only_for_who_may_see_the_tile() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={board}&name=Home&access=signed_in"),
        )
        .await;
    // The second widget uses the key the first one saved.
    for (title, access, key) in [
        ("Shared", "same", format!("&secret={KEY}")),
        ("Private", "admins", String::new()),
    ] {
        let added = add_tile(
            &server,
            &mut admin,
            &board,
            &format!(
                "kind=widget&title={title}&service=sonarr&access={access}&fetch_from={}{key}",
                encoded(&sonarr)
            ),
        )
        .await;
        assert!(
            added.headers.contains_key("location") || added.headers.contains_key("refresh"),
            "{}",
            added.body
        );
        assert!(
            added.location().contains("notice=tile_added"),
            "{}",
            added.body
        );
    }
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    let tiles = tile_order(&editor.body);
    assert!(editor.body.contains("/admin/dashboard/tile/history?id="));
    let dashboards =
        bottleship::dashboards::Dashboards::new(server.db.clone(), server.auth.widget_sealer());
    let kept = |count: f64| bottleship::history::Kept {
        file: "sonarr 1".into(),
        numbers: vec![bottleship::history::Number {
            read: 0,
            name: "count".into(),
            value: count,
        }],
    };
    let asked = |tile: &str, from: &str| bottleship::dashboards::Asked {
        tile: bottleship::dashboards::TileId::new(tile.parse().unwrap()),
        service: bottleship::widgets::Service::from_key("sonarr").unwrap(),
        fetch_from: from.to_string(),
    };
    for (at, count) in [(now() - 180, 4.0), (now() - 60, 7.0)] {
        let results = tiles
            .iter()
            .map(|tile| (asked(tile, &sonarr), Ok((Vec::new(), kept(count)))))
            .collect();
        dashboards.record_reads(results, at).await.unwrap();
    }
    // A read from an address the tile no longer reads changes nothing.
    dashboards
        .record_reads(
            vec![(
                asked(&tiles[0], "http://127.0.0.1:9"),
                Ok((Vec::new(), kept(99.0))),
            )],
            now(),
        )
        .await
        .unwrap();

    let robin_is = bottleship::access::Viewer::Member {
        rank: bottleship::auth::Rank::User,
        groups: Vec::new(),
    };
    let history = |tile: &str, viewer: bottleship::access::Viewer| {
        let dashboards = dashboards.clone();
        let tile = bottleship::dashboards::TileId::new(tile.parse().unwrap());
        async move {
            dashboards
                .tile_history(&viewer, true, tile, now())
                .await
                .unwrap()
        }
    };
    // Robin may see the shared tile's numbers, never the private one's.
    let shared = history(&tiles[0], robin_is.clone()).await.unwrap();
    let values: Vec<f64> = shared.numbers[0].day.iter().map(|(_, v)| *v).collect();
    assert_eq!(values, [4.0, 7.0]);
    assert!(history(&tiles[1], robin_is).await.is_none());
    assert!(
        history(&tiles[1], bottleship::access::Viewer::Anonymous)
            .await
            .is_none()
    );
    assert!(
        history(&tiles[1], bottleship::access::Viewer::Admin)
            .await
            .is_some()
    );
    assert!(
        history("999999", bottleship::access::Viewer::Admin)
            .await
            .is_none()
    );

    // The page is for admins: the graph and its words.
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard/tile/history?id={}", tiles[1]),
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("<svg"), "{}", page.body);
    assert!(
        page.body
            .contains("How many: latest 7, lowest 4, highest 7")
    );
    // Robin is refused it, and sees none of its numbers.
    let refused = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/admin/dashboard/tile/history?id={}", tiles[1]),
        )
        .await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("How many"));
}

/// Where an answer sends the browser, if anywhere.
fn went_to(answer: &Answer) -> String {
    answer
        .headers
        .get("location")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string()
}

/// Step 49c: alert rules on a widget's numbers are for admins only, and
/// the Admin is told when a Co-Admin deletes one of theirs.
#[tokio::test]
async fn number_rules_are_for_admins_and_the_admin_hears_of_co_admin_deletes() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO accounts (username, username_key, password_hash, role, rank, created_at)
                 SELECT 'Lee', 'lee', password_hash, 'admin', 'user', created_at
                   FROM accounts WHERE username = 'Sam'",
                [],
            )
        })
        .await
        .unwrap();
    let mut lee = server.signed_in("Lee", PASSWORD).await;
    let board = add_dashboard(&server, &mut sam, "Home").await;
    let added = add_tile(
        &server,
        &mut sam,
        &board,
        &format!(
            "kind=widget&title=Queue&service=sonarr&access=admins&fetch_from={}&secret={KEY}",
            encoded(&sonarr)
        ),
    )
    .await;
    assert!(
        added.location().contains("notice=tile_added"),
        "{}",
        added.body
    );
    let editor = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    let tile = tile_order(&editor.body)[0].clone();
    let dashboards =
        bottleship::dashboards::Dashboards::new(server.db.clone(), server.auth.widget_sealer());
    let asked = bottleship::dashboards::Asked {
        tile: bottleship::dashboards::TileId::new(tile.parse().unwrap()),
        service: bottleship::widgets::Service::from_key("sonarr").unwrap(),
        fetch_from: sonarr.clone(),
    };
    let kept = bottleship::history::Kept {
        file: "sonarr 1".into(),
        numbers: vec![bottleship::history::Number {
            read: 0,
            name: "count".into(),
            value: 4.0,
        }],
    };
    dashboards
        .record_reads(vec![(asked, Ok((Vec::new(), kept)))], now() - 60)
        .await
        .unwrap();
    let series: i64 = server
        .db
        .call(|db| db.query_row("SELECT id FROM number_series", [], |row| row.get(0)))
        .await
        .unwrap();
    let rules = || async {
        server
            .db
            .call(|db| {
                db.query_row("SELECT COUNT(*) FROM number_rules", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .await
            .unwrap()
    };
    let form = format!("tile={tile}&series={series}&direction=above&value=50&for=5&clear=10");
    let history = format!("/admin/dashboard/tile/history?id={tile}");

    // Robin, a member, can neither make a rule nor see the page.
    let refused = server
        .post(&mut robin, "/admin/dashboard/tile/rule/add", &form)
        .await;
    assert!(!went_to(&refused).contains("rule_added"));
    assert_eq!(rules().await, 0);
    let page = server.get(&mut robin, BOTTLESHIP, &history).await;
    assert_ne!(page.status, StatusCode::OK);
    assert!(!page.body.contains("Alert rules"));

    // Sam, the Admin, makes one; the page lists it, and says the tile is
    // private and no place gets number alerts yet.
    let made = server
        .post(&mut sam, "/admin/dashboard/tile/rule/add", &form)
        .await;
    assert!(
        made.location().contains("notice=rule_added"),
        "{}",
        made.body
    );
    assert_eq!(rules().await, 1);
    let page = server.get(&mut sam, BOTTLESHIP, &history).await;
    assert!(page.body.contains("Alert rules"));
    assert!(
        page.body
            .contains("above 50 for 5 minutes, back to normal after 10 minutes")
    );
    assert!(
        page.body.contains("isn&#39;t for everyone") || page.body.contains("isn't for everyone")
    );
    assert!(page.body.contains("No place gets number alerts yet"));
    // A value that isn't a number, or minutes not on the menu, is refused.
    for bad in [
        form.replace("value=50", "value=inf"),
        form.replace("for=5", "for=7"),
    ] {
        let refused = server
            .post(&mut sam, "/admin/dashboard/tile/rule/add", &bad)
            .await;
        assert!(!went_to(&refused).contains("rule_added"), "{bad}");
    }
    assert_eq!(rules().await, 1);

    // Robin can't delete it either.
    let rule: i64 = server
        .db
        .call(|db| db.query_row("SELECT id FROM number_rules", [], |row| row.get(0)))
        .await
        .unwrap();
    let delete = format!("tile={tile}&rule={rule}");
    server
        .post(&mut robin, "/admin/dashboard/tile/rule/delete", &delete)
        .await;
    assert_eq!(rules().await, 1);

    // Lee, a Co-Admin, may delete the Admin's rule; the Admin is told.
    let deleted = server
        .post(&mut lee, "/admin/dashboard/tile/rule/delete", &delete)
        .await;
    assert!(
        deleted.location().contains("notice=rule_deleted"),
        "{}",
        deleted.body
    );
    assert_eq!(rules().await, 0);
    let told: Vec<String> = server
        .db
        .call(|db| {
            db.prepare("SELECT subject FROM event_outbox WHERE kind = 'co_admin_action'")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("Lee deleted a number alert rule Sam made: Queue: How many above 50")
    );

    // A Co-Admin deleting their own rule tells no one.
    server
        .post(&mut lee, "/admin/dashboard/tile/rule/add", &form)
        .await;
    let rule: i64 = server
        .db
        .call(|db| db.query_row("SELECT id FROM number_rules", [], |row| row.get(0)))
        .await
        .unwrap();
    server
        .post(
            &mut lee,
            "/admin/dashboard/tile/rule/delete",
            &format!("tile={tile}&rule={rule}"),
        )
        .await;
    assert_eq!(rules().await, 0);
    let told: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM event_outbox WHERE kind = 'co_admin_action'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(told, 1);
}

#[tokio::test]
async fn a_server_health_tile_shows_a_machine_only_to_whom_the_admin_allows() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;
    // Lee is a Co-Admin (an admin who isn't the owner).
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO accounts (username, username_key, password_hash, role, rank, created_at)
                 SELECT 'Lee', 'lee', password_hash, 'admin', 'user', created_at
                   FROM accounts WHERE username = 'Sam'",
                [],
            )
        })
        .await
        .unwrap();
    let mut lee = server.signed_in("Lee", PASSWORD).await;

    // Two paired machines: Sam's, and Lee's. Sam's has a reading and a
    // warning.
    let at = now();
    let (sams, lees) = server
        .db
        .call(move |db| {
            let account = |name: &str| -> rusqlite::Result<bottleship::auth::AccountId> {
                db.query_row("SELECT id FROM accounts WHERE username = ?1", [name], |row| {
                    row.get(0).map(bottleship::auth::AccountId::new)
                })
            };
            let (sams, _) =
                bottleship::machines::add_by(db, "Media server", Some(account("Sam")?), at)?
                    .unwrap();
            let (lees, _) =
                bottleship::machines::add_by(db, "Lee's Pi", Some(account("Lee")?), at)?.unwrap();
            db.execute(
                "UPDATE machines SET ghostship_key = randomblob(32), paired_at = ?1, last_seen = ?1",
                [at],
            )?;
            db.execute(
                "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1,
                                            uptime, disks, temperatures)
                 VALUES (?1, ?2, 23.4, 2147483648, 8589934592, 0.5, 100,
                         '[{\"name\":\"/\",\"used\":91,\"total\":100}]',
                         '[{\"name\":\"cpu_thermal\",\"celsius\":54.4}]')",
                (&sams, at),
            )?;
            db.execute(
                "INSERT INTO machine_conditions (machine_id, kind, subject, level, detail,
                                                 first_seen, last_seen)
                 VALUES (?1, 'disk', '/', 'warning', 'The disk / is 91 % full', ?2, ?2),
                        (?1, 'container', 'sonarr', 'warning', 'Sonarr keeps restarting', ?2, ?2),
                        (?1, 'container', 'watchdog: sonarr', 'critical',
                         'Sonarr can be opened around the gate', ?2, ?2)",
                (&sams, at),
            )?;
            Ok((sams, lees))
        })
        .await
        .unwrap();
    let family = add_dashboard(&server, &mut sam, "Family").await;
    server
        .post(
            &mut sam,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=signed_in"),
        )
        .await;

    // No machine chosen: refused, saying what to do.
    let refused = add_tile(
        &server,
        &mut sam,
        &family,
        "kind=machine&title=Server&access=same",
    )
    .await;
    assert!(
        refused.body.contains("Choose a host for this tile"),
        "{}",
        refused.body
    );
    // "Whoever sees the dashboard" becomes admins only, and Sam is told.
    let added = add_tile(
        &server,
        &mut sam,
        &family,
        &format!("kind=machine&title=Server&machine={sams}&width=1&height=3&access=same"),
    )
    .await;
    assert!(
        added
            .location()
            .ends_with("notice=tile_added_machine_private"),
        "{}",
        added.body
    );
    let page = server
        .get(&mut sam, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    for shown in [
        "Server",
        "The disk / is 91 % full",
        "Warning",
        "Processor",
        "23 %",
        "Memory",
        "2.0 GB of 8.0 GB",
        "cpu_thermal",
        "54 °C",
    ] {
        assert!(page.body.contains(shown), "{shown}");
    }
    // Robin, who may not see the machine, sees neither the tile nor its
    // health, on the page or from the script's status address.
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    for hidden in ["Server", "91 %", "Processor", "cpu_thermal"] {
        assert!(!page.body.contains(hidden), "{hidden}");
    }
    let status = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={family}"),
        )
        .await;
    assert_eq!(status.body, "{\"tiles\":[],\"widgets\":[]}");

    // Lee, a Co-Admin, can't show Sam's machine to members, on a new tile
    // or by widening one; admins only is fine. Lee's own machine is Lee's
    // to show.
    let refused = add_tile(
        &server,
        &mut lee,
        &family,
        &format!("kind=machine&title=Peek&machine={sams}&access=signed_in"),
    )
    .await;
    assert!(
        refused.body.contains("counts as the Admin's"),
        "{}",
        refused.body
    );
    let added = add_tile(
        &server,
        &mut lee,
        &family,
        &format!("kind=machine&title=Peek&machine={sams}&access=admins"),
    )
    .await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );
    let widened = server
        .post(
            &mut lee,
            "/admin/dashboard/tile",
            &format!("id=2&title=Peek&machine={sams}&access=signed_in&width=1&height=1"),
        )
        .await;
    assert!(
        widened.body.contains("counts as the Admin's"),
        "{}",
        widened.body
    );
    let added = add_tile(
        &server,
        &mut lee,
        &family,
        &format!("kind=machine&title=Pi&machine={lees}&access=signed_in"),
    )
    .await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );

    // Sam shows the Media server to everyone signed in; Robin sees it now.
    let saved = server
        .post(
            &mut sam,
            "/admin/dashboard/tile",
            &format!("id=1&title=Server&machine={sams}&access=signed_in&width=1&height=3"),
        )
        .await;
    assert!(
        saved.location().ends_with("notice=tile_saved"),
        "{}",
        saved.body
    );
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains("The disk / is 91 % full"));
    assert!(page.body.contains("23 %"));
    assert!(
        !page.body.contains("Peek"),
        "the admins-only tile stays hidden"
    );
    let status = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={family}"),
        )
        .await;
    assert!(status.body.contains("\"id\":1,"), "{}", status.body);
    assert!(status.body.contains("Processor"), "{}", status.body);
    assert!(!status.body.contains("\"id\":2,"), "{}", status.body);
    // Lee may rename that tile, as long as it shows no one more.
    let renamed = server
        .post(
            &mut lee,
            "/admin/dashboard/tile",
            &format!("id=1&title=Media&machine={sams}&access=signed_in&width=1&height=3"),
        )
        .await;
    assert!(
        renamed.location().ends_with("notice=tile_saved"),
        "{}",
        renamed.body
    );
    // ...but not "same as the dashboard" (a different rule), nor point it at
    // another of the Admin's machines.
    let refused = server
        .post(
            &mut lee,
            "/admin/dashboard/tile",
            &format!("id=1&title=Media&machine={sams}&access=same&width=1&height=3"),
        )
        .await;
    assert!(
        refused.body.contains("counts as the Admin's"),
        "{}",
        refused.body
    );
    let backup = server
        .db
        .call(move |db| {
            let (id, _) = bottleship::machines::add_by(
                db,
                "Backup box",
                Some(bottleship::auth::AccountId::new(1)),
                at,
            )?
            .unwrap();
            Ok(id)
        })
        .await
        .unwrap();
    let refused = server
        .post(
            &mut lee,
            "/admin/dashboard/tile",
            &format!("id=1&title=Media&machine={backup}&access=signed_in&width=1&height=3"),
        )
        .await;
    assert!(
        refused.body.contains("counts as the Admin's"),
        "{}",
        refused.body
    );
    // Nor change who sees the dashboard itself, which would change who sees
    // the machine; Sam can.
    let refused = server
        .post(
            &mut lee,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=everyone&public_ok=1"),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(
        refused.body.contains("The tile &quot;Media&quot;"),
        "{}",
        refused.body
    );
    let saved = server
        .post(
            &mut sam,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=power_users"),
        )
        .await;
    assert_eq!(saved.location(), "/admin/dashboards?notice=saved");
    server
        .post(
            &mut sam,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=signed_in"),
        )
        .await;
    // A wide tile shows full disks and heat, never which containers are in
    // trouble nor the watchdog's findings. An admins-only tile shows
    // containers in trouble; the watchdog stays on the Hosts page.
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains("The disk / is 91 % full"));
    for hidden in ["keeps restarting", "around the gate", "sonarr"] {
        assert!(!page.body.contains(hidden), "{hidden}");
    }
    let status = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={family}"),
        )
        .await;
    for hidden in ["keeps restarting", "around the gate", "sonarr"] {
        assert!(!status.body.contains(hidden), "{hidden}");
    }
    let page = server
        .get(&mut sam, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(
        page.body.contains("Sonarr keeps restarting"),
        "the admins-only tile"
    );
    assert!(!page.body.contains("around the gate"));

    // Silent: not heard from for an hour. The tile says since when, and no
    // longer shows numbers as if they were now; the warning stays.
    let quiet = sams.clone();
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE machines SET last_seen = ?1 WHERE id = ?2",
                (at - 3600, &quiet),
            )
        })
        .await
        .unwrap();
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains("Not heard from since"), "{}", page.body);
    assert!(page.body.contains("The disk / is 91 % full"));
    assert!(!page.body.contains("Processor"));
    // Heard from, but its last reading is old: said so, without numbers.
    let stale = sams.clone();
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE machines SET last_seen = ?1 WHERE id = ?2",
                (at, &stale),
            )?;
            db.execute(
                "UPDATE machine_stats SET at = ?1 WHERE machine_id = ?2",
                (at - 3600, &stale),
            )
        })
        .await
        .unwrap();
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains("No new readings since"), "{}", page.body);
    assert!(!page.body.contains("Processor"));
    // Lee's Pi has never sent a reading.
    assert!(page.body.contains("No readings yet."));

    // Removed: the tile says so and shows nothing of it.
    let gone = sams.clone();
    server
        .db
        .call(move |db| bottleship::machines::remove(db, &gone))
        .await
        .unwrap();
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains("This host is no longer here."));
    assert!(!page.body.contains("91 %"));
    let refused = server
        .post(
            &mut sam,
            "/admin/dashboard/tile",
            &format!("id=1&title=Media&machine={sams}&access=signed_in&width=1&height=3"),
        )
        .await;
    assert!(
        refused.body.contains("Choose a host for this tile"),
        "{}",
        refused.body
    );
}

/// Step 48 (64a): a board is drawn on its grid, and its stylesheet places
/// only what the visitor may see. Robin's copy says nothing about the
/// admins-only tile, not even its number; the admin's places both.
#[tokio::test]
async fn a_board_is_drawn_on_its_grid_and_its_stylesheet_hides_what_is_not_yours() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let family = add_dashboard(&server, &mut admin, "Family").await;
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=signed_in"),
        )
        .await;
    for form in [
        "kind=note&title=Shared&body=Hi&width=2&height=1&access=same",
        "kind=note&title=Secret&body=Admins&width=1&height=1&access=admins",
    ] {
        let added = add_tile(&server, &mut admin, &family, form).await;
        assert!(
            added.location().ends_with("notice=tile_added"),
            "{form}: {}",
            added.body
        );
    }
    let order = tile_order(
        &server
            .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={family}"))
            .await
            .body,
    );
    assert_eq!(order.len(), 2, "{order:?}");
    let (shared, secret) = (&order[0], &order[1]);

    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("class=\"board-grid\""), "{}", page.body);
    assert!(page.body.contains(&format!("id=\"i{shared}\"")));
    assert!(
        page.body
            .contains(&format!("/dashboard/board.css?id={family}"))
    );
    assert!(!page.body.contains("Secret"));

    let css = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={family}"),
        )
        .await;
    assert_eq!(css.status, StatusCode::OK);
    // Mobile first, then Base from 768 px; the shared tile is 2 wide on the
    // old form, so 4 cells on Base and all 3 of Mobile's.
    assert!(
        css.body
            .contains(&format!("#i{shared}{{grid-area:1/1/span 1/span 3}}")),
        "{}",
        css.body
    );
    assert!(
        css.body.contains("@media (min-width:768px)"),
        "{}",
        css.body
    );
    assert!(
        css.body
            .contains(&format!("#i{shared}{{grid-area:1/1/span 1/span 4}}")),
        "{}",
        css.body
    );
    assert!(!css.body.contains(&format!("#i{secret}")), "{}", css.body);

    let admins_css = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={family}"),
        )
        .await;
    assert!(
        admins_css.body.contains(&format!("#i{secret}{{")),
        "{}",
        admins_css.body
    );

    // A board Robin may not see has no stylesheet either.
    let servers = add_dashboard(&server, &mut admin, "Server").await;
    let hidden = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={servers}"),
        )
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
}

/// The edit-mode state an admin's board page carries, decoded from its
/// `data-board-state` attribute.
fn board_state(page: &str) -> serde_json::Value {
    let start = page.find("data-board-state=\"").expect("edit mode's state") + 18;
    let end = start + page[start..].find('"').expect("end of the state");
    let raw = page[start..end]
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    serde_json::from_str(&raw).expect("state is JSON")
}

/// The new editor (2026-12-11). In edit mode the view's buttons and "Make
/// this my home" go, one button saves and stops editing, and a saved board comes back with a toast instead of a line
/// above the board. The save is posted for real to the save endpoint, and
/// only an admin gets edit mode: a member and a signed-out visitor get the
/// plain board, and edit mode keeps the forms for people without JavaScript.
#[tokio::test]
async fn edit_mode_shows_its_tools_to_admins_only_and_a_save_comes_back_with_a_toast() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let family = add_dashboard(&server, &mut admin, "Family").await;
    add_tile(
        &server,
        &mut admin,
        &family,
        "kind=note&title=KeptAfterSave&body=Hi&width=1&height=1&access=same",
    )
    .await;
    let view = server
        .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(view.body.contains("edit=1"), "a button opens edit mode");
    assert!(!view.body.contains("data-board-save"), "{}", view.body);
    assert!(!view.body.contains("data-toast"), "{}", view.body);

    let edit = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard?id={family}&edit=1"),
        )
        .await;
    let body = &edit.body;
    assert!(body.contains("data-board-controls"), "{body}");
    assert!(body.contains("data-board-save"), "{body}");
    assert!(body.contains("Save board"), "{body}");
    assert!(!body.contains("role=\"toolbar\""), "{body}");
    assert!(!body.contains("Make this my home"), "{body}");
    assert!(
        body.contains("<noscript>") && body.contains("Edit without JavaScript"),
        "the forms for people without JavaScript: {body}"
    );

    // Post a real save (the page's own state, nothing changed) and check
    // what it answers and what the board then shows.
    let state = board_state(body);
    let tab = state["tabs"][0]["id"].as_i64().unwrap();
    let item = &state["items"][0];
    let save = serde_json::json!({
        "board": family.parse::<i64>().unwrap(),
        "changes": state["changes"].as_i64().unwrap(),
        "tabs": [{"id": tab, "name": "Moved"}],
        "containers": [],
        "items": [{"id": item["id"], "places": item["places"].as_object().unwrap().iter()
            .map(|(layout, p)| serde_json::json!({
                "layout": layout.parse::<i64>().unwrap(), "parent": p["parent"],
                "x": p["x"], "y": p["y"], "w": p["w"], "h": p["h"]}))
            .collect::<Vec<_>>()}]
    })
    .to_string();
    let answer = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", save.as_bytes())],
        )
        .await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
    let saved = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard?id={family}&notice=board_saved"),
        )
        .await;
    assert!(saved.body.contains("data-toast"), "{}", saved.body);
    assert!(saved.body.contains("role=\"status\""), "{}", saved.body);
    assert!(
        saved.body.contains("data-text=\"Changes saved.\""),
        "the script fills the empty region: {}",
        saved.body
    );
    assert!(
        saved.body.contains("<noscript>") && saved.body.contains("Changes saved."),
        "without the script it is an ordinary notice: {}",
        saved.body
    );
    assert!(
        saved.body.contains("KeptAfterSave"),
        "the saved board still shows its card"
    );

    // A member never gets edit mode's tools.
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let theirs = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard?id={family}&edit=1"),
        )
        .await;
    assert!(
        !theirs.body.contains("data-board-controls"),
        "{}",
        theirs.body
    );
    assert!(!theirs.body.contains("<noscript>"), "{}", theirs.body);
    // Nor does a signed-out visitor.
    let mut visitor = Browser::default();
    let outside = server
        .get(
            &mut visitor,
            BOTTLESHIP,
            &format!("/dashboard?id={family}&edit=1"),
        )
        .await;
    assert!(
        !outside.body.contains("data-board-controls"),
        "{}",
        outside.body
    );
    assert!(!outside.body.contains("Edit without JavaScript"));
}

/// The editor itself (static/board-edit.js and its styles): no dashed
/// outlines on the cards (only empty cells have them), and a card's menu
/// button only shows when the card is pointed at or focused, so it never
/// takes room from the name.
#[test]
fn the_editor_draws_nothing_over_the_cards() {
    let root = env!("CARGO_MANIFEST_DIR");
    let script = std::fs::read_to_string(format!("{root}/static/board-edit.js")).unwrap();
    assert!(
        script.contains("aria-describedby"),
        "cards point at a short hint"
    );
    assert!(
        !script.contains("\"board-how-to\""),
        "not at the whole how-to"
    );
    assert!(
        script.contains("notice=board_saved"),
        "a saved board comes back with a toast"
    );
    let css = std::fs::read_to_string(format!("{root}/static/bottleship.css")).unwrap();
    for rule in css.split('}') {
        // Comments say what was taken away; only the rule itself counts.
        let rule = rule.rsplit("*/").next().unwrap_or("");
        let selector = rule.split('{').next().unwrap_or("");
        if selector.contains("[data-editing]") {
            assert!(
                !rule.contains("dashed"),
                "no dashed outline in edit mode: {rule}"
            );
        }
    }
    // Whitespace-free, so a reformat doesn't break it.
    let squashed: String = css.split_whitespace().collect();
    assert!(
        squashed.contains(">.board-card-menu:not([open])>summary{opacity:0;"),
        "the card menu's button hides until the card is pointed at or focused"
    );
    assert!(
        squashed.contains("@media(pointer:coarse){")
            && squashed.contains(">.board-card-menu>summary{opacity:1;}"),
        "on touch screens it is always there"
    );
}

/// Step 48 (64b): edit mode saves the whole board at once. A tile moves, a
/// clock is added in a new tab, a tile is removed; a save from a page drawn
/// before that is refused (409) and changes nothing; a member can't save;
/// overlapping places are refused with words for the page.
#[tokio::test]
async fn edit_mode_saves_the_whole_board_and_refuses_stale_or_bad_saves() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let family = add_dashboard(&server, &mut admin, "Family").await;
    for form in [
        "kind=note&title=Keep&body=Hi&width=1&height=1&access=same",
        "kind=note&title=Drop&body=Bye&width=1&height=1&access=same",
    ] {
        add_tile(&server, &mut admin, &family, form).await;
    }
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard?id={family}&edit=1"),
        )
        .await;
    assert!(page.body.contains("/static/board-edit.js"), "{}", page.body);
    let state = board_state(&page.body);
    let tab = state["tabs"][0]["id"].as_i64().unwrap();
    let layouts: Vec<i64> = state["layouts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|layout| layout["id"].as_i64().unwrap())
        .collect();
    let keep = state["items"][0]["id"].as_i64().unwrap();
    let changes = state["changes"].as_i64().unwrap();
    let place = |parent: serde_json::Value, x: u16, w: u16| -> Vec<serde_json::Value> {
        layouts
            .iter()
            .map(|layout| serde_json::json!({"layout": layout, "parent": parent, "x": x, "y": 0, "w": w, "h": 1}))
            .collect()
    };
    let save = |changes: i64, keep_x: u16, clock_x: u16| {
        serde_json::json!({
            "board": family.parse::<i64>().unwrap(), "changes": changes,
            "tabs": [{"id": tab, "name": "Home"}, {"id": "n1", "name": "Clocks"}],
            "containers": [],
            "items": [
                {"id": keep, "places": place(serde_json::json!(tab), keep_x, 1)},
                {"id": "n2", "kind": "clock", "title": "Tokyo", "options": {"showDate": false},
                 "places": place(serde_json::json!("n1"), clock_x, 2)}
            ]
        })
        .to_string()
    };

    let body = save(changes, 2, 0);
    let refused = server
        .upload(
            &mut robin,
            "/admin/board/save",
            &[Part::File("board", "board.json", body.as_bytes())],
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let saved = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", body.as_bytes())],
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT, "{}", saved.body);

    let page = server
        .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains(">Clocks<"), "{}", page.body);
    assert!(!page.body.contains("Drop"));
    // A clock with no zone of its own ticks in the viewer's (#288). It is on
    // the Clocks tab: open that tab by its own link.
    let clocks_tab = page
        .body
        .split("<a href=\"")
        .skip(1)
        .find(|rest| rest.contains("\">Clocks<"))
        .and_then(|rest| rest.split('"').next())
        .map(|href| href.replace("&amp;", "&"))
        .expect("the Clocks tab's link");
    let clocks = server.get(&mut admin, BOTTLESHIP, &clocks_tab).await;
    assert!(
        clocks.body.contains("data-clock-viewer=\"1\""),
        "{}",
        clocks.body
    );
    let css = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={family}"),
        )
        .await;
    assert!(
        css.body
            .contains(&format!("#i{keep}{{grid-area:1/3/span 1/span 1}}")),
        "{}",
        css.body
    );

    // The same save again comes from a page drawn before the first one.
    let stale = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", body.as_bytes())],
        )
        .await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "{}", stale.body);
    assert!(
        stale.body.contains("changed somewhere else"),
        "{}",
        stale.body
    );

    // Overlapping places are refused, with the item named.
    let state = board_state(
        &server
            .get(
                &mut admin,
                BOTTLESHIP,
                &format!("/dashboard?id={family}&edit=1"),
            )
            .await
            .body,
    );
    let changes = state["changes"].as_i64().unwrap();
    let tabs = state["tabs"].as_array().unwrap();
    let clocks_tab = tabs[1]["id"].as_i64().unwrap();
    let clock = state["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "clock")
        .map(|item| item["id"].as_i64().unwrap())
        .unwrap();
    let overlapping = serde_json::json!({
        "board": family.parse::<i64>().unwrap(), "changes": changes,
        "tabs": [{"id": tab, "name": "Home"}, {"id": clocks_tab, "name": "Clocks"}],
        "containers": [],
        "items": [
            {"id": keep, "places": place(serde_json::json!(tab), 0, 2)},
            {"id": clock, "places": place(serde_json::json!(tab), 1, 2)}
        ]
    })
    .to_string();
    let bad = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", overlapping.as_bytes())],
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    assert!(bad.body.contains("overlaps something"), "{}", bad.body);
}

/// Step 48 (64b): without JavaScript, edit mode's forms move an item, add a
/// tab and a clock, refuse a form drawn before another change, and remove
/// an item after asking; each goes through the same check as a full save.
#[tokio::test]
async fn the_board_can_be_edited_without_javascript() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let family = add_dashboard(&server, &mut admin, "Family").await;
    add_tile(
        &server,
        &mut admin,
        &family,
        "kind=note&title=Keep&body=Hi&width=1&height=1&access=same",
    )
    .await;
    let edit_page = format!("/dashboard?id={family}&edit=1");
    let page = server.get(&mut admin, BOTTLESHIP, &edit_page).await;
    assert!(page.body.contains("<noscript>"), "{}", page.body);
    assert!(
        page.body.contains("Edit without JavaScript"),
        "{}",
        page.body
    );
    let state = board_state(&page.body);
    let tab = state["tabs"][0]["id"].as_i64().unwrap();
    let keep = state["items"][0]["id"].as_i64().unwrap();
    let first_changes = state["changes"].as_i64().unwrap();
    let layouts: Vec<i64> = state["layouts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|layout| layout["id"].as_i64().unwrap())
        .collect();
    let list: Vec<String> = layouts.iter().map(i64::to_string).collect();
    let mut place = format!(
        "do=place&board={family}&changes={first_changes}&tab={tab}&item={keep}&parent={tab}&layouts={}",
        list.join("%2C")
    );
    for layout in &layouts {
        place.push_str(&format!(
            "&x_{layout}=3&y_{layout}=1&w_{layout}=1&h_{layout}=1"
        ));
    }

    let refused = server.post(&mut robin, "/admin/board/edit", &place).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let moved = server.post(&mut admin, "/admin/board/edit", &place).await;
    assert!(
        moved.location().contains("edit_notice=saved"),
        "{}",
        moved.location()
    );
    let css = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={family}"),
        )
        .await;
    assert!(
        css.body
            .contains(&format!("#i{keep}{{grid-area:1/3/span 1/span 1}}")),
        "{}",
        css.body
    );

    // The same form again was drawn before that change.
    let stale = server.post(&mut admin, "/admin/board/edit", &place).await;
    assert!(
        stale.location().contains("edit_notice=stale"),
        "{}",
        stale.location()
    );
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("{edit_page}&edit_notice=stale"),
        )
        .await;
    assert!(
        page.body.contains("changed somewhere else"),
        "{}",
        page.body
    );

    let changes = board_state(&page.body)["changes"].as_i64().unwrap();
    let added = server
        .post(
            &mut admin,
            "/admin/board/edit",
            &format!("do=tab&board={family}&changes={changes}&tab={tab}&name=Clocks"),
        )
        .await;
    assert!(
        added.location().contains("edit_notice=saved"),
        "{}",
        added.location()
    );
    let page = server.get(&mut admin, BOTTLESHIP, &edit_page).await;
    assert!(page.body.contains(">Clocks<"), "{}", page.body);

    // Only kinds that are all options can be added here; a clock's settings
    // page comes next.
    let changes = board_state(&page.body)["changes"].as_i64().unwrap();
    let app = server
        .post(
            &mut admin,
            "/admin/board/edit",
            &format!("do=item&board={family}&changes={changes}&tab={tab}&kind=app&title=Sonarr"),
        )
        .await;
    assert!(
        app.location().contains("edit_notice=not_addable"),
        "{}",
        app.location()
    );
    let clock = server
        .post(
            &mut admin,
            "/admin/board/edit",
            &format!("do=item&board={family}&changes={changes}&tab={tab}&kind=clock&title=Kitchen"),
        )
        .await;
    assert!(
        clock.location().starts_with("/admin/board/item?id="),
        "{}",
        clock.location()
    );
    let page = server.get(&mut admin, BOTTLESHIP, &edit_page).await;
    assert!(page.body.contains("Kitchen"), "{}", page.body);

    // Removing asks first.
    let changes = board_state(&page.body)["changes"].as_i64().unwrap();
    let ask = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/remove?board={family}&item={keep}&changes={changes}"),
        )
        .await;
    assert!(ask.body.contains("Remove this item?"), "{}", ask.body);
    let removed = server
        .post(
            &mut admin,
            "/admin/board/edit",
            &format!("do=remove&board={family}&changes={changes}&item={keep}"),
        )
        .await;
    assert!(
        removed.location().contains("edit_notice=saved"),
        "{}",
        removed.location()
    );
    let page = server
        .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(!page.body.contains(">Keep<"), "{}", page.body);
    assert!(page.body.contains("Kitchen"), "{}", page.body);
}

/// Step 48 (64d, 64e): the item settings page and the board settings page
/// are reachable (the no-JavaScript "Add item" goes to the first), a bad
/// option is refused with the form shown again, and members are kept out.
#[tokio::test]
async fn the_item_and_board_settings_pages_are_routed_and_admin_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let family = add_dashboard(&server, &mut admin, "Family").await;
    let edit_page = format!("/dashboard?id={family}&edit=1");
    let state = board_state(&server.get(&mut admin, BOTTLESHIP, &edit_page).await.body);
    let tab = state["tabs"][0]["id"].as_i64().unwrap();
    let changes = state["changes"].as_i64().unwrap();

    // The "Add item" form lands on the new item's settings page.
    let added = server
        .post(
            &mut admin,
            "/admin/board/edit",
            &format!("do=item&board={family}&changes={changes}&tab={tab}&kind=clock&title=Kitchen"),
        )
        .await;
    assert!(
        added.location().starts_with("/admin/board/item?id="),
        "{}",
        added.location()
    );
    let item_page = added.location().to_string();
    let page = server.get(&mut admin, BOTTLESHIP, &item_page).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("Kitchen"), "{}", page.body);

    // A bad option (a time zone that isn't one) is refused, and the form
    // comes back with the problem.
    let tile = item_page.trim_start_matches("/admin/board/item?id=");
    let refused = server
        .post(
            &mut admin,
            "/admin/board/item",
            &format!("id={tile}&title=Kitchen&o_timezone=Mars%2FOlympus&o_useCustomTimezone=1"),
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(
        refused.body.contains("choose a time zone from the list"),
        "{}",
        refused.body
    );

    // The board's own settings page opens, and a bad look is refused.
    let settings = format!("/admin/board/settings?id={family}");
    let page = server.get(&mut admin, BOTTLESHIP, &settings).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let refused = server
        .post(
            &mut admin,
            "/admin/board/settings",
            &format!("id={family}&opacity=101&container_opacity=101&item_radius=md"),
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(
        refused.body.contains("Enter a whole number from 0 to 100.")
            && refused
                .body
                .contains("Enter a whole number from 0 to 100, or leave it empty."),
        "{}",
        refused.body
    );

    // A member gets neither page, nor may send either form.
    for path in [item_page.as_str(), settings.as_str()] {
        let answer = server.get(&mut robin, BOTTLESHIP, path).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{path}");
    }
    for (path, form) in [
        ("/admin/board/item", format!("id={tile}&title=Mine")),
        ("/admin/board/settings", format!("id={family}&opacity=50")),
    ] {
        let answer = server.post(&mut robin, path, &form).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{path}");
    }
}

/// Adds an item from the no-JavaScript form; returns its number.
async fn add_item(server: &Server, admin: &mut Browser, board: &str, kind: &str) -> String {
    let page = server
        .get(admin, BOTTLESHIP, &format!("/dashboard?id={board}&edit=1"))
        .await;
    let state = board_state(&page.body);
    let tab = state["tabs"][0]["id"].as_i64().unwrap();
    let changes = state["changes"].as_i64().unwrap();
    let added = server
        .post(
            admin,
            "/admin/board/edit",
            &format!("do=item&board={board}&changes={changes}&tab={tab}&kind={kind}&title=Mine"),
        )
        .await;
    added
        .location()
        .trim_start_matches("/admin/board/item?id=")
        .to_string()
}

async fn open_to_members(server: &Server, admin: &mut Browser, board: &str) {
    let saved = server
        .post(
            admin,
            "/admin/dashboards",
            &format!("id={board}&name=Family&access=signed_in"),
        )
        .await;
    assert_eq!(saved.location(), "/admin/dashboards?notice=saved");
}

/// Step 48 (64e): a notebook is added on the board, drawn from Markdown with
/// nothing typed as HTML, and only an admin's tick changes it.
#[tokio::test]
async fn a_notebook_draws_markdown_and_only_admins_tick_its_boxes() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    open_to_members(&server, &mut admin, &board).await;
    let tile = add_item(&server, &mut admin, &board, "note").await;
    let saved = server
        .post(
            &mut admin,
            "/admin/board/item",
            &format!(
                "id={tile}&title=List&o_allowReadOnlyCheck=1&o_content=%23+Shop%0D%0A%0D%0A-+%5B+%5D+Milk%0D%0A-+%5Bx%5D+Eggs%0D%0A%0D%0A%3Cscript%3Ealert(1)%3C%2Fscript%3E"
            ),
        )
        .await;
    assert!(
        saved.location().starts_with("/dashboard?id="),
        "{}",
        saved.body
    );
    // The form shows the words again, and the older form shows the same ones.
    for path in [
        format!("/admin/board/item?id={tile}"),
        format!("/admin/dashboard?id={board}"),
    ] {
        let page = server.get(&mut admin, BOTTLESHIP, &path).await;
        assert!(
            page.body.contains("- [ ] Milk\n- [x] Eggs"),
            "{path}: {}",
            page.body
        );
    }

    let path = format!("/dashboard?id={board}");
    let page = server.get(&mut robin, BOTTLESHIP, &path).await;
    assert!(page.body.contains("<h3>Shop</h3>"), "{}", page.body);
    assert!(
        page.body.contains("&lt;script&gt;alert(1)"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("<script>alert"), "{}", page.body);
    // A member sees the boxes and can't press them.
    assert!(page.body.contains("aria-label=\"Milk\""), "{}", page.body);
    assert!(
        !page.body.contains("<button class=\"task-box\""),
        "{}",
        page.body
    );
    assert!(!page.body.contains("/admin/board/task"), "{}", page.body);

    let seen_on = |body: &str| {
        let start = body.find("name=\"seen\" value=\"").expect("the form") + 19;
        body[start..start + 16].to_string()
    };
    let page = server.get(&mut admin, BOTTLESHIP, &path).await;
    assert!(
        page.body.contains("<button class=\"task-box\""),
        "{}",
        page.body
    );
    let seen = seen_on(&page.body);
    let form = format!("id={tile}&seen={seen}&task=0");
    let refused = server.post(&mut robin, "/admin/board/task", &form).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let ticked = server.post(&mut admin, "/admin/board/task", &form).await;
    assert!(
        ticked
            .location()
            .starts_with(&format!("/dashboard?id={board}&tab="))
            && ticked.location().ends_with(&format!("#i{tile}")),
        "{}",
        ticked.location()
    );
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/item?id={tile}"),
        )
        .await;
    assert!(
        page.body.contains("- [x] Milk\n- [x] Eggs"),
        "{}",
        page.body
    );
    // The same form again was drawn from words that changed since.
    server.post(&mut admin, "/admin/board/task", &form).await;
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/item?id={tile}"),
        )
        .await;
    assert!(
        page.body.contains("- [x] Milk\n- [x] Eggs"),
        "{}",
        page.body
    );

    // Switched off: nobody ticks outside edit mode, whatever is sent.
    let page = server.get(&mut admin, BOTTLESHIP, &path).await;
    let seen = seen_on(&page.body);
    server
        .post(
            &mut admin,
            "/admin/board/item",
            &format!("id={tile}&title=List&o_content=-+%5Bx%5D+Milk"),
        )
        .await;
    let page = server.get(&mut admin, BOTTLESHIP, &path).await;
    assert!(
        !page.body.contains("<button class=\"task-box\""),
        "{}",
        page.body
    );
    server
        .post(
            &mut admin,
            "/admin/board/task",
            &format!("id={tile}&seen={seen}&task=0"),
        )
        .await;
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/item?id={tile}"),
        )
        .await;
    assert!(page.body.contains("- [x] Milk"), "{}", page.body);
    // Edit mode draws no buttons that would leave it.
    let page = server
        .get(&mut admin, BOTTLESHIP, &format!("{path}&edit=1"))
        .await;
    assert!(!page.body.contains("/admin/board/task"), "{}", page.body);
}

/// Step 48 (64e): frames show only once the board allows them, and the page's
/// content policy then names only the addresses this visitor's frames use.
#[tokio::test]
async fn a_board_frames_only_its_own_items_addresses_and_only_when_allowed() {
    const USUAL: &str = "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";
    fn policy(answer: &Answer) -> &str {
        let all: Vec<_> = answer
            .headers
            .get_all("content-security-policy")
            .iter()
            .collect();
        assert_eq!(all.len(), 1);
        all[0].to_str().unwrap()
    }
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    open_to_members(&server, &mut admin, &board).await;
    let path = format!("/dashboard?id={board}");

    let shared = add_item(&server, &mut admin, &board, "iframe").await;
    let refused = server
        .post(
            &mut admin,
            "/admin/board/item",
            &format!("id={shared}&title=Trap&o_embedUrl=javascript%3Aalert(1)"),
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(
        refused.body.contains("give a full address"),
        "{}",
        refused.body
    );
    server
        .post(
            &mut admin,
            "/admin/board/item",
            &format!("id={shared}&title=Graphs&o_embedUrl=https%3A%2F%2Fgrafana.lan%2Fd%3Fa%3D1%26b&o_allowScrolling=1&o_allowFullScreen=1"),
        )
        .await;
    // Admins only.
    let private = add_item(&server, &mut admin, &board, "iframe").await;
    server
        .post(
            &mut admin,
            "/admin/board/item",
            &format!("id={private}&title=Secret&o_embedUrl=http%3A%2F%2Fnas.lan%3A5000%2F"),
        )
        .await;
    let narrowed = server
        .post(
            &mut admin,
            "/admin/dashboard/tile",
            &format!("id={private}&title=Secret&access=admins&width=1&height=1"),
        )
        .await;
    assert!(narrowed.location().contains("notice="), "{}", narrowed.body);

    // Off until switched on: no frame, and the usual policy.
    for who in [&mut admin, &mut robin] {
        let page = server.get(who, BOTTLESHIP, &path).await;
        assert!(!page.body.contains("<iframe"), "{}", page.body);
        assert!(
            page.body.contains("Frames are switched off"),
            "{}",
            page.body
        );
        assert_eq!(policy(&page), USUAL);
    }
    server
        .post(
            &mut admin,
            "/admin/board/settings",
            &format!("id={board}&opacity=100&frames_on=1"),
        )
        .await;

    let page = server.get(&mut robin, BOTTLESHIP, &path).await;
    assert_eq!(
        policy(&page),
        format!("{USUAL}; frame-src https://grafana.lan")
    );
    assert_eq!(page.body.matches("<iframe").count(), 1, "{}", page.body);
    assert!(!page.body.contains("nas.lan"), "{}", page.body);
    for part in [
        "src=\"https://grafana.lan/d?a=1&amp;b\"",
        "title=\"Graphs\"",
        "referrerpolicy=\"no-referrer\"",
        "allow=\"fullscreen\"",
        "sandbox=\"allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads\"",
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    assert!(!page.body.contains("allow-top-navigation"), "{}", page.body);
    assert_eq!(page.headers["x-frame-options"], "DENY");
    let page = server.get(&mut admin, BOTTLESHIP, &path).await;
    assert_eq!(
        policy(&page),
        format!("{USUAL}; frame-src https://grafana.lan http://nas.lan:5000")
    );
    // Not while arranging, and not on any other page.
    for other in [
        format!("{path}&edit=1"),
        "/dashboards".to_string(),
        format!("/admin/dashboard?id={board}"),
    ] {
        let page = server.get(&mut admin, BOTTLESHIP, &other).await;
        assert!(!page.body.contains("<iframe"), "{other}");
        assert_eq!(policy(&page), USUAL, "{other}");
    }
}

/// Step 48 (64e): weather, feeds and calendars show connected apps. Choosing
/// one needs two-factor, only fitting apps can be chosen, a private one makes
/// the item admins-only, and edit mode can't slip one in; a copy keeps who
/// may see its original.
#[tokio::test]
async fn items_show_connected_apps_only_as_an_admin_with_two_factor_chose() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    open_to_members(&server, &mut admin, &board).await;
    let soon = bottleship::web::now() + 86_400;
    server
        .db
        .call(move |db| {
            db.execute_batch(
                "INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
                     (1, 'Shows', 'sonarr', 'http://tv.lan', 0),
                     (2, 'Diary', 'nextcloud-calendar', 'http://cloud.lan', 0),
                     (3, 'Headlines', 'rss', 'http://news.lan/feed', 0);",
            )?;
            for (id, kind, address, what) in [
                (1, "sonarr", "http://tv.lan", "Episode"),
                (2, "nextcloud-calendar", "http://cloud.lan", "Dentist"),
            ] {
                db.execute(
                    "INSERT INTO connection_reads (connection_id, kind, address, result, fetched_at)
                     VALUES (?1, ?2, ?3, ?4, 0)",
                    (
                        id,
                        kind,
                        address,
                        serde_json::json!({"lines": [{"main": what, "sub": "", "at": soon}]})
                            .to_string(),
                    ),
                )?;
            }
            Ok::<(), rusqlite::Error>(())
        })
        .await
        .unwrap();
    let tile = add_item(&server, &mut admin, &board, "calendar").await;
    let path = format!("/dashboard?id={board}");
    let page = server.get(&mut robin, BOTTLESHIP, &path).await;
    assert!(page.body.contains("Nothing chosen yet"), "{}", page.body);

    let form = |connections: &str| {
        format!(
            "id={tile}&title=Next&o_daysAhead=14&o_maximumEvents=20&o_showSource=1{connections}"
        )
    };
    // A password alone can't choose one.
    let refused = server
        .post(&mut admin, "/admin/board/item", &form("&o_connections=1"))
        .await;
    assert!(
        refused
            .body
            .contains("needs an admin who signed in with two-factor"),
        "{}",
        refused.body
    );
    // Nor in edit mode, on a new card.
    let edit = server
        .get(&mut admin, BOTTLESHIP, &format!("{path}&edit=1"))
        .await;
    let state = board_state(&edit.body);
    let tab = state["tabs"][0]["id"].clone();
    let places: Vec<serde_json::Value> = state["layouts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|layout| serde_json::json!({"layout": layout["id"], "parent": tab, "x": 0, "y": 4, "w": 2, "h": 2}))
        .collect();
    let save = serde_json::json!({
        "board": board.parse::<i64>().unwrap(), "changes": state["changes"],
        "tabs": [{"id": tab, "name": "Home"}], "containers": [],
        "items": [{"id": "n1", "kind": "calendar", "title": "Next",
                   "options": {"connections": [1]}, "places": places}]
    })
    .to_string();
    let refused = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", save.as_bytes())],
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.body.contains("two-step"), "{}", refused.body);
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/item?id={tile}"),
        )
        .await;
    assert!(
        page.body.contains("Shows") && page.body.contains("Diary"),
        "{}",
        page.body
    );
    assert!(
        !page.body.contains("Headlines"),
        "not a calendar: {}",
        page.body
    );
    for wrong in ["3", "99"] {
        let refused = server
            .post(
                &mut admin,
                "/admin/board/item",
                &form(&format!("&o_connections={wrong}")),
            )
            .await;
        assert!(
            refused.body.contains("choose from the list"),
            "{}",
            refused.body
        );
    }
    server
        .post(&mut admin, "/admin/board/item", &form("&o_connections=1"))
        .await;
    let page = server.get(&mut robin, BOTTLESHIP, &path).await;
    assert!(
        page.body.contains("Episode") && page.body.contains("Shows"),
        "{}",
        page.body
    );
    let status = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={board}"),
        )
        .await;
    assert!(status.body.contains("Episode"), "{}", status.body);

    // A private one: the members lose sight of the item until an admin says.
    server
        .post(
            &mut admin,
            "/admin/board/item",
            &form("&o_connections=1&o_connections=2"),
        )
        .await;
    for address in [path.clone(), format!("/dashboard/status?id={board}")] {
        let page = server.get(&mut robin, BOTTLESHIP, &address).await;
        assert!(
            !page.body.contains("Dentist") && !page.body.contains("Episode"),
            "{}",
            page.body
        );
        let page = server.get(&mut admin, BOTTLESHIP, &address).await;
        assert!(page.body.contains("Dentist"), "{}", page.body);
    }

    // Nor can the connection become another app under the item.
    let changed = server
        .post(
            &mut admin,
            "/admin/connections/save",
            "id=1&name=Shows&kind=nextcloud-calendar&address=http%3A%2F%2Ftv.lan",
        )
        .await;
    assert!(
        changed.body.contains("can't change to another"),
        "{}",
        changed.body
    );

    // Edit mode: a copy of it is admins-only too; a "copy" of another kind
    // can't bring connections along.
    let note = add_item(&server, &mut admin, &board, "note").await;
    let edit = server
        .get(&mut admin, BOTTLESHIP, &format!("{path}&edit=1"))
        .await;
    let state = board_state(&edit.body);
    let tab = state["tabs"][0]["id"].clone();
    let changes = state["changes"].clone();
    let layouts: Vec<serde_json::Value> = state["layouts"].as_array().unwrap().clone();
    let places = |y: u16| -> Vec<serde_json::Value> {
        layouts
            .iter()
            .map(|layout| serde_json::json!({"layout": layout["id"], "parent": tab, "x": 0, "y": y, "w": 2, "h": 2}))
            .collect()
    };
    let save = |copy_of: serde_json::Value| {
        serde_json::json!({
            "board": board.parse::<i64>().unwrap(), "changes": changes,
            "tabs": [{"id": tab, "name": "Home"}], "containers": [],
            "items": [
                {"id": tile.parse::<i64>().unwrap(), "places": places(0)},
                {"id": note.parse::<i64>().unwrap(), "places": places(2)},
                {"id": "n1", "kind": "calendar", "title": "Copy", "copy_of": copy_of,
                 "options": {"connections": [1, 2]}, "places": places(4)},
            ]
        })
        .to_string()
    };
    for bad in [
        serde_json::json!(note.parse::<i64>().unwrap()),
        serde_json::json!(9999),
    ] {
        let body = save(bad);
        let refused = server
            .upload(
                &mut admin,
                "/admin/board/save",
                &[Part::File("board", "board.json", body.as_bytes())],
            )
            .await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            refused.body
        );
    }
    let body = save(serde_json::json!(tile.parse::<i64>().unwrap()));
    let saved = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", body.as_bytes())],
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT, "{}", saved.body);
    let page = server.get(&mut admin, BOTTLESHIP, &path).await;
    assert!(page.body.contains(">Copy<"), "{}", page.body);
    // Once in the month grid and once in the list below it.
    assert_eq!(page.body.matches("Dentist").count(), 4, "{}", page.body);
    let page = server.get(&mut robin, BOTTLESHIP, &path).await;
    assert!(
        !page.body.contains(">Copy<") && !page.body.contains("Dentist"),
        "{}",
        page.body
    );

    // A new card with a private app, added on the board by an admin with
    // two-factor: the members don't see it either.
    let changes = changes.as_i64().unwrap() + 1;
    let save = serde_json::json!({
        "board": board.parse::<i64>().unwrap(), "changes": changes,
        "tabs": [{"id": tab, "name": "Home"}], "containers": [],
        "items": [
            {"id": tile.parse::<i64>().unwrap(), "places": places(0)},
            {"id": "n1", "kind": "calendar", "title": "Fresh",
             "options": {"connections": [2]}, "places": places(4)},
        ]
    })
    .to_string();
    let saved = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", save.as_bytes())],
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT, "{}", saved.body);
    let page = server.get(&mut admin, BOTTLESHIP, &path).await;
    assert!(page.body.contains(">Fresh<"), "{}", page.body);
    let page = server.get(&mut robin, BOTTLESHIP, &path).await;
    assert!(
        !page.body.contains(">Fresh<") && !page.body.contains("Dentist"),
        "{}",
        page.body
    );
}

/// The new board editor (2026-12-11): a card being set up is drawn by
/// Bottleship with the settings typed so far, for admins only, and nothing
/// is saved by asking.
#[tokio::test]
async fn a_card_being_set_up_is_shown_to_admins_and_saves_nothing() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    let note = add_item(&server, &mut admin, &board, "note").await;
    let ask =
        format!("board={board}&kind=note&typed=1&card_title=Hello&o_content=%3Cb%3EBold%3C%2Fb%3E");

    let refused = server.post(&mut robin, "/admin/board/card", &ask).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let answer = |body: &str| -> serde_json::Value { serde_json::from_str(body).unwrap() };
    let shown = server.post(&mut admin, "/admin/board/card", &ask).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    let card = answer(&shown.body);
    let face = card["face"].as_str().unwrap();
    assert!(face.contains("Hello"), "{face}");
    assert!(
        !face.contains("<b>"),
        "what was typed is never markup: {face}"
    );

    // Opening a card that is there brings its form.
    let opened = server
        .post(
            &mut admin,
            "/admin/board/card",
            &format!("board={board}&kind=note&id={note}&options=%7B%7D"),
        )
        .await;
    let form = answer(&opened.body)["form"].as_str().unwrap().to_string();
    assert!(form.contains("name=\"o_content\""), "{form}");

    // Something wrong is said, and another kind or board is no card at all.
    let wrong = server
        .post(
            &mut admin,
            "/admin/board/card",
            &format!("board={board}&kind=link&typed=1&add=1&card_address=javascript%3Aalert(1)"),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    for nothing in [
        "board=9999&kind=note".to_string(),
        format!("board={board}&kind=rootkit"),
        format!("board={board}&kind=clock&id={note}"),
    ] {
        let missing = server.post(&mut admin, "/admin/board/card", &nothing).await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND, "{nothing}");
    }
    let page = server
        .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    assert!(!page.body.contains("Hello"), "{}", page.body);
}

/// A new card starts with the first few connected apps, or with only the app
/// chosen in the picker, however far down the list that one is (#597).
#[tokio::test]
async fn a_new_card_starts_with_the_app_chosen_in_the_picker() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    server
        .db
        .call(|db| {
            for id in 1..=8 {
                db.execute(
                    "INSERT INTO app_connections (id, name, kind, address, created_at)
                     VALUES (?1, 'App ' || ?1, ?2, 'http://app.lan', 0)",
                    (id, if id == 8 { "sonarr" } else { "radarr" }),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    for (service, wanted) in [
        ("", vec![1, 2, 3, 4, 5, 6]),
        ("sonarr", vec![8]),
        ("nothing-here", vec![1, 2, 3, 4, 5, 6]),
        // The one just connected, among several of its kind; never one of
        // another kind.
        ("radarr&connection=7", vec![7]),
        ("radarr&connection=8", vec![1, 2, 3, 4, 5, 6]),
    ] {
        let opened = server
            .post(
                &mut admin,
                "/admin/board/card",
                &format!("board={board}&kind=appnews&service={service}"),
            )
            .await;
        assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
        let card: serde_json::Value = serde_json::from_str(&opened.body).unwrap();
        assert_eq!(
            card["options"]["connections"],
            serde_json::json!(wanted),
            "{service}"
        );
    }
}

/// A Graph item's settings say that host readings are for admins, when there
/// is a host to choose (#585).
#[tokio::test]
async fn a_graphs_settings_say_who_sees_host_readings() {
    const SAID: &str = "Readings from hosts only show while this item is for admins only.";
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    let ask = format!("board={board}&kind=graph");
    let form = |body: &str| -> String {
        let card: serde_json::Value = serde_json::from_str(body).unwrap();
        card["form"].as_str().unwrap().to_string()
    };
    let none = server.post(&mut admin, "/admin/board/card", &ask).await;
    assert!(!form(&none.body).contains(SAID), "{}", none.body);
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
                 VALUES ('machine-01', 'Media box', '', '', '', '', '', 0)",
                [],
            )
        })
        .await
        .unwrap();
    let some = server.post(&mut admin, "/admin/board/card", &ask).await;
    assert!(form(&some.body).contains(SAID), "{}", some.body);
}

/// App and link cards are added on the board too: an app from the board
/// apps, a link with its address, and neither with anything else.
#[tokio::test]
async fn apps_and_links_are_added_on_the_board() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    let path = format!("/dashboard?id={board}");
    // A new app, as the app card's form adds it.
    let added = server
        .post(
            &mut admin,
            "/admin/board/card",
            &format!("board={board}&kind=app&typed=1&add=1&card_app=new&card_title=Films&card_address=http%3A%2F%2Ffilms.lan%2F&o_openIn=newTab&o_descriptionDisplayMode=hidden&o_layout=column"),
        )
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    let card: serde_json::Value = serde_json::from_str(&added.body).unwrap();
    let app = card["app"].as_i64().expect("the app's number");

    let edit = server
        .get(&mut admin, BOTTLESHIP, &format!("{path}&edit=1"))
        .await;
    let state = board_state(&edit.body);
    let tab = state["tabs"][0]["id"].clone();
    let layouts: Vec<serde_json::Value> = state["layouts"].as_array().unwrap().clone();
    let item = |id: &str, kind: &str, y: u16, more: serde_json::Value| {
        let places: Vec<serde_json::Value> = layouts
            .iter()
            .map(|layout| serde_json::json!({"layout": layout["id"], "parent": tab, "x": 0, "y": y, "w": 1, "h": 1}))
            .collect();
        let mut item = serde_json::json!({
            "id": id, "kind": kind, "title": "Wiki", "options": {}, "places": places,
        });
        for (key, value) in more.as_object().unwrap() {
            item[key] = value.clone();
        }
        item
    };
    let save = |items: Vec<serde_json::Value>| {
        serde_json::json!({
            "board": board.parse::<i64>().unwrap(), "changes": state["changes"],
            "tabs": [{"id": tab, "name": "Home"}], "containers": [], "items": items,
        })
        .to_string()
    };
    for bad in [
        item("n1", "app", 0, serde_json::json!({})),
        item("n1", "app", 0, serde_json::json!({"app": 9999})),
        item("n1", "clock", 0, serde_json::json!({"app": app})),
        item("n1", "link", 0, serde_json::json!({})),
        item(
            "n1",
            "link",
            0,
            serde_json::json!({"address": "javascript:alert(1)"}),
        ),
        item(
            "n1",
            "clock",
            0,
            serde_json::json!({"address": "http://wiki.lan/"}),
        ),
        item("n1", "machine", 0, serde_json::json!({})),
    ] {
        let body = save(vec![bad.clone()]);
        let refused = server
            .upload(
                &mut admin,
                "/admin/board/save",
                &[Part::File("board", "board.json", body.as_bytes())],
            )
            .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    let body = save(vec![
        item("n1", "app", 0, serde_json::json!({"app": app})),
        item(
            "n2",
            "link",
            1,
            serde_json::json!({"address": "http://wiki.lan/"}),
        ),
    ]);
    let saved = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", body.as_bytes())],
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT, "{}", saved.body);
    let page = server.get(&mut admin, BOTTLESHIP, &path).await;
    for there in ["Films", "http://films.lan/", "Wiki", "http://wiki.lan/"] {
        assert!(page.body.contains(there), "{there}: {}", page.body);
    }
}

/// Step 48 (64g): search finds only what the person may open, as a page and
/// as the dialog's JSON; engines answer to their keyword; visitors who aren't
/// signed in get no engines; only admins change the list.
#[tokio::test]
async fn search_finds_only_what_a_person_may_open() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let mut visitor = Browser::default();
    let family = add_dashboard(&server, &mut admin, "Family").await;
    open_to_members(&server, &mut admin, &family).await;
    add_dashboard(&server, &mut admin, "Vault").await;
    for form in [
        "kind=link&title=Plex+Web&address=https%3A%2F%2Fplex.lan&width=1&height=1&access=same",
        "kind=link&title=Plex+Secrets&address=https%3A%2F%2Fsecret.lan&width=1&height=1&access=admins",
        "kind=note&title=Plex+notes&body=Hi&width=1&height=1&access=same",
    ] {
        add_tile(&server, &mut admin, &family, form).await;
    }
    let ask = |words: &str| {
        [
            format!("/search?q={words}"),
            format!("/search.json?q={words}&board={family}"),
        ]
    };
    for path in ask("plex") {
        let page = server.get(&mut robin, BOTTLESHIP, &path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(
            page.body.contains("https://plex.lan"),
            "{path}: {}",
            page.body
        );
        assert!(
            !page.body.contains("Secrets") && !page.body.contains("secret.lan"),
            "{path}: {}",
            page.body
        );
        assert!(
            page.body.contains("https://duckduckgo.com/?q=plex"),
            "{}",
            page.body
        );
        let page = server.get(&mut admin, BOTTLESHIP, &path).await;
        assert!(
            page.body.contains("https://secret.lan"),
            "{path}: {}",
            page.body
        );
        let page = server.get(&mut visitor, BOTTLESHIP, &path).await;
        assert!(
            !page.body.contains("plex.lan") && !page.body.contains("duckduckgo.com"),
            "{path}: {}",
            page.body
        );
    }
    // Someone who isn't signed in finds a board open to everyone, and only
    // what is open on it.
    let open = add_dashboard(&server, &mut admin, "Front").await;
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={open}&name=Front&access=everyone&public_ok=1"),
        )
        .await;
    for form in [
        "kind=link&title=Open+docs&address=https%3A%2F%2Fopen.lan&width=1&height=1&access=same",
        "kind=link&title=Docs+for+members&address=https%3A%2F%2Fmembers.lan&width=1&height=1&access=signed_in",
    ] {
        add_tile(&server, &mut admin, &open, form).await;
    }
    for path in ["/search?q=docs", "/search.json?q=docs"] {
        let page = server.get(&mut visitor, BOTTLESHIP, path).await;
        assert_eq!(page.status, StatusCode::OK);
        assert!(
            page.body.contains("https://open.lan"),
            "{path}: {}",
            page.body
        );
        assert!(!page.body.contains("members.lan"), "{path}: {}", page.body);
        assert!(
            !page.body.contains("!ddg"),
            "no engines, no hint: {}",
            page.body
        );
    }
    // Items are found where the person is looking.
    let here = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/search.json?q=plex+notes&board={family}"),
        )
        .await;
    assert!(here.body.contains("Plex notes"), "{}", here.body);
    assert_eq!(here.headers["cache-control"], "private, no-store");
    let elsewhere = server
        .get(&mut robin, BOTTLESHIP, "/search.json?q=plex+notes")
        .await;
    assert!(!elsewhere.body.contains("Plex notes"), "{}", elsewhere.body);

    // Boards and settings.
    for (words, robins, admins) in [
        (
            "vault",
            "\"groups\":[{\"hits\":[{\"detail\":\"vault\"",
            "id=2",
        ),
        ("%3Ebackups", "\"groups\":[]", "/admin/backups"),
        ("%23family", "dashboard?id=", "dashboard?id="),
    ] {
        let path = format!("/search.json?q={words}");
        let page = server.get(&mut robin, BOTTLESHIP, &path).await;
        assert!(page.body.contains(robins), "{words}: {}", page.body);
        assert!(!page.body.contains("Vault"), "{}", page.body);
        let page = server.get(&mut admin, BOTTLESHIP, &path).await;
        assert!(page.body.contains(admins), "{words}: {}", page.body);
    }

    // An engine by its keyword, words encoded.
    let page = server
        .get(&mut robin, BOTTLESHIP, "/search?q=!ddg+two+cats%26x")
        .await;
    assert!(
        page.body
            .contains("href=\"https://duckduckgo.com/?q=two%20cats%26x\""),
        "{}",
        page.body
    );
    // What was typed comes back as words.
    let page = server
        .get(
            &mut robin,
            BOTTLESHIP,
            "/search?q=%22%3E%3Cscript%3Ealert(1)",
        )
        .await;
    assert!(!page.body.contains("<script>alert"), "{}", page.body);

    // Engines: admins only, checked, used at once.
    let form = "name=Docs&keyword=docs&template=https%3A%2F%2Fdocs.lan%2F%3Fq%3D%25s&is_default=1";
    let refused = server.post(&mut robin, "/admin/search-engines", form).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let refused = server
        .post(
            &mut admin,
            "/admin/search-engines",
            "name=Trap&keyword=t&template=javascript%3Aalert(%25s)",
        )
        .await;
    assert!(
        refused.body.contains("Give an address that starts with"),
        "{}",
        refused.body
    );
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/search-engines")
        .await;
    assert!(!page.body.contains("javascript:alert"), "nothing saved");
    let saved = server.post(&mut admin, "/admin/search-engines", form).await;
    assert_eq!(saved.location(), "/admin/search-engines?notice=saved");
    let taken = server
        .post(
            &mut admin,
            "/admin/search-engines",
            "name=Other&keyword=docs&template=https%3A%2F%2Fother.lan%2F%25s",
        )
        .await;
    assert!(
        taken
            .body
            .contains("Another search engine has this keyword"),
        "{}",
        taken.body
    );
    let page = server
        .get(&mut robin, BOTTLESHIP, "/search?q=anything")
        .await;
    assert!(
        page.body.contains("https://docs.lan/?q=anything"),
        "{}",
        page.body
    );
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/search-engines")
        .await;
    assert!(page.body.contains("<code>!docs</code>"), "{}", page.body);
}

/// Step 48 (64d): a board's background picture is uploaded by admins, checked
/// by what is in it, and served only to whoever may see the board.
#[tokio::test]
async fn a_boards_picture_is_seen_by_whoever_sees_the_board() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let mut visitor = Browser::default();
    let family = add_dashboard(&server, &mut admin, "Family").await;
    let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[7; 400_000]].concat();
    let (id, bytes) = (family.clone(), png);
    let refused = server
        .upload(
            &mut robin,
            "/admin/board/picture",
            &[
                Part::Text("id", &id),
                Part::File("picture", "b.png", &bytes),
            ],
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    for bad in [
        b"<svg onload=alert(1)>".to_vec(),
        b"GIF89a....".to_vec(),
        b"not a picture".to_vec(),
    ] {
        let page = server
            .upload(
                &mut admin,
                "/admin/board/picture",
                &[Part::Text("id", &id), Part::File("picture", "b.png", &bad)],
            )
            .await;
        assert!(
            page.body.contains("Choose a PNG, JPEG or WebP"),
            "{}",
            page.body
        );
    }
    let saved = server
        .upload(
            &mut admin,
            "/admin/board/picture",
            &[
                Part::Text("id", &id),
                Part::File("picture", "b.png", &bytes),
            ],
        )
        .await;
    assert!(saved.location().contains("notice=saved"), "{}", saved.body);

    // Admins only, like the board, until it is opened.
    let path = format!("/dashboard/picture?id={family}&v=1");
    let shown = server.get(&mut admin, BOTTLESHIP, &path).await;
    assert_eq!(shown.status, StatusCode::OK);
    assert_eq!(shown.headers["content-type"], "image/png");
    assert_eq!(shown.headers["cache-control"], "private, max-age=3600");
    assert_eq!(shown.headers["x-content-type-options"], "nosniff");
    for who in [&mut robin, &mut visitor] {
        let answer = server.get(who, BOTTLESHIP, &path).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
    }
    let css = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={family}"),
        )
        .await;
    assert!(
        css.body
            .contains(&format!("url(\"/dashboard/picture?id={family}&v="))
            && css.body.contains("center/cover no-repeat fixed"),
        "{}",
        css.body
    );
    open_to_members(&server, &mut admin, &family).await;
    let answer = server.get(&mut robin, BOTTLESHIP, &path).await;
    assert_eq!(answer.status, StatusCode::OK);
    let answer = server.get(&mut visitor, BOTTLESHIP, &path).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);

    // How it is drawn: only words from the lists reach the stylesheet.
    server
        .post(
            &mut admin,
            "/admin/board/settings",
            &format!("id={family}&opacity=100&background_size=contain&background_repeat=red%3B%7D&background_attachment=scroll"),
        )
        .await;
    let css = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={family}"),
        )
        .await;
    assert!(
        css.body.contains("center/contain no-repeat scroll"),
        "{}",
        css.body
    );
    assert!(!css.body.contains("red;"), "{}", css.body);

    // A form without those fields keeps them.
    server
        .post(
            &mut admin,
            "/admin/board/settings",
            &format!("id={family}&opacity=100"),
        )
        .await;
    let css = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard/board.css?id={family}"),
        )
        .await;
    assert!(
        css.body.contains("center/contain no-repeat scroll"),
        "{}",
        css.body
    );

    let removed = server
        .post(
            &mut robin,
            "/admin/board/picture/remove",
            &format!("id={family}"),
        )
        .await;
    assert_eq!(removed.status, StatusCode::FORBIDDEN);
    server
        .post(
            &mut admin,
            "/admin/board/picture/remove",
            &format!("id={family}"),
        )
        .await;
    let gone = server.get(&mut admin, BOTTLESHIP, &path).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

/// #261: a board's picture kept in Homarr comes along; anything else doesn't.
#[tokio::test]
async fn a_homarr_boards_picture_comes_along() {
    let _turn = HOMARR_IMPORTS.lock().await;
    const MEDIA: &str = "CREATE TABLE media (id text PRIMARY KEY, name text, content blob, content_type text, size integer);
        UPDATE board SET background_image_url = '/api/user-medias/m1', background_image_size = 'contain' WHERE id = 'b1';";
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    for (content, comes) in [
        ("X'89504E470D0A1A0A0102'", true),
        // Says PNG, isn't one.
        ("X'3C7376673E'", false),
        ("'text, not bytes'", false),
    ] {
        let bytes = homarr_database(&format!(
            "{MEDIA} INSERT INTO media VALUES ('m1', 'x', {content}, 'image/png', 9);"
        ));
        let page = upload_homarr(&server, &mut admin, &bytes).await;
        assert_eq!(
            !page.body.contains("background picture isn"),
            comes,
            "{content}: {}",
            page.body
        );
        server
            .post(
                &mut admin,
                "/admin/dashboards/import/homarr",
                &format!("ticket={}&board=0", ticket(&page.body)),
            )
            .await;
    }
    let boards: Vec<(i64, String)> = server
        .db
        .call(|db| {
            db.prepare("SELECT p.dashboard_id, d.background_size FROM board_pictures p JOIN dashboards d ON d.id = p.dashboard_id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(boards, [(1, "contain".to_string())], "one of the three");
}

/// A made-up Homarr 1.x database, with `more` run on it.
fn homarr_database(more: &str) -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("db.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(include_str!("data/homarr-1-schema.sql"))
        .unwrap();
    db.execute_batch(include_str!("data/homarr-1-data.sql"))
        .unwrap();
    db.execute_batch(more).unwrap();
    drop(db);
    std::fs::read(&path).unwrap()
}

/// What waits for Confirm is kept by the whole program, by account number, and
/// every test's admin has the same one: tests that import take turns.
static HOMARR_IMPORTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn upload_homarr(server: &Server, admin: &mut Browser, bytes: &[u8]) -> Answer {
    server
        .upload(
            admin,
            "/admin/dashboards/import",
            &[Part::File("services", "db.sqlite", bytes)],
        )
        .await
}

fn ticket(page: &str) -> String {
    let at = page.find("name=\"ticket\" value=\"").expect("a ticket") + 21;
    page[at..].split('"').next().unwrap().to_string()
}

/// #261: Homarr's own database becomes a board: places, look, apps and
/// connections without keys. It needs two-factor, reads no secret, can't be
/// confirmed by another admin, and importing twice makes no second app or
/// connection.
#[tokio::test]
async fn a_homarr_database_becomes_a_board() {
    let _turn = HOMARR_IMPORTS.lock().await;
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let bytes = homarr_database("");

    // A password alone sees what it would become, and can't bring it over.
    let page = upload_homarr(&server, &mut admin, &bytes).await;
    assert!(
        page.body
            .contains("needs an admin who signed in with two-factor"),
        "{}",
        page.body
    );
    assert!(
        !page.body.contains("Bring over the ticked boards"),
        "{}",
        page.body
    );
    let form = format!("ticket={}&board=0&board=1", ticket(&page.body));
    let refused = server
        .post(&mut admin, "/admin/dashboards/import/homarr", &form)
        .await;
    assert_ne!(refused.status, StatusCode::OK, "{}", refused.body);

    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = upload_homarr(&server, &mut admin, &bytes).await;
    assert!(
        page.body.contains("Boards found in Homarr"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("SECRET9"), "{}", page.body);
    assert!(
        page.body.contains("http://192.168.113.1:8989"),
        "{}",
        page.body
    );
    // Nothing is saved yet.
    let count = |sql: &'static str| {
        let db = server.db.clone();
        async move {
            db.call(move |db| db.query_row(sql, [], |row| row.get::<_, i64>(0)))
                .await
                .unwrap()
        }
    };
    assert_eq!(count("SELECT COUNT(*) FROM dashboards").await, 0);
    let form = format!("ticket={}&board=0", ticket(&page.body));
    let done = server
        .post(&mut admin, "/admin/dashboards/import/homarr", &form)
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(
        done.body.contains("Boards: 1. Items: 2. New apps: 1."),
        "{}",
        done.body
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM dashboards").await,
        1,
        "only the ticked one"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM app_connections WHERE secret IS NOT NULL").await,
        0
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM board_apps WHERE ping_address = 'http://192.168.113.1:8096'")
            .await,
        1
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM search_engines WHERE keyword = 'docs'").await,
        1
    );
    // The rail's app is in the outermost column; the calendar where it was,
    // one column in.
    assert_eq!(
        count(
            "SELECT p.x * 100 + p.y FROM board_item_places p
             JOIN board_layouts l ON l.id = p.layout_id AND l.role = 'base'
             JOIN tiles t ON t.id = p.tile_id WHERE t.kind = 'app'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            "SELECT p.x * 100 + p.w FROM board_item_places p
             JOIN board_layouts l ON l.id = p.layout_id AND l.role = 'base'
             JOIN tiles t ON t.id = p.tile_id WHERE t.kind = 'calendar'"
        )
        .await,
        504
    );
    assert_eq!(
        count("SELECT columns FROM board_layouts WHERE role = 'base'").await,
        24
    );
    let board = server.get(&mut admin, BOTTLESHIP, "/dashboard?id=1").await;
    assert!(
        board.body.contains("My home") && board.body.contains("https://jf.example"),
        "{}",
        board.body
    );
    // Edit mode can save it as it is.
    let edit = server
        .get(&mut admin, BOTTLESHIP, "/dashboard?id=1&edit=1")
        .await;
    let state = board_state(&edit.body);
    let items: Vec<serde_json::Value> = state["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let places: Vec<serde_json::Value> = item["places"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(layout, place)| {
                    let mut place = place.clone();
                    place["layout"] = layout.parse::<i64>().unwrap().into();
                    place
                })
                .collect();
            serde_json::json!({"id": item["id"], "places": places})
        })
        .collect();
    let body = serde_json::json!({
        "board": 1, "changes": state["changes"], "tabs": state["tabs"], "containers": [], "items": items
    })
    .to_string();
    let saved = server
        .upload(
            &mut admin,
            "/admin/board/save",
            &[Part::File("board", "board.json", body.as_bytes())],
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT, "{}", saved.body);

    // The same ticket is used up; the same file again makes a second board,
    // and no second app, connection or engine.
    let again = server
        .post(&mut admin, "/admin/dashboards/import/homarr", &form)
        .await;
    assert!(
        again.location().ends_with("notice=expired"),
        "{}",
        again.location()
    );
    let page = upload_homarr(&server, &mut admin, &bytes).await;
    assert!(
        page.body
            .contains("You already have a board with this name"),
        "{}",
        page.body
    );
    let form = format!("ticket={}&board=0", ticket(&page.body));
    let done = server
        .post(&mut admin, "/admin/dashboards/import/homarr", &form)
        .await;
    assert!(
        done.body.contains("New apps: 0. New search engines: 0."),
        "{}",
        done.body
    );
    assert_eq!(count("SELECT COUNT(*) FROM board_apps").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM app_connections").await, 1);

    // A member can do none of it.
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let refused = upload_homarr(&server, &mut robin, &bytes).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let refused = server
        .post(&mut robin, "/admin/dashboards/import/homarr", &form)
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

/// #261: files that aren't a Homarr's, or are hostile, say so and save nothing.
#[tokio::test]
async fn other_databases_and_odd_boards_do_no_harm() {
    let _turn = HOMARR_IMPORTS.lock().await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("other.sqlite");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE x (y)")
        .unwrap();
    let other = std::fs::read(&path).unwrap();
    let whole = homarr_database("");
    for (bytes, words) in [
        (other.as_slice(), "not one from Homarr"),
        (&whole[..5_000], "damaged"),
        (b"SQLite format 3\0junk".as_slice(), "damaged"),
    ] {
        let page = upload_homarr(&server, &mut admin, bytes).await;
        assert_eq!(page.status, StatusCode::OK);
        assert!(page.body.contains(words), "{words}: {}", page.body);
    }
    // Names and addresses that try something.
    let odd = homarr_database(
        "UPDATE board SET name = '<script>alert(1)</script>', page_title = '<b>x</b>' WHERE id = 'b1';
         UPDATE board SET primary_color = 'red;}body{display:none' WHERE id = 'b1';
         UPDATE app SET name = '<img src=x>', href = 'javascript:alert(1)' WHERE id = 'a1';
         UPDATE integration SET url = 'http://169.254.169.254/', name = '<i>n</i>';
         INSERT INTO item (id, board_id, kind, options) VALUES
            ('i9', 'b1', '<script>kind', '{}'),
            ('i8', 'b1', 'iframe', '{\"json\": {\"embedUrl\": \"https://u:p@x.example/\"}}'),
            ('i7', 'b1', 'clock', '{\"json\": {\"customTitle\": 7, \"timezone\": \"Mars\"}}');",
    );
    let page = upload_homarr(&server, &mut admin, &odd).await;
    for bad in [
        "<script>alert",
        "<script>kind",
        "<img src=x>",
        "<i>n</i>",
        "169.254",
    ] {
        assert!(!page.body.contains(bad), "{bad}: {}", page.body);
    }
    let done = server
        .post(
            &mut admin,
            "/admin/dashboards/import/homarr",
            &format!("ticket={}&board=0", ticket(&page.body)),
        )
        .await;
    assert!(
        // Only the clock: the unknown kind is left out, not made a note.
        done.body.contains("Items: 1. New apps: 0."),
        "{}",
        done.body
    );
    for path in [
        "/dashboard?id=1",
        "/dashboards?all=1",
        "/dashboard/board.css?id=1",
    ] {
        let page = server.get(&mut admin, BOTTLESHIP, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        for bad in ["<script>alert", "<b>x</b>", "display:none"] {
            assert!(!page.body.contains(bad), "{path}: {bad}");
        }
    }
}

#[tokio::test]
async fn admins_build_dashboards_and_people_see_only_what_their_rank_allows() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;

    // Two dashboards: Family for everyone signed in, Server for admins only,
    // kept to the home network.
    let family = add_dashboard(&server, &mut admin, "Family").await;
    let servers = add_dashboard(&server, &mut admin, "Server").await;
    let saved = server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=signed_in"),
        )
        .await;
    assert_eq!(saved.location(), "/admin/dashboards?notice=saved");
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={servers}&name=Server&access=admins&home_only=1"),
        )
        .await;

    // Tiles: an app that answers, a note, a clock, and a link for Power
    // Users and above.
    let app = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = app.local_addr().unwrap().port();
    for form in [
        format!("kind=app&title=Jellyfin&address=http%3A%2F%2F127.0.0.1%3A{port}%2Fweb&width=2&height=1&access=same"),
        "kind=note&title=House+rules&body=Be+kind.%0A%0ASecond+paragraph.&width=1&height=1&access=same".to_string(),
        "kind=clock&title=Time&width=1&height=1&access=same".to_string(),
        "kind=link&title=Downloads&address=https%3A%2F%2Fdl.lan&width=1&height=1&access=power_users".to_string(),
    ] {
        let added = add_tile(&server, &mut admin, &family, &form).await;
        assert!(added.location().ends_with("notice=tile_added"), "{form}: {}", added.body);
    }
    // A tile that would run code when clicked is refused, with the reason.
    let refused = add_tile(
        &server,
        &mut admin,
        &family,
        "kind=link&title=Trap&address=javascript%3Aalert(1)&access=same",
    )
    .await;
    assert!(
        refused
            .body
            .contains("Enter an address starting with http:// or https://")
    );

    // Robin (a User) sees Family, without the Power Users link, and not
    // Server at all.
    // Dashboards opens the one board Robin may see (#326); the list has it.
    let opened = server.get(&mut robin, BOTTLESHIP, "/dashboards").await;
    assert_eq!(opened.status, StatusCode::SEE_OTHER);
    assert_eq!(opened.location(), format!("/dashboard?id={family}"));
    let list = server
        .get(&mut robin, BOTTLESHIP, "/dashboards?all=1")
        .await;
    assert!(list.body.contains(">Family<"));
    assert!(!list.body.contains(">Server<"));
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    for shown in [
        "Jellyfin",
        "House rules",
        "Be kind.",
        "Second paragraph.",
        "Time",
        "Not checked yet",
    ] {
        assert!(page.body.contains(shown), "{shown}");
    }
    assert!(!page.body.contains("Downloads"));
    assert!(page.body.contains("/static/dashboard.js"));
    // No editing tools for Robin.
    assert!(!page.body.contains("Edit this dashboard"));
    assert!(!page.body.contains("tile-tools"));
    let hidden = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={servers}"))
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    // Robin can't change anything.
    for (path, form) in [
        (
            "/admin/dashboard/tile/add",
            format!("dashboard={family}&kind=note&title=Mine"),
        ),
        (
            "/admin/dashboards",
            format!("id={family}&name=Mine&access=everyone&public_ok=1"),
        ),
        (
            "/admin/dashboard/arrange",
            format!("id={family}&order=3,2,1"),
        ),
    ] {
        let refused = server.post(&mut robin, path, &form).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }
    // Robin becomes a Power User and the link appears.
    server
        .post(&mut admin, "/admin/users", "id=2&rank=power_user")
        .await;
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains("Downloads"));

    // Uptime checks (step 40) find the app up; the page and the script's
    // status address both say so.
    let answering = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut tcp, _)) = app.accept().await {
            let mut buffer = vec![0; 2048];
            let _ = tcp.read(&mut buffer).await;
            let _ = tcp
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
        }
    });
    bottleship::uptime::check_all(&server.db, false, now()).await;
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={family}"))
        .await;
    assert!(page.body.contains("status-up"));
    let status = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={family}"),
        )
        .await;
    // Default also sends its summary for the top of the board ("day").
    let answer: serde_json::Value = serde_json::from_str(&status.body).unwrap();
    assert_eq!(
        (&answer["tiles"], &answer["widgets"]),
        (
            &serde_json::json!([{ "id": 1, "up": true }]),
            &serde_json::json!([])
        ),
        "{}",
        status.body
    );
    // Then it stops answering: down after two misses.
    answering.abort();
    let _ = answering.await;
    bottleship::uptime::check_all(&server.db, false, now() + 60).await;
    bottleship::uptime::check_all(&server.db, false, now() + 120).await;
    let status = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={family}"),
        )
        .await;
    assert!(status.body.contains("\"up\":false"), "{}", status.body);

    // Moving by keyboard (a button) and by dragging (what the script sends).
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={family}"),
        )
        .await;
    assert_eq!(tile_order(&editor.body), ["1", "2", "3", "4"]);
    // A board with layouts is moved on the board (#382); the requests the
    // old list sent still work.
    assert!(!editor.body.contains("Move later"));
    server
        .post(
            &mut admin,
            "/admin/dashboard/tile/move",
            "id=1&direction=later",
        )
        .await;
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={family}"),
        )
        .await;
    assert_eq!(tile_order(&editor.body), ["2", "1", "3", "4"]);
    let dragged = server
        .post(
            &mut admin,
            "/admin/dashboard/arrange",
            &format!("id={family}&order=4,3,99,2"),
        )
        .await;
    assert_eq!(dragged.status, StatusCode::NO_CONTENT);
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={family}"),
        )
        .await;
    // 99 isn't a tile here and is ignored; tile 1, left out, goes last.
    assert_eq!(tile_order(&editor.body), ["4", "3", "2", "1"]);
    // Resizing, kept within the grid.
    server
        .post(
            &mut admin,
            "/admin/dashboard/tile/size",
            "id=2&width=9&height=2",
        )
        .await;
    let editor = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={family}"),
        )
        .await;
    assert!(editor.body.contains("tile kind-note w4 h2"));

    // Showing Family to people who aren't signed in asks first.
    let ask = server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=everyone"),
        )
        .await;
    assert!(ask.body.contains("Show this dashboard to everyone?"));
    let mut stranger = Browser::default();
    let before = server
        .get(
            &mut stranger,
            BOTTLESHIP,
            &format!("/dashboard?id={family}"),
        )
        .await;
    assert!(before.location().starts_with("/login?next="));
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={family}&name=Family&access=everyone&public_ok=1"),
        )
        .await;
    let after = server
        .get(
            &mut stranger,
            BOTTLESHIP,
            &format!("/dashboard?id={family}"),
        )
        .await;
    assert_eq!(after.status, StatusCode::OK);
    assert!(after.body.contains("Jellyfin"));
    // Tiles for Power Users and above stay hidden from strangers.
    assert!(!after.body.contains("Downloads"));

    // Deleting asks first, and the log has it all.
    let confirm = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboards/delete?id={servers}"),
        )
        .await;
    assert!(confirm.body.contains("Delete this dashboard?"));
    let deleted = server
        .post(
            &mut admin,
            "/admin/dashboards/delete",
            &format!("id={servers}"),
        )
        .await;
    assert_eq!(deleted.location(), "/admin/dashboards?notice=deleted");
    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    for event in [
        "Added a dashboard",
        "Changed a dashboard",
        "Deleted a dashboard",
    ] {
        assert!(log.body.contains(event), "{event}");
    }
    assert!(log.body.contains("everyone, even without signing in"));
}

// ----- pages and the homepage (step 10) -------------------------------------------

/// Makes a page from a template and returns its number.
async fn make_page(server: &Server, admin: &mut Browser, template: &str, title: &str) -> String {
    let made = server
        .post(
            admin,
            "/admin/pages",
            &format!("template={template}&title={title}"),
        )
        .await;
    let location = made.location().to_string();
    assert!(
        location.ends_with("&notice=made"),
        "{location}: {}",
        made.body
    );
    location
        .trim_start_matches("/admin/page?id=")
        .trim_end_matches("&notice=made")
        .to_string()
}

/// Saves a page's settings (and optionally a picture) the way the form does.
async fn save_page(
    server: &Server,
    admin: &mut Browser,
    id: &str,
    fields: &[(&str, &str)],
    picture: Option<(&str, &[u8])>,
) -> Answer {
    let mut parts: Vec<Part<'_>> = vec![Part::Text("id", id)];
    for (name, value) in fields {
        parts.push(Part::Text(name, value));
    }
    parts.push(match picture {
        Some((name, bytes)) => Part::File("picture", name, bytes),
        None => Part::File("picture", "", b""),
    });
    server.upload(admin, "/admin/page", &parts).await
}

const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

#[tokio::test]
async fn admins_make_pages_and_the_sign_in_screen_welcomes_strangers() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let mut stranger = Browser::default();

    // A Help page from its template: it starts with text and a layout.
    let help = make_page(&server, &mut admin, "help", "").await;
    let editor = server
        .get(&mut admin, BOTTLESHIP, &format!("/admin/page?id={help}"))
        .await;
    assert!(editor.body.contains("# Signing in"));
    assert!(editor.body.contains("value=\"help\" checked"));
    // New pages are for admins only: Robin can't see it yet.
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/p/help").await.status,
        StatusCode::NOT_FOUND
    );

    // Filled in, with a picture and a link, for everyone.
    let body = "Start here.\n\n# Signing in\nUse your name.\n\n![Where the sign-in button is](sign-in.png)\n\n# Apps\nSee [the dashboard](/dashboards) or [x](javascript:alert(1)).";
    let saved = save_page(
        &server,
        &mut admin,
        &help,
        &[
            ("title", "Help"),
            ("slug", "help"),
            ("layout", "help"),
            ("body", body),
            ("access", "everyone"),
        ],
        Some(("Sign In.PNG", PNG)),
    )
    .await;
    assert!(
        saved.location().ends_with("notice=picture_added"),
        "{}",
        saved.body
    );

    // The theme reaches it, like every page.
    assert_eq!(use_theme(&server, &mut admin, "standard").await, "");
    let page = server.get(&mut stranger, BOTTLESHIP, "/p/help").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("/static/theme.css?v=2"));
    // The Help layout lists the big headings at the top.
    assert!(page.body.contains("On this page"));
    assert!(page.body.contains("href=\"#section-1\">Signing in</a>"));
    assert!(page.body.contains("<h2 id=\"section-2\">Apps</h2>"));
    // The picture, described, from Bottleship itself.
    assert!(page.body.contains("alt=\"Where the sign-in button is\""));
    let picture = server
        .get(
            &mut stranger,
            BOTTLESHIP,
            &format!("/page-picture?page={help}&name=sign-in.png"),
        )
        .await;
    assert_eq!(picture.status, StatusCode::OK);
    assert_eq!(picture.headers["content-type"], "image/png");
    // A safe link works; one that could run code stays as text.
    assert!(
        page.body
            .contains("<a href=\"/dashboards\">the dashboard</a>")
    );
    assert!(!page.body.contains("href=\"javascript"));
    assert!(page.body.contains("[x](javascript:alert(1))"));

    // Pictures must be pictures, and must be described.
    let svg = save_page(
        &server,
        &mut admin,
        &help,
        &[
            ("title", "Help"),
            ("slug", "help"),
            ("layout", "help"),
            ("body", body),
            ("access", "everyone"),
        ],
        Some(("evil.svg", b"<svg onload=alert(1)>")),
    )
    .await;
    assert!(svg.body.contains("Choose a PNG, JPEG, GIF or WebP picture"));
    let undescribed = save_page(
        &server,
        &mut admin,
        &help,
        &[
            ("title", "Help"),
            ("slug", "help"),
            ("layout", "help"),
            ("body", "![](sign-in.png)"),
            ("access", "everyone"),
        ],
        None,
    )
    .await;
    assert!(
        undescribed
            .body
            .contains("Every picture needs a description")
    );

    // A questions-and-answers page opens each answer from its question.
    let faq = make_page(&server, &mut admin, "faq", "").await;
    save_page(
        &server,
        &mut admin,
        &faq,
        &[
            ("title", "Questions"),
            ("slug", "questions"),
            ("layout", "faq"),
            ("body", "# Can I invite a friend?\nYes."),
            ("access", "signed_in"),
        ],
        None,
    )
    .await;
    let questions = server.get(&mut robin, BOTTLESHIP, "/p/questions").await;
    assert!(
        questions
            .body
            .contains("<summary>Can I invite a friend?</summary>")
    );
    // Signed-in only: a stranger is asked to sign in first.
    let away = server.get(&mut stranger, BOTTLESHIP, "/p/questions").await;
    assert!(away.location().starts_with("/login?next="));
    // A draft is for admins only.
    save_page(
        &server,
        &mut admin,
        &faq,
        &[
            ("title", "Questions"),
            ("slug", "questions"),
            ("layout", "faq"),
            ("body", "x"),
            ("access", "signed_in"),
            ("draft", "1"),
        ],
        None,
    )
    .await;
    assert_eq!(
        server
            .get(&mut robin, BOTTLESHIP, "/p/questions")
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // No homepage (2026-11-13): strangers always get the sign-in screen.
    assert_eq!(
        server.get(&mut stranger, BOTTLESHIP, "/").await.location(),
        "/login"
    );
    assert_eq!(
        server
            .post(&mut admin, "/admin/homepage", "homepage=page%3A1")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // It carries the admin's message (the page format, links checked) and
    // links to pages open to everyone: Help, but not the members' page.
    let message = "This is the Harbour family server, not a scam.\n\nAsk [X](mailto:x@example.com) for an account. [x](javascript:alert(1))\n\n# Down for maintenance\nSaturday morning.";
    let saved = server
        .post(
            &mut admin,
            "/admin/settings/sign-in-message",
            &format!("sign_in_message={}", encoded(message)),
        )
        .await;
    assert!(
        saved.location().contains("notice=message_saved"),
        "{}",
        saved.body
    );
    let door = server.get(&mut stranger, BOTTLESHIP, "/login").await;
    assert_eq!(door.status, StatusCode::OK);
    assert!(
        door.body
            .contains("<p>This is the Harbour family server, not a scam.</p>")
    );
    assert!(
        door.body.contains("<a href=\"mailto:x@example.com\">X</a>"),
        "{}",
        door.body
    );
    assert!(!door.body.contains("href=\"javascript"));
    assert!(door.body.contains("<h2>Down for maintenance</h2>"));
    assert!(door.body.contains("Help and information"));
    assert!(door.body.contains("<a href=\"/p/help\">Help</a>"));
    assert!(!door.body.contains("/p/questions"));
    // The sign-in form is still there.
    assert!(door.body.contains("name=\"password\""));
    // Too long: refused, the old message stays.
    let long = "x".repeat(2001);
    let refused = server
        .post(
            &mut admin,
            "/admin/settings/sign-in-message",
            &format!("sign_in_message={long}"),
        )
        .await;
    assert!(
        refused.body.contains("2000 characters or fewer"),
        "{}",
        refused.body
    );
    assert!(
        server
            .get(&mut stranger, BOTTLESHIP, "/login")
            .await
            .body
            .contains("not a scam")
    );

    // Signed in: each rank opens to its dashboard, else Bottleship Home.
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.status,
        StatusCode::OK
    );
    let dashboard = add_dashboard(&server, &mut admin, "Server").await;
    let set = server
        .post(
            &mut admin,
            "/admin/landing",
            &format!("home_admins=dashboard%3A{dashboard}&home_users=dashboard%3A{dashboard}"),
        )
        .await;
    assert_eq!(set.location(), "/admin/landing?notice=saved");
    assert_eq!(
        server.get(&mut admin, BOTTLESHIP, "/").await.location(),
        format!("/dashboard?id={dashboard}")
    );
    // A dashboard Robin may not see: Bottleship Home instead.
    assert_eq!(
        server.get(&mut robin, BOTTLESHIP, "/").await.status,
        StatusCode::OK
    );
    // A tampered value is Bottleship Home.
    server
        .post(
            &mut admin,
            "/admin/landing",
            "home_admins=https%3A%2F%2Fevil.example",
        )
        .await;
    assert_eq!(
        server.get(&mut admin, BOTTLESHIP, "/").await.status,
        StatusCode::OK
    );

    // Members can't change pages, landing or the message.
    for (path, form) in [
        ("/admin/pages", "template=blank&title=Mine".to_string()),
        (
            "/admin/landing",
            format!("home_users=dashboard%3A{dashboard}"),
        ),
        (
            "/admin/settings/sign-in-message",
            "sign_in_message=hi".to_string(),
        ),
        ("/admin/pages/delete", format!("id={help}")),
    ] {
        assert_eq!(
            server.post(&mut robin, path, &form).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }

    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("Added a page"));
    assert!(log.body.contains("Changed a page"));
}

/// A form value, encoded the way a browser sends it.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

// ----- files on disk, any size (2026-11-13 and 2026-11-14) ----------------

/// The files kept in the data folder's website store, not counting any
/// being written.
fn stored_files(server: &Server) -> usize {
    let root = server._folder.path().join("site-files");
    let Ok(folders) = std::fs::read_dir(&root) else {
        return 0;
    };
    folders
        .map(|folder| folder.unwrap())
        .filter(|folder| folder.file_name() != "incoming")
        .map(|folder| std::fs::read_dir(folder.path()).unwrap().count())
        .sum()
}

/// A video on a website is kept as a file on disk, sent in parts when a
/// browser asks for them (which is how video plays and seeks), and deleted
/// with the website.
#[tokio::test]
async fn a_video_is_kept_on_disk_sent_in_parts_and_deleted_with_its_site() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Readable bytes, so the test can compare the answers as text.
    let video: Vec<u8> = (0..300_000u32).map(|n| b'a' + (n % 26) as u8).collect();
    let id = server
        .add_blog(
            &mut admin,
            &zip(&[("index.html", b"films"), ("clip.mp4", &video)]),
        )
        .await;
    assert_eq!(stored_files(&server), 2);

    let mut visitor = Browser::default();
    let whole = server.get(&mut visitor, BLOG, "/clip.mp4").await;
    assert_eq!(whole.status, StatusCode::OK);
    assert_eq!(whole.header("accept-ranges"), "bytes");
    assert_eq!(whole.header("content-length"), "300000");
    assert_eq!(whole.body.as_bytes(), video.as_slice());

    let part = server
        .send(
            &mut visitor,
            Method::GET,
            BLOG,
            "/clip.mp4",
            &[("range", "bytes=100-199")],
            Vec::new(),
        )
        .await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.header("content-range"), "bytes 100-199/300000");
    assert_eq!(part.body.as_bytes(), &video[100..200]);

    let end = server
        .send(
            &mut visitor,
            Method::GET,
            BLOG,
            "/clip.mp4",
            &[("range", "bytes=-10")],
            Vec::new(),
        )
        .await;
    assert_eq!(end.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(end.body.as_bytes(), &video[video.len() - 10..]);

    let past = server
        .send(
            &mut visitor,
            Method::GET,
            BLOG,
            "/clip.mp4",
            &[("range", "bytes=300000-")],
            Vec::new(),
        )
        .await;
    assert_eq!(past.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(past.header("content-range"), "bytes */300000");

    // Deleting the website deletes its files from the disk too.
    let deleted = server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/delete",
            &format!("id={id}"),
        )
        .await;
    assert_eq!(
        deleted.location(),
        "/admin/pages/subdomains?notice=site_deleted"
    );
    assert_eq!(stored_files(&server), 0);
}

/// A turned-down upload leaves nothing behind on the disk, and files an
/// older version still uses stay.
#[tokio::test]
async fn a_turned_down_upload_leaves_no_files_behind() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = server
        .add_blog(&mut admin, &zip(&[("index.html", b"kept")]))
        .await;
    assert_eq!(stored_files(&server), 1);
    // A good file, then one whose checksum is wrong: turned down after the
    // first was already unpacked.
    let mut broken = zip(&[
        ("index.html", b"kept"),
        ("new.css", b"body {}"),
        ("bad.html", b"hello there"),
    ]);
    let at = broken.windows(5).position(|w| w == b"hello").unwrap();
    broken[at] = b'j';
    let refused = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/upload",
            &[
                Part::Text("id", &id),
                Part::File("site_file", "site.zip", &broken),
            ],
        )
        .await;
    assert_eq!(
        refused.status,
        StatusCode::OK,
        "the form again, with the problem"
    );
    assert_eq!(stored_files(&server), 1, "only the live version's file");
    let mut visitor = Browser::default();
    assert_eq!(server.get(&mut visitor, BLOG, "/").await.body, "kept");
}

/// The owner dropped the upload limits (2026-11-13): more than the old 100 MB goes
/// in. Slow on the Pi (several minutes in a debug build), so run on
/// purpose: `cargo test --test sites -- --ignored`.
#[tokio::test]
#[ignore = "slow: over 100 MB; run on dev-box with --ignored"]
async fn an_upload_bigger_than_the_old_limit_goes_in() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let big: Vec<u8> = (0..110_000_000u32).map(|n| b'a' + (n % 26) as u8).collect();
    let id = server
        .add_blog(
            &mut admin,
            &zip(&[("index.html", b"big"), ("big.bin", &big)]),
        )
        .await;
    assert!(!id.is_empty());
    let mut visitor = Browser::default();
    let tail = server
        .send(
            &mut visitor,
            Method::GET,
            BLOG,
            "/big.bin",
            &[("range", "bytes=-5")],
            Vec::new(),
        )
        .await;
    assert_eq!(tail.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(tail.body.as_bytes(), &big[big.len() - 5..]);
}

// ----- members area (step 20, f48): the roadmap's "Done when" ---------------

/// The picture a QR code of `text` is, as Bottleship draws it (the path of its
/// black squares), so a test can tell what a code on a page holds.
fn qr_squares(text: &str) -> String {
    use qrcodegen::{QrCode, QrCodeEcc};
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).unwrap();
    let mut squares = String::new();
    for y in 0..code.size() {
        for x in 0..code.size() {
            if code.get_module(x, y) {
                squares.push_str(&format!("M{},{}h1v1h-1z", x + 4, y + 4));
            }
        }
    }
    squares
}

#[tokio::test]
async fn an_invite_qr_code_lets_a_new_person_join_the_members_group_and_see_its_pages() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    // 1. A "Members" group, and a page only that group sees.
    let members = server.make_group(&mut admin, "Members").await;
    let page = make_page(&server, &mut admin, "blank", "").await;
    let saved = save_page(
        &server,
        &mut admin,
        &page,
        &[
            ("title", "Club news"),
            ("slug", "club-news"),
            ("layout", "plain"),
            ("body", "Meeting on Thursday."),
            ("access", "groups"),
            ("group", &members),
        ],
        None,
    )
    .await;
    assert!(!saved.body.contains("problem"), "{}", saved.body);

    // 2. An invite for one person into that group; the page has a QR code of the
    // link, and the link and the code in words.
    let made = server
        .post(
            &mut admin,
            "/admin/invites",
            &format!("days=7&group={members}"),
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let start = made.body.find("id=\"invite-link\">").unwrap() + "id=\"invite-link\">".len();
    let link = made.body[start..][..made.body[start..].find('<').unwrap()].replace("&amp;", "&");
    assert!(
        link.starts_with("http://bottleship.lan:8585/join?code="),
        "{link}"
    );
    assert!(made.body.contains("id=\"invite-code\""));
    assert!(made.body.contains("Works until"));
    let drawn = format!("d=\"{}\"", qr_squares(&link));
    assert!(made.body.contains(&drawn), "the QR code holds the link");

    // 3. A new person scans it (opens the link), joins, and sees the page.
    let path = &link["http://bottleship.lan:8585".len()..];
    let code = path.trim_start_matches("/join?code=");
    let mut robin = Browser::default();
    let form = server.get(&mut robin, BOTTLESHIP, path).await;
    assert_eq!(form.status, StatusCode::OK, "{}", form.body);
    let joined = server
        .post(
            &mut robin,
            "/join",
            &format!("code={code}&username=Robin&password=robins+own+password&password_again=robins+own+password"),
        )
        .await;
    assert_eq!(joined.status, StatusCode::SEE_OTHER, "{}", joined.body);
    let seen = server.get(&mut robin, BOTTLESHIP, "/p/club-news").await;
    assert_eq!(seen.status, StatusCode::OK);
    assert!(seen.body.contains("Meeting on Thursday."));

    // 4. Someone signed in but not in the group, and a signed-out visitor,
    // can't see it.
    let mut other = server.member(&mut admin, "Alex", None).await;
    assert_eq!(
        server
            .get(&mut other, BOTTLESHIP, "/p/club-news")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let mut stranger = Browser::default();
    let away = server.get(&mut stranger, BOTTLESHIP, "/p/club-news").await;
    assert_ne!(away.status, StatusCode::OK);
    assert!(!away.body.contains("Meeting on Thursday."));

    // The invite was for one person, so it has ended; the admin sees who joined.
    let waiting = server.get(&mut admin, BOTTLESHIP, "/admin/invites").await;
    assert!(!waiting.body.contains("1 of 1"), "{}", waiting.body);
    let ended = server
        .get(&mut admin, BOTTLESHIP, "/admin/invites?part=ended")
        .await;
    assert!(ended.body.contains("Robin"), "{}", ended.body);
    assert!(ended.body.contains("Every use was taken"), "{}", ended.body);
}

/// A huge text box next to the file is refused, not read whole into memory
/// (#15).
#[tokio::test]
async fn a_huge_text_field_in_a_website_upload_is_refused() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let site = zip(&[("index.html", b"hi")]);
    let huge = "a".repeat(10 * 1024 * 1024);
    let answer = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.bottleship.lan"),
                Part::Text("notes", &huge),
                Part::File("site_file", "blog.zip", &site),
            ],
        )
        .await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
    let list = server
        .get(&mut admin, BOTTLESHIP, "/admin/pages/subdomains")
        .await;
    assert!(list.body.contains("No subdomains yet."));

    // A normal-sized extra box still goes in.
    let fine = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.bottleship.lan"),
                Part::Text("notes", "short"),
                Part::File("site_file", "blog.zip", &site),
            ],
        )
        .await;
    assert_eq!(fine.status, StatusCode::SEE_OTHER, "{}", fine.body);
}

/// Adding a widget, or changing its app, address or key, needs an admin who
/// signed in with two-factor; so does pointing it (or an app tile) at Bottleship's
/// own back rooms or a link-local address, which nobody may (#16).
#[tokio::test]
async fn widget_changes_need_two_factor_and_back_rooms_are_refused() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    // Robin is an admin too, without two-factor.
    let sam_session = {
        let token = sam
            .bottleship_cookie()
            .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
            .unwrap()
            .to_string();
        match server.auth.session_for_token(&token, now()).await.unwrap() {
            Some(bottleship::auth::Session::TwoStepAdmin(admin)) => admin.as_admin(),
            other => panic!("{other:?}"),
        }
    };
    server
        .auth
        .create_account(
            &sam_session,
            "Robin",
            "robins own long password",
            Role::Admin,
            now(),
        )
        .await
        .unwrap();
    let mut robin = server.signed_in("Robin", "robins own long password").await;
    let chosen = server
        .post(
            &mut robin,
            "/account/password",
            "current_password=robins+own+long+password&new_password=my+own+password&new_password_again=my+own+password",
        )
        .await;
    assert_eq!(chosen.location(), "/account?notice=password_changed");

    let board = add_dashboard(&server, &mut sam, "Home").await;
    let widget = format!(
        "kind=widget&title=Coming+up&service=sonarr&access=same&fetch_from={}&secret={KEY}",
        encoded(&sonarr)
    );
    // Without two-factor: no new widget.
    let refused = add_tile(&server, &mut robin, &board, &widget).await;
    assert!(
        refused.body.contains("signed in with two-factor"),
        "{}",
        refused.body
    );
    // With it: fine.
    let added = add_tile(&server, &mut sam, &board, &widget).await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );
    let editor = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    let tile = tile_order(&editor.body)[0].clone();
    let dashboards =
        bottleship::dashboards::Dashboards::new(server.db.clone(), server.auth.widget_sealer());
    let saved = || async {
        dashboards.widget_jobs().await.unwrap()[0]
            .fetch_from
            .clone()
    };

    // Robin can't change the address, with or without the key typed, nor
    // the key alone.
    let (elsewhere, _) = fake_sonarr(KEY).await;
    for change in [
        format!("fetch_from={}&secret={KEY}", encoded(&elsewhere)),
        format!("fetch_from={}", encoded(&elsewhere)),
        format!("fetch_from={}&secret={KEY}", encoded(&sonarr)),
    ] {
        let refused = server
            .post(
                &mut robin,
                "/admin/dashboard/tile",
                &format!("id={tile}&title=Soon&service=sonarr&access=same&{change}"),
            )
            .await;
        assert!(
            refused.body.contains("signed in with two-factor"),
            "{change}: {}",
            refused.body
        );
        assert_eq!(saved().await, sonarr);
    }
    // But a new title alone is fine for Robin.
    let titled = server
        .post(
            &mut robin,
            "/admin/dashboard/tile",
            &format!(
                "id={tile}&title=Soon&service=sonarr&access=same&fetch_from={}",
                encoded(&sonarr)
            ),
        )
        .await;
    assert!(
        titled.location().ends_with("notice=tile_saved"),
        "{}",
        titled.body
    );

    // Nobody may point a widget or an app tile at the back rooms.
    for place in [
        "http://169.254.169.254",
        "http://127.0.0.1:2019",
        "http://[fe80::1]:80",
    ] {
        let form = format!(
            "kind=widget&title=Bad&service=sonarr&access=same&fetch_from={}&secret={KEY}",
            encoded(place)
        );
        let refused = add_tile(&server, &mut sam, &board, &form).await;
        assert!(
            refused.body.contains("never reads from"),
            "{place}: {}",
            refused.body
        );
        let moved = server
            .post(
                &mut sam,
                "/admin/dashboard/tile",
                &format!(
                    "id={tile}&title=Soon&service=sonarr&access=same&fetch_from={}&secret={KEY}",
                    encoded(place)
                ),
            )
            .await;
        assert!(
            moved.body.contains("never reads from"),
            "{place}: {}",
            moved.body
        );
        assert_eq!(saved().await, sonarr);
        let app = format!(
            "kind=app&title=Bad&address={}&access=same",
            encoded(&format!("{place}/"))
        );
        let refused = add_tile(&server, &mut sam, &board, &app).await;
        assert!(
            refused.body.contains("never checks"),
            "{place}: {}",
            refused.body
        );
    }
    // Other ports on this machine are normal.
    let ok = add_tile(
        &server,
        &mut sam,
        &board,
        "kind=app&title=Jellyfin&address=http%3A%2F%2F127.0.0.1%3A8096&access=same",
    )
    .await;
    assert!(ok.location().ends_with("notice=tile_added"), "{}", ok.body);
}

// ----- app connections (step 29) ---------------------------------------------

#[tokio::test]
async fn a_new_connection_starts_on_choose_an_app_and_an_unchosen_app_is_flagged_on_its_field() {
    // Design review 2026-11-23 (#201): no app is picked for you, and a
    // missing choice is told at the App field, not the Name field.
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/connections")
        .await;
    assert!(
        page.body
            .contains(r#"<option value="" selected>Choose an app</option>"#),
        "{}",
        page.body
    );
    let sent = server
        .post(
            &mut admin,
            "/admin/connections",
            "name=Mine&kind=&address=http%3A%2F%2F192.168.1.20%3A8989&secret=",
        )
        .await;
    assert_ne!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    assert!(sent.body.contains(r#"id="kind-problem""#), "{}", sent.body);
    assert!(
        sent.body.contains(r#"aria-invalid="true""#),
        "{}",
        sent.body
    );
    assert!(!sent.body.contains(r#"id="name-problem""#), "{}", sent.body);
}

#[tokio::test]
async fn app_connections_are_set_up_once_checked_and_never_show_their_key() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, seen) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let added = server
        .post(
            &mut admin,
            "/admin/connections",
            &format!(
                "name=Sonarr&kind=sonarr&address={}&secret={KEY}",
                encoded(&sonarr)
            ),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/connections")
        .await;
    assert!(page.body.contains("Sonarr") && page.body.contains(&sonarr));
    assert!(!page.body.contains(KEY), "the key is never shown");
    // "Check it" asks Sonarr with the key, from the server.
    let id = page
        .body
        .split("name=\"id\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    let checked = server
        .post(&mut admin, "/admin/connections/check", &format!("id={id}"))
        .await;
    assert!(checked.body.contains("its key works"), "{}", checked.body);
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|request| request.contains(KEY))
    );
    // A new address without the key: refused (never sent somewhere new).
    let (elsewhere, seen_elsewhere) = fake_sonarr(KEY).await;
    let moved = server
        .post(
            &mut admin,
            "/admin/connections/save",
            &format!(
                "id={id}&name=Sonarr&kind=sonarr&address={}",
                encoded(&elsewhere)
            ),
        )
        .await;
    assert!(moved.body.contains("type the key again"), "{}", moved.body);
    assert!(seen_elsewhere.lock().unwrap().is_empty());
    // A widget tile for the same address uses the saved key: no key typed.
    let board = add_dashboard(&server, &mut admin, "Home").await;
    let tile = add_tile(
        &server,
        &mut admin,
        &board,
        &format!(
            "kind=widget&title=Coming+up&service=sonarr&access=same&fetch_from={}",
            encoded(&sonarr)
        ),
    )
    .await;
    assert_eq!(tile.status, StatusCode::SEE_OTHER, "{}", tile.body);
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/connections")
        .await;
    assert_eq!(
        page.body.matches("<tr>").count(),
        2,
        "one app, one connection"
    );
    // Removing a connection a tile uses asks first.
    let ask = server
        .post(&mut admin, "/admin/connections/remove", &format!("id={id}"))
        .await;
    assert!(ask.body.contains("tiles_ok"), "{}", ask.body);
    let removed = server
        .post(
            &mut admin,
            "/admin/connections/remove",
            &format!("id={id}&tiles_ok=1"),
        )
        .await;
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn adding_an_app_saves_it_and_says_whether_bottleship_could_reach_it() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _seen) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // Reachable: saved, and said so.
    let reached = server
        .post(
            &mut admin,
            "/admin/connections",
            &format!(
                "name=Sonarr&kind=sonarr&address={}&secret={KEY}",
                encoded(&sonarr)
            ),
        )
        .await;
    assert_eq!(reached.status, StatusCode::SEE_OTHER, "{}", reached.body);
    let id = count_in(
        &server,
        "SELECT id FROM app_connections WHERE name = 'Sonarr'",
    )
    .await;
    assert_eq!(
        reached.location(),
        format!("/admin/connections?notice=added_reached&new={id}")
    );
    let page = server.get(&mut admin, BOTTLESHIP, reached.location()).await;
    // No dashboard shows it yet: said, with a way to put it on one (#597).
    assert!(page.body.contains("Not on a dashboard yet."));
    assert!(page.body.contains("There is no dashboard yet"));
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO dashboards (id, name, position, created_at)
                 VALUES (71, 'Media', 0, 0)",
                [],
            )
        })
        .await
        .unwrap();
    let page = server.get(&mut admin, BOTTLESHIP, reached.location()).await;
    assert!(page.body.contains("Show it on this dashboard"));
    assert!(page.body.contains(r#"name="add" value="sonarr""#));
    assert!(
        page.body
            .contains(&format!(r#"name="connection" value="{id}""#))
    );
    assert!(page.body.contains(r#"<option value="71">Media</option>"#));
    // Without the new app's number, or once an item shows it, it isn't said.
    let plain = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/connections?notice=added_reached",
        )
        .await;
    assert!(!plain.body.contains("Not on a dashboard yet."));
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO tiles (id, dashboard_id, kind, title, options)
                 VALUES (72, 71, 'appnews', 'Shows', json_object('connections', json_array(?1)))",
                [id],
            )
        })
        .await
        .unwrap();
    let shown = server.get(&mut admin, BOTTLESHIP, reached.location()).await;
    assert!(!shown.body.contains("Not on a dashboard yet."));
    assert!(
        page.body.contains("Saved. Bottleship reached the app."),
        "{}",
        page.body
    );
    // Nothing listening: still saved, and the reason is said.
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let unreached = server
        .post(
            &mut admin,
            "/admin/connections",
            &format!(
                "name=Radarr&kind=radarr&address={}&secret={KEY}",
                encoded(&closed)
            ),
        )
        .await;
    assert_eq!(
        unreached.status,
        StatusCode::SEE_OTHER,
        "{}",
        unreached.body
    );
    assert!(
        unreached
            .location()
            .starts_with("/admin/connections?notice=added_unreached&why="),
        "{}",
        unreached.location()
    );
    let page = server
        .get(&mut admin, BOTTLESHIP, unreached.location())
        .await;
    assert!(
        page.body
            .contains("Saved. Bottleship could not reach the app:"),
        "{}",
        page.body
    );
    assert!(page.body.contains("Radarr"));
    // Test on the form asks without saving anything.
    let tested = server
        .post(
            &mut admin,
            "/admin/connections/test",
            &format!(
                "name=Lidarr&kind=sonarr&address={}&secret={KEY}",
                encoded(&sonarr)
            ),
        )
        .await;
    assert_eq!(tested.status, StatusCode::OK, "{}", tested.body);
    assert!(
        tested.body.contains("Bottleship reached the app."),
        "{}",
        tested.body
    );
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/connections")
        .await;
    assert!(!page.body.contains("Lidarr</th>"), "a test saves nothing");
}

#[tokio::test]
async fn removing_an_app_a_waiting_invite_names_says_so_first_and_the_invite_stays() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let id: i64 = server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('Jellyfin', 'jellyfin', 'http://192.0.2.5:8096', 0)",
                [],
            )?;
            let connection = db.last_insert_rowid();
            db.execute(
                "INSERT INTO invites (code_hash, made_by, made_at, expires_at, max_uses)
                 VALUES (x'01', (SELECT id FROM accounts ORDER BY id LIMIT 1), 0, 9999999999, 1)",
                [],
            )?;
            let invite = db.last_insert_rowid();
            db.execute(
                "INSERT INTO invite_apps (invite_id, connection_id) VALUES (?1, ?2)",
                (invite, connection),
            )?;
            Ok(connection)
        })
        .await
        .unwrap();
    let ask = server
        .post(&mut admin, "/admin/connections/remove", &format!("id={id}"))
        .await;
    assert!(ask.body.contains("tiles_ok"), "{}", ask.body);
    assert!(
        ask.body
            .contains("Waiting invites that also make an account here: 1."),
        "{}",
        ask.body
    );
    let removed = server
        .post(
            &mut admin,
            "/admin/connections/remove",
            &format!("id={id}&tiles_ok=1"),
        )
        .await;
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
    // The invite is still waiting; it just no longer names the app.
    let (waiting, named): (i64, i64) = server
        .db
        .call(|db| {
            Ok((
                db.query_row(
                    "SELECT COUNT(*) FROM invites WHERE used_at IS NULL AND cancelled_at IS NULL",
                    [],
                    |row| row.get(0),
                )?,
                db.query_row("SELECT COUNT(*) FROM invite_apps", [], |row| row.get(0))?,
            ))
        })
        .await
        .unwrap();
    assert_eq!((waiting, named), (1, 0));
}

#[tokio::test]
async fn app_connections_need_two_factor() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let refused = server
        .post(
            &mut admin,
            "/admin/connections",
            "name=Sonarr&kind=sonarr&address=http%3A%2F%2Fsonarr%3A8989",
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/connections")
        .await;
    assert!(!page.body.contains("http://sonarr:8989"));
}

#[tokio::test]
async fn settings_that_need_two_factor_say_so_before_anything_is_filled_in() {
    let server = Server::new().await;
    let mut owner = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut plain = server.password_only_admin(&mut owner).await;
    for path in [
        "/admin/machines",
        "/admin/connections",
        "/admin/notifications",
        "/admin/tokens",
    ] {
        let page = server.get(&mut plain, BOTTLESHIP, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(
            page.body.contains("<fieldset class=\"gated\" disabled"),
            "{path}: {}",
            page.body
        );
        // The way out leads back to this page.
        let link = format!("/account?then={path}#two-factor-heading");
        assert!(page.body.contains(&link), "{path}: {}", page.body);
        assert!(!page.body.contains("sign in again"), "{path}");
        let page = server.get(&mut owner, BOTTLESHIP, path).await;
        assert!(!page.body.contains("class=\"gated\""), "{path}");
    }
    // Cloudflare is the owner's: a Co-Admin is told that instead.
    let page = server
        .get(&mut owner, BOTTLESHIP, "/admin/cloudflare")
        .await;
    assert!(!page.body.contains("class=\"gated\""), "{}", page.body);
    // Hiding a found app needs no two-factor, so that list stays usable.
    let page = server
        .get(&mut plain, BOTTLESHIP, "/admin/connections?tab=found")
        .await;
    assert!(page.body.contains("two-factor-heading"), "{}", page.body);
    assert!(!page.body.contains("class=\"gated\""), "{}", page.body);
}

#[tokio::test]
async fn the_add_app_form_knows_which_apps_use_an_account_domain() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/connections")
        .await;
    let kinds = page
        .body
        .split("data-for-kinds=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("the domain box names its apps");
    let kinds = kinds.replace("&quot;", "\"");
    let kinds: Vec<String> = serde_json::from_str(&kinds).unwrap();
    for app in ["synapse", "stalwart", "stalwart-lock"] {
        assert!(kinds.iter().any(|kind| kind == app), "{app}: {kinds:?}");
    }
    assert!(!kinds.iter().any(|kind| kind == "sonarr"), "{kinds:?}");
    // The box and the address are on the page, so both work with no script.
    assert!(page.body.contains("name=\"account_domain\""));
    assert!(page.body.contains("name=\"public_address\""));
}

#[tokio::test]
async fn a_key_for_a_shared_app_connection_is_changed_on_its_own_page() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    let form = format!(
        "kind=widget&title=One&service=sonarr&access=same&fetch_from={}",
        encoded(&sonarr)
    );
    let first = add_tile(&server, &mut admin, &board, &format!("{form}&secret={KEY}")).await;
    assert_eq!(first.status, StatusCode::SEE_OTHER, "{}", first.body);
    // A second tile for the same Sonarr shares the connection and its key.
    let second = add_tile(&server, &mut admin, &board, &form).await;
    assert_eq!(second.status, StatusCode::SEE_OTHER, "{}", second.body);
    // Now a key typed on a widget form would change both: refused.
    let third = add_tile(
        &server,
        &mut admin,
        &board,
        &format!("{form}&secret=wrongkey0000000000000000"),
    )
    .await;
    assert!(
        third.body.contains("Other widgets use this"),
        "{}",
        third.body
    );
}

#[tokio::test]
async fn a_connections_app_cant_change_under_its_widgets() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (sonarr, _) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    let tile = add_tile(
        &server,
        &mut admin,
        &board,
        &format!(
            "kind=widget&title=One&service=sonarr&access=same&fetch_from={}&secret={KEY}",
            encoded(&sonarr)
        ),
    )
    .await;
    assert_eq!(tile.status, StatusCode::SEE_OTHER, "{}", tile.body);
    let changed = server
        .post(
            &mut admin,
            "/admin/connections/save",
            &format!("id=1&name=Sonarr&kind=radarr&address={}", encoded(&sonarr)),
        )
        .await;
    assert!(
        changed.body.contains("can't change to another"),
        "{}",
        changed.body
    );
    // An app that isn't available is refused for a connection.
    let unknown = server
        .post(
            &mut admin,
            "/admin/connections",
            "name=X&kind=nonesuch&address=http%3A%2F%2Fx%3A1",
        )
        .await;
    assert_ne!(unknown.status, StatusCode::SEE_OTHER);
}

// ----- tokens for scripts and publishing from Git (step 34) -------------------------

fn token_in(body: &str) -> String {
    let start = body.find("bst_").unwrap();
    body[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect()
}

async fn script_upload(
    server: &Server,
    site: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> Answer {
    server
        .send(
            &mut Browser::default(),
            Method::POST,
            BOTTLESHIP,
            &format!("/api/sites/{site}/upload"),
            headers,
            body,
        )
        .await
}

#[tokio::test]
async fn a_script_publishes_a_site_with_its_token_and_nothing_else() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let blog = server
        .add_site(&mut admin, "blog.lan", b"<h1>first</h1>")
        .await;
    server
        .add_site(&mut admin, "shop.lan", b"<h1>shop</h1>")
        .await;

    let made = server
        .post(
            &mut admin,
            "/admin/tokens",
            &format!("name=CI&site={blog}&days="),
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let token = token_in(&made.body);
    assert_eq!(token.len(), 47, "{token}");
    let bearer = format!("Bearer {token}");
    // Bigger than an ordinary form may be.
    let page = format!("<h1>from CI</h1>{}", "x".repeat(40_000));
    let site_zip = zip(&[("index.html", page.as_bytes())]);

    let sent = script_upload(
        &server,
        "blog.lan",
        &[("authorization", &bearer)],
        site_zip.clone(),
    )
    .await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    assert!(sent.body.contains("version 2 is live"), "{}", sent.body);
    let live = server.get(&mut Browser::default(), "blog.lan", "/").await;
    assert!(live.body.contains("from CI"), "{}", live.body);
    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("token: CI"), "{}", log.body);

    // No token, a token in the address, or only a signed-in cookie: refused.
    let none = script_upload(&server, "blog.lan", &[], site_zip.clone()).await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    assert_eq!(none.headers.get("www-authenticate").unwrap(), "Bearer");
    let in_address = server
        .send(
            &mut Browser::default(),
            Method::POST,
            BOTTLESHIP,
            &format!("/api/sites/blog.lan/upload?token={token}"),
            &[],
            site_zip.clone(),
        )
        .await;
    assert_eq!(in_address.status, StatusCode::UNAUTHORIZED);
    let by_cookie = server
        .send(
            &mut admin,
            Method::POST,
            BOTTLESHIP,
            "/api/sites/blog.lan/upload",
            &[("sec-fetch-site", "same-origin")],
            site_zip.clone(),
        )
        .await;
    assert_eq!(by_cookie.status, StatusCode::UNAUTHORIZED);
    // Another site, or one that doesn't exist: not for this token.
    for other in ["shop.lan", "nothing.lan"] {
        let wrong = script_upload(
            &server,
            other,
            &[("authorization", &bearer)],
            site_zip.clone(),
        )
        .await;
        assert_eq!(wrong.status, StatusCode::FORBIDDEN, "{other}");
    }
    // A refused zip says why.
    let bad = script_upload(
        &server,
        "blog.lan",
        &[("authorization", &bearer)],
        b"not a zip".to_vec(),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);

    // A token stops working when its maker is no longer an admin.
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET role = 'member' WHERE username = 'Sam'",
                [],
            )
        })
        .await
        .unwrap();
    let demoted = script_upload(
        &server,
        "blog.lan",
        &[("authorization", &bearer)],
        site_zip.clone(),
    )
    .await;
    assert_eq!(demoted.status, StatusCode::UNAUTHORIZED);
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET role = 'admin' WHERE username = 'Sam'",
                [],
            )
        })
        .await
        .unwrap();

    // Revoked: refused from then on.
    let tokens = server.get(&mut admin, BOTTLESHIP, "/admin/tokens").await;
    assert!(tokens.body.contains("CI"), "{}", tokens.body);
    assert!(
        !tokens.body.contains(&token),
        "the token is shown only once"
    );
    server
        .post(&mut admin, "/admin/tokens/revoke", "id=1")
        .await;
    let revoked = script_upload(&server, "blog.lan", &[("authorization", &bearer)], site_zip).await;
    assert_eq!(revoked.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn wrong_tokens_are_limited_per_address() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .add_site(&mut admin, "blog.lan", b"<h1>first</h1>")
        .await;
    let wrong = "Bearer bst_0000000000000000000000000000000000000000000";
    for _ in 0..10 {
        let answer =
            script_upload(&server, "blog.lan", &[("authorization", wrong)], Vec::new()).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    }
    let stopped = script_upload(&server, "blog.lan", &[("authorization", wrong)], Vec::new()).await;
    assert_eq!(stopped.status, StatusCode::TOO_MANY_REQUESTS);
    // Signing in still works: wrong tokens are counted apart.
    let signing_in = server
        .post(
            &mut Browser::default(),
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    assert!(
        signing_in.body.contains("Enter your code"),
        "{}",
        signing_in.body
    );

    // The blocked address appears on the Activity page and can be unblocked via UI.
    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("192.168.1.20"), "{}", log.body);
    let lifted = server
        .post(
            &mut admin,
            "/admin/activity/unblock",
            "address=192.168.1.20",
        )
        .await;
    assert_eq!(lifted.location(), "/admin/activity?notice=unblocked");
    let after_ui_unblock =
        script_upload(&server, "blog.lan", &[("authorization", wrong)], Vec::new()).await;
    assert_eq!(after_ui_unblock.status, StatusCode::UNAUTHORIZED);

    // Block again and verify CLI `unblock all` (`None`) lifts it too.
    for _ in 0..9 {
        let answer =
            script_upload(&server, "blog.lan", &[("authorization", wrong)], Vec::new()).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    }
    let stopped_again =
        script_upload(&server, "blog.lan", &[("authorization", wrong)], Vec::new()).await;
    assert_eq!(stopped_again.status, StatusCode::TOO_MANY_REQUESTS);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    #[allow(clippy::disallowed_methods)]
    let lifted_cli = server
        .auth
        .unblock_from_server_shell(None, now)
        .await
        .unwrap();
    assert_eq!(lifted_cli, 1);
    let after_cli_unblock =
        script_upload(&server, "blog.lan", &[("authorization", wrong)], Vec::new()).await;
    assert_eq!(after_cli_unblock.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn site_upload_not_allowed_is_rate_limited_and_valid_target_still_works() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let blog = server
        .add_site(&mut admin, "blog.lan", b"<h1>first</h1>")
        .await;
    server
        .add_site(&mut admin, "shop.lan", b"<h1>shop</h1>")
        .await;
    let made = server
        .post(
            &mut admin,
            "/admin/tokens",
            &format!("name=CI&site={blog}&days="),
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let bearer = format!("Bearer {}", token_in(&made.body));

    // A valid token probing wrong or missing site addresses hits 403 up to the
    // limit, then 429 — preventing unthrottled site-address enumeration.
    for i in 0..10 {
        let target = if i % 2 == 0 {
            "shop.lan"
        } else {
            "missing.lan"
        };
        let answer =
            script_upload(&server, target, &[("authorization", &bearer)], Vec::new()).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "try {i}");
    }
    let throttled = script_upload(
        &server,
        "shop.lan",
        &[("authorization", &bearer)],
        Vec::new(),
    )
    .await;
    assert_eq!(throttled.status, StatusCode::TOO_MANY_REQUESTS);

    // A valid token for its own site still works even while the IP is blocked.
    let site_zip = zip(&[("index.html", b"<h1>still works</h1>")]);
    let allowed = script_upload(&server, "blog.lan", &[("authorization", &bearer)], site_zip).await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.body);

    // Additional rate-limited requests do not add failure rows.
    let wrong = "Bearer bst_0000000000000000000000000000000000000000000";
    let bad = script_upload(&server, "blog.lan", &[("authorization", wrong)], Vec::new()).await;
    assert_eq!(bad.status, StatusCode::TOO_MANY_REQUESTS);
    let rows: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM login_failures WHERE subject = 'token-address:192.168.1.20'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(rows, 10);
}

/// A pretend Forgejo on localhost serving one branch's zip, only with the
/// read token. Gives its address.
async fn pretend_forgejo(archive: Vec<u8>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let archive = std::sync::Arc::new(archive);
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let archive = archive.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 8192];
                let n = tcp.read(&mut buffer).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buffer[..n]).to_lowercase();
                let wanted = head.starts_with("get /api/v1/repos/sam/blog/archive/main.zip ")
                    && head.contains("authorization: token readtok");
                let answer = if wanted {
                    let mut out = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        archive.len()
                    )
                    .into_bytes();
                    out.extend_from_slice(&archive);
                    out
                } else {
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_vec()
                };
                let _ = tcp.write_all(&answer).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn signed(secret: &str, body: &[u8]) -> String {
    use hmac::{KeyInit, Mac};
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn hook(server: &Server, site: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
    server
        .send(
            &mut Browser::default(),
            Method::POST,
            BOTTLESHIP,
            &format!("/hooks/git/{site}"),
            headers,
            body.to_vec(),
        )
        .await
}

#[tokio::test]
async fn a_push_to_forgejo_publishes_the_sites_folder() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let blog = server
        .add_site(&mut admin, "blog.lan", b"<h1>first</h1>")
        .await;
    // Forgejo's zips hold everything in a folder named after the repository.
    let archive = zip(&[
        ("blog/README.md", b"not the site"),
        ("blog/public/index.html", b"<h1>from git</h1>"),
    ]);
    let forgejo = pretend_forgejo(archive).await;
    let saved = server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/git",
            &format!(
                "id={blog}&git_kind=forgejo&repository={}&branch=main&folder=public&read_token=readtok",
                encoded(&format!("{forgejo}/sam/blog"))
            ),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let secret_at = saved.body.find("<code class=\"key\">").unwrap() + "<code class=\"key\">".len();
    let secret = saved.body[secret_at..secret_at + 64].to_string();
    assert!(
        saved.body.contains(&format!("/hooks/git/{blog}")),
        "{}",
        saved.body
    );

    let push = br#"{"ref":"refs/heads/main","repository":{"full_name":"sam/blog"}}"#;
    let good = signed(&secret, push);
    // Wrong signature, no signature, another site: refused.
    let forged = hook(
        &server,
        &blog,
        &[
            ("x-forgejo-event", "push"),
            ("x-forgejo-signature", &signed("guess", push)),
        ],
        push,
    )
    .await;
    assert_eq!(forged.status, StatusCode::UNAUTHORIZED);
    let unsigned = hook(&server, &blog, &[("x-forgejo-event", "push")], push).await;
    assert_eq!(unsigned.status, StatusCode::UNAUTHORIZED);
    let elsewhere = hook(
        &server,
        "999",
        &[("x-forgejo-event", "push"), ("x-forgejo-signature", &good)],
        push,
    )
    .await;
    assert_eq!(elsewhere.status, StatusCode::UNAUTHORIZED);
    // Ping, and a push to another branch: answered, nothing published.
    let ping = br#"{"zen":"hi"}"#;
    let pinged = hook(
        &server,
        &blog,
        &[
            ("x-gitea-event", "ping"),
            ("x-gitea-signature", &signed(&secret, ping)),
        ],
        ping,
    )
    .await;
    assert_eq!(pinged.status, StatusCode::OK);
    let other = br#"{"ref":"refs/heads/draft"}"#;
    let ignored = hook(
        &server,
        &blog,
        &[
            ("x-forgejo-event", "push"),
            ("x-forgejo-signature", &signed(&secret, other)),
        ],
        other,
    )
    .await;
    assert!(ignored.body.contains("another branch"), "{}", ignored.body);

    // The push: the public folder is published as version 2.
    let pushed = hook(
        &server,
        &blog,
        &[("x-forgejo-event", "push"), ("x-forgejo-signature", &good)],
        push,
    )
    .await;
    assert_eq!(pushed.status, StatusCode::ACCEPTED, "{}", pushed.body);
    let mut live = String::new();
    for _ in 0..100 {
        live = server
            .get(&mut Browser::default(), "blog.lan", "/")
            .await
            .body;
        if live.contains("from git") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(live.contains("from git"), "{live}");
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/pages/subdomains/website?id={blog}"),
        )
        .await;
    assert!(page.body.contains("published version 2"), "{}", page.body);
    let log = server.get(&mut admin, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("Git: sam/blog"), "{}", log.body);

    // Publish now with nothing new: no new version (rollbacks stay); Stop
    // removes it.
    server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/git/publish",
            &format!("id={blog}"),
        )
        .await;
    let mut page = String::new();
    for _ in 0..100 {
        page = server
            .get(
                &mut admin,
                BOTTLESHIP,
                &format!("/admin/pages/subdomains/website?id={blog}"),
            )
            .await
            .body;
        if page.contains("nothing new since the last publish") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        page.contains("nothing new since the last publish"),
        "{page}"
    );
    server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/git/remove",
            &format!("id={blog}"),
        )
        .await;
    let gone = hook(
        &server,
        &blog,
        &[("x-forgejo-event", "push"), ("x-forgejo-signature", &good)],
        push,
    )
    .await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_programs_token_is_made_with_only_offered_powers() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let url = encoded("http://tablet.lan:8080/hook");
    // Nothing ticked, or only a power that isn't offered: refused.
    for grants in [
        "",
        "&grant=act_on_app%3A1",
        "&grant=manage_app_accounts%3A1",
    ] {
        let refused = server
            .post(
                &mut admin,
                "/admin/tokens",
                &format!("kind=program&program_name=Tablet&program_days={grants}&events_url={url}"),
            )
            .await;
        assert!(
            refused.body.contains("Tick at least one"),
            "{grants}: {}",
            refused.body
        );
    }
    // Hearing events needs an address.
    let no_address = server
        .post(&mut admin, "/admin/tokens", "kind=program&program_name=Tablet&program_days=&grant=hear_events%3Aapp_down&events_url=")
        .await;
    assert!(
        no_address.body.contains("address the program listens on"),
        "{}",
        no_address.body
    );
    let made = server
        .post(&mut admin, "/admin/tokens", &format!("kind=program&program_name=Tablet&program_days=&grant=hear_events%3Aapp_down&events_url={url}"))
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert!(made.body.contains("bst_"), "{}", made.body);
    assert!(made.body.contains("signs its events"), "{}", made.body);
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/tokens").await;
    assert!(
        list.body.contains("A program") && list.body.contains("tablet.lan:8080"),
        "{}",
        list.body
    );
    let me = server
        .send(
            &mut Browser::default(),
            Method::GET,
            BOTTLESHIP,
            "/api/v1/me",
            &[("authorization", &format!("Bearer {}", token_in(&made.body)))],
            Vec::new(),
        )
        .await;
    assert!(
        me.body.contains("\"hear_events\"") && me.body.contains("app_down"),
        "{}",
        me.body
    );
}

// ----- onboarding and app access (step 37) ----------------------------------

/// A pretend Jellyfin: makes and removes users, keeping each request line
/// and body. `refuse` makes it answer 500 to everything.
struct PretendJellyfin {
    address: String,
    seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    refuse: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

async fn pretend_jellyfin() -> PretendJellyfin {
    use std::sync::atomic::Ordering;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let refuse = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (kept, refusing) = (seen.clone(), refuse.clone());
    tokio::spawn(async move {
        let mut made = 0;
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0; 8192];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            let text = String::from_utf8_lossy(&buffer[..n]).to_string();
            kept.lock().unwrap().push(text.clone());
            let signed = text.contains("MediaBrowser Token=\"jellyfin-key-123\"");
            let answer = if refusing.load(Ordering::SeqCst) || !signed {
                "HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
            } else if text.starts_with("POST /Users/New ") {
                made += 1;
                let body = format!(r#"{{"Id":"user{made}","Name":"x"}}"#);
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else if text.starts_with("GET /Users/user") {
                // What an invite's choices (downloads, live TV...) read first.
                let body = r#"{"Id":"user1","Policy":{"EnableContentDownloading":false}}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else if text.starts_with("DELETE /Users/")
                || (text.starts_with("POST /Users/")
                    && (text.contains("/Password ") || text.contains("/Policy ")))
            {
                "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_string()
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string()
            };
            let _ = tcp.write_all(answer.as_bytes()).await;
        }
    });
    PretendJellyfin {
        address: format!("http://127.0.0.1:{port}"),
        seen,
        refuse,
    }
}

impl PretendJellyfin {
    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

async fn account_number(server: &Server, name: &str) -> i64 {
    let name = name.to_string();
    server
        .db
        .read(move |db| {
            db.query_row(
                "SELECT id FROM accounts WHERE username = ?1",
                [&name],
                |r| r.get(0),
            )
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn an_invite_makes_app_accounts_and_deleting_removes_them() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let jellyfin = pretend_jellyfin().await;
    let added = server
        .post(
            &mut admin,
            "/admin/connections",
            &format!(
                "name=Jellyfin&kind=jellyfin&address={}&secret=jellyfin-key-123",
                encoded(&jellyfin.address)
            ),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE app_connections SET public_address = 'https://jellyfin.example.test'",
                [],
            )
        })
        .await
        .unwrap();

    let form = server.get(&mut admin, BOTTLESHIP, "/admin/invites").await;
    assert!(
        form.body.contains("Boarding Pass: also make accounts in"),
        "{}",
        form.body
    );
    let made = server
        .post(&mut admin, "/admin/invites", "days=7&uses=1&app=1")
        .await;
    let at = made.body.find("/join?code=").unwrap();
    let code: String = made.body[at + 11..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();

    // The page says which app, where, and what it is sent.
    let mut robin = Browser::default();
    let page = server
        .get(&mut robin, BOTTLESHIP, &format!("/join?code={code}"))
        .await;
    assert!(
        page.body
            .contains("Your Boarding Pass also makes you an account in"),
        "{}",
        page.body
    );
    // The page shows the app's public address (the one people use), never
    // the address Bottleship itself reaches the app at.
    assert!(!page.body.contains(&jellyfin.address), "{}", page.body);
    assert!(
        page.body.contains("https://jellyfin.example.test"),
        "{}",
        page.body
    );
    let joined = server
        .post(
            &mut robin,
            "/join",
            &format!(
                "code={code}&app=1&username=Robin&password={0}&password_again={0}",
                encoded("Robin's long password 7")
            ),
        )
        .await;
    assert_eq!(joined.location(), "/", "{}", joined.body);
    let made_call = jellyfin
        .seen()
        .into_iter()
        .find(|seen| seen.starts_with("POST /Users/New "))
        .unwrap();
    // The app gets a new password, never the Bottleship one, and the name in lower case (step 45d).
    assert!(made_call.contains(r#""Name":"robin""#), "{made_call}");
    // What the invite chose (the defaults here) was written before the account was kept.
    assert!(
        jellyfin
            .seen()
            .iter()
            .any(|seen| seen.starts_with("POST /Users/user1/Policy ")),
        "{:?}",
        jellyfin.seen()
    );
    assert!(
        !made_call.contains("Robin's long password 7"),
        "{made_call}"
    );
    let account = server.get(&mut robin, BOTTLESHIP, "/account").await;
    assert!(
        account.body.contains("Bottleship made you accounts"),
        "{}",
        account.body
    );
    assert!(
        account.body.contains("Your account is ready in"),
        "{}",
        account.body
    );
    let marker = "name=\"request\" value=\"";
    let request_at = account.body.find(marker).unwrap() + marker.len();
    let request: String = account.body[request_at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let shown = server
        .post(
            &mut robin,
            "/account/apps/password",
            &format!("request={request}"),
        )
        .await;
    let at = shown.body.find("<code class=\"key\">").unwrap() + "<code class=\"key\">".len();
    assert!(made_call.contains(&shown.body[at..at + 20]), "{made_call}");

    // Deleting Robin removes the Jellyfin account too.
    let robin_id = account_number(&server, "Robin").await;
    let deleted = server
        .post(
            &mut admin,
            "/admin/users/delete",
            &format!("id={robin_id}&confirm_it_is_you={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(deleted.status, StatusCode::SEE_OTHER, "{}", deleted.body);
    assert!(
        jellyfin
            .seen()
            .iter()
            .any(|seen| seen.starts_with("DELETE /Users/user1 ")),
        "{:?}",
        jellyfin.seen()
    );
}

/// Robin joins with an invite, and has an account in the pretend app (set
/// down as joining with an app makes it: user1, signed in as robin).
async fn robin_with_a_jellyfin_account(
    server: &Server,
    admin: &mut Browser,
    jellyfin: &PretendJellyfin,
) -> Browser {
    server
        .post(
            admin,
            "/admin/connections",
            &format!(
                "name=Jellyfin&kind=jellyfin&address={}&secret=jellyfin-key-123",
                encoded(&jellyfin.address)
            ),
        )
        .await;
    let made = server.post(admin, "/admin/invites", "days=7").await;
    let at = made.body.find("/join?code=").unwrap();
    let code: String = made.body[at + 11..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let mut robin = Browser::default();
    let joined = server
        .post(
            &mut robin,
            "/join",
            &format!(
                "code={code}&username=Robin&password={0}&password_again={0}",
                encoded("Robin's long password 7")
            ),
        )
        .await;
    assert_eq!(joined.status, StatusCode::SEE_OTHER, "{}", joined.body);
    let robin_id = account_number(server, "Robin").await;
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_accounts (account_id, username, connection_id, app_id, made_at, app_login)
                 VALUES (?1, 'Robin', 1, 'user1', 1, 'robin')",
                [robin_id],
            )
        })
        .await
        .unwrap();
    robin
}

#[tokio::test]
async fn users_show_their_invite_and_apps_and_one_app_account_can_be_changed_alone() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let jellyfin = pretend_jellyfin().await;
    let mut robin = robin_with_a_jellyfin_account(&server, &mut admin, &jellyfin).await;
    let robin_id = account_number(&server, "Robin").await;

    // The Users page: Robin's invite (maker and day, linking to the Ended
    // list) and the app chip; Sam was not invited and has neither.
    let users = server.get(&mut admin, BOTTLESHIP, "/admin/users").await;
    assert_eq!(
        users.body.matches("Invite of ").count(),
        1,
        "{}",
        users.body
    );
    assert!(users.body.contains(", by Sam"), "{}", users.body);
    assert!(
        users.body.contains("/admin/invites?part=ended&amp;q=Robin"),
        "{}",
        users.body
    );
    assert!(
        users
            .body
            .contains("<span class=\"users-chip\">Jellyfin</span>"),
        "{}",
        users.body
    );

    // The access page lists the app account with its two actions.
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/users/time?id={robin_id}"),
        )
        .await;
    assert!(page.body.contains("Accounts in apps"), "{}", page.body);
    assert!(page.body.contains("New password"), "{}", page.body);
    assert!(page.body.contains("Remove from Jellyfin"), "{}", page.body);

    // A member cannot do it, and nothing is sent to the app.
    let before = jellyfin.seen().len();
    let denied = server
        .post(
            &mut robin,
            "/admin/users/apps",
            &format!("id={robin_id}&app=1&do=remove"),
        )
        .await;
    assert_ne!(denied.status, StatusCode::OK);
    assert_eq!(jellyfin.seen().len(), before);

    // A new password: set in the app, shown once, here.
    let shown = server
        .post(
            &mut admin,
            "/admin/users/apps",
            &format!("id={robin_id}&app=1&do=password"),
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    let marker = "<code class=\"app-password\">";
    let at = shown.body.find(marker).unwrap() + marker.len();
    let password = &shown.body[at..at + 20];
    let sent = jellyfin
        .seen()
        .into_iter()
        .find(|seen| seen.starts_with("POST /Users/user1/Password "))
        .unwrap();
    assert!(
        sent.contains("\"NewPw\"") && sent.contains(password),
        "{sent}"
    );
    let again = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/users/time?id={robin_id}"),
        )
        .await;
    assert!(!again.body.contains(password), "never shown a second time");

    // The app refusing it leaves the old password and says so.
    jellyfin
        .refuse
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let failed = server
        .post(
            &mut admin,
            "/admin/users/apps",
            &format!("id={robin_id}&app=1&do=password"),
        )
        .await;
    assert!(
        failed.location().ends_with("notice=app_password_failed"),
        "{}",
        failed.body
    );
    jellyfin
        .refuse
        .store(false, std::sync::atomic::Ordering::SeqCst);

    // Remove asks first, then removes that one account.
    let ask = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/users/apps?id={robin_id}&app=1"),
        )
        .await;
    assert!(ask.body.contains("Remove from Jellyfin"), "{}", ask.body);
    let removed = server
        .post(
            &mut admin,
            "/admin/users/apps",
            &format!("id={robin_id}&app=1&do=remove"),
        )
        .await;
    assert!(
        removed.location().ends_with("notice=app_removed"),
        "{}",
        removed.body
    );
    assert!(
        jellyfin
            .seen()
            .iter()
            .any(|seen| seen.starts_with("DELETE /Users/user1 "))
    );
    let users = server.get(&mut admin, BOTTLESHIP, "/admin/users").await;
    assert!(!users.body.contains("users-chip"), "{}", users.body);
    // Robin is still a member with an invite line; only the app account went.
    assert!(users.body.contains("Invite of "));
    // An account that is gone is said to be gone, with nothing sent.
    let sent_before = jellyfin.seen().len();
    let gone = server
        .post(
            &mut admin,
            "/admin/users/apps",
            &format!("id={robin_id}&app=1&do=remove"),
        )
        .await;
    assert!(
        gone.location().ends_with("notice=app_gone"),
        "{}",
        gone.body
    );
    assert_eq!(jellyfin.seen().len(), sent_before);
}

#[tokio::test]
async fn a_member_asks_an_admin_agrees_and_failures_can_be_retried() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let jellyfin = pretend_jellyfin().await;
    server
        .post(
            &mut admin,
            "/admin/connections",
            &format!(
                "name=Jellyfin&kind=jellyfin&address={}&secret=jellyfin-key-123",
                encoded(&jellyfin.address)
            ),
        )
        .await;
    let made = server
        .post(&mut admin, "/admin/invites", "days=7&uses=1")
        .await;
    let at = made.body.find("/join?code=").unwrap();
    let code: String = made.body[at + 11..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let mut kim = Browser::default();
    server
        .post(
            &mut kim,
            "/join",
            &format!(
                "code={code}&username=Kim&password={0}&password_again={0}",
                encoded("Kim's long password 77")
            ),
        )
        .await;
    // Adding the app may have been tested, but no account was made for Kim.
    assert!(
        !jellyfin
            .seen()
            .iter()
            .any(|seen| seen.starts_with("POST /Users/New ")),
        "{:?}",
        jellyfin.seen()
    );

    // Kim asks; the admin agrees; Kim sees the password once.
    let page = server.get(&mut kim, BOTTLESHIP, "/account").await;
    assert!(
        page.body
            .contains("With your Boarding Pass you can ask for an account in"),
        "{}",
        page.body
    );
    server
        .post(&mut kim, "/account/apps/ask", "connection=1")
        .await;
    let again = server.get(&mut kim, BOTTLESHIP, "/account").await;
    assert!(
        again.body.contains("waiting for an admin"),
        "{}",
        again.body
    );
    let requests = server
        .get(&mut admin, BOTTLESHIP, "/admin/app-access")
        .await;
    assert!(requests.body.contains("asks for"), "{}", requests.body);
    let decided = server
        .post(&mut admin, "/admin/app-access/decide", "request=1&do=make")
        .await;
    assert_eq!(
        decided.location(),
        "/admin/app-access?notice=made",
        "{}",
        decided.body
    );
    let shown = server
        .post(&mut kim, "/account/apps/password", "request=1")
        .await;
    assert!(
        shown.body.contains("shown only this once"),
        "{}",
        shown.body
    );
    let made_call = jellyfin
        .seen()
        .into_iter()
        .find(|seen| seen.starts_with("POST /Users/New "))
        .unwrap();
    let password_at =
        shown.body.find("<code class=\"key\">").unwrap() + "<code class=\"key\">".len();
    let password = &shown.body[password_at..password_at + 20];
    assert!(made_call.contains(password), "{made_call}");
    let twice = server
        .post(&mut kim, "/account/apps/password", "request=1")
        .await;
    assert!(!twice.body.contains(password));

    // The app is down when Kim is deleted: listed, then removed on retry.
    jellyfin
        .refuse
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let kim_id = account_number(&server, "Kim").await;
    let deleted = server
        .post(
            &mut admin,
            "/admin/users/delete",
            &format!("id={kim_id}&confirm_it_is_you={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(
        deleted.location(),
        "/admin/app-access?notice=remove_failed",
        "{}",
        deleted.body
    );
    let listed = server
        .get(&mut admin, BOTTLESHIP, "/admin/app-access")
        .await;
    assert!(
        listed.body.contains("couldn't be removed"),
        "{}",
        listed.body
    );
    jellyfin
        .refuse
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let retried = server
        .post(&mut admin, "/admin/app-access/retry", "account=1")
        .await;
    assert_eq!(
        retried.location(),
        "/admin/app-access?notice=removed",
        "{}",
        retried.body
    );
}

// ----- uptime and the status page (step 40) -----------------------------------

#[tokio::test]
async fn apps_are_checked_go_down_after_two_misses_and_show_on_the_status_page() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // A pretend app that can be made to fail.
    let failing = std::sync::Arc::new(AtomicBool::new(false));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let fails = failing.clone();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0; 2048];
            let _ = tcp.read(&mut buffer).await;
            let answer: &[u8] = if fails.load(Ordering::SeqCst) {
                b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
            };
            let _ = tcp.write_all(answer).await;
        }
    });
    let address = format!("http://127.0.0.1:{port}");
    server
        .post(
            &mut admin,
            "/admin/connections",
            &format!("name=Sonarr&kind=other&address={}", encoded(&address)),
        )
        .await;
    let round = |at: i64| bottleship::uptime::check_all(&server.db, false, at);
    let events = |kind: &'static str| {
        let db = server.db.clone();
        async move {
            db.read(move |db| {
                db.query_row(
                    "SELECT COUNT(*) FROM event_outbox WHERE kind = ?1 AND subject = 'Sonarr'",
                    [kind],
                    |row| row.get::<_, i64>(0),
                )
            })
            .await
            .unwrap()
        }
    };
    let now = bottleship::web::now();
    round(now).await;
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(
        page.body.contains("Sonarr") && page.body.contains(&address),
        "{}",
        page.body
    );
    assert!(page.body.contains(">Up<"), "{}", page.body);
    // The monitor (2026-11-25): its own page, not a settings one, with
    // evidence the checks ran, and a button for a round now.
    let monitor = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert_eq!(monitor.status, StatusCode::OK);
    assert!(monitor.body.contains("Sonarr"), "{}", monitor.body);
    assert!(
        monitor.body.contains("Last round of checks:"),
        "{}",
        monitor.body
    );
    assert!(monitor.body.contains("Check everything now"));
    assert!(!monitor.body.contains("settings-layout"), "not in Settings");
    // Uptime Kuma parity U1: the heartbeat bar, the response line, search,
    // filters and a detail page with the ups and downs.
    // The pulse (2026-12-11): one line for everything and one per check,
    // each with its words for screen readers.
    assert_eq!(
        monitor.body.matches("<svg class=\"pulse-line\"").count()
            + monitor.body.matches("<ol class=\"beats-strip\"").count(),
        2,
        "{}",
        monitor.body
    );
    assert!(monitor.body.contains("1 of the last 1 checks answered"));
    assert!(monitor.body.contains("Everything is up"));
    assert!(monitor.body.contains("name=\"q\""));
    let found = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor?q=sonarr")
        .await;
    assert!(found.body.contains("Sonarr"));
    let none = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor?q=nothing-like-it")
        .await;
    assert!(none.body.contains("No monitor matches that."));
    let down = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor?show=down")
        .await;
    assert_eq!(
        down.body.matches("<svg class=\"pulse-line\"").count()
            + down.body.matches("<ol class=\"beats-strip\"").count(),
        1,
        "only the line for everything: Sonarr is up"
    );
    let detail = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!(
                "/admin/monitor/item?address={}",
                bottleship::web::form::percent_encode(&address)
            ),
        )
        .await;
    assert_eq!(detail.status, StatusCode::OK);
    assert!(
        detail.body.contains("Up and down, last week"),
        "{}",
        detail.body
    );
    assert!(!detail.body.contains("settings-layout"));
    // The list stays beside it, with this check marked as the open one.
    assert!(detail.body.contains("monitor-side"), "{}", detail.body);
    assert!(
        detail.body.contains("aria-current=\"page\" href")
            || detail.body.contains("href=\"/admin/monitor?address=")
    );
    assert!(detail.body.contains("Checked "), "{}", detail.body);
    // The response chart (the shared chart card since Status 0.0.5; it
    // draws its lines once there are two readings).
    assert!(
        detail.body.contains("class=\"chart-card\""),
        "{}",
        detail.body
    );
    // The same results as bars, each with its time and answer in words.
    assert!(detail.body.contains("Last 1 checks"), "{}", detail.body);
    assert!(detail.body.contains("1 passed · 0 missed"));
    assert!(detail.body.contains("class=\"beat-up\""), "{}", detail.body);
    assert!(detail.body.contains("Missed checks, last 24 hours:"));
    let unknown = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor/item?address=nope")
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    // Opening a check keeps the search and the filter.
    let kept = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor?q=sonarr&show=up")
        .await;
    assert!(
        kept.body.contains("&amp;show=up&amp;q=sonarr"),
        "{}",
        kept.body
    );
    assert!(page.body.contains("settings-layout"), "Settings, Uptime is");
    let mut member = server.member(&mut admin, "kim", None).await;
    let refused = server.get(&mut member, BOTTLESHIP, "/admin/monitor").await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("Sonarr"));
    // One miss: still up. Two: down, and the event.
    failing.store(true, Ordering::SeqCst);
    round(now + 60).await;
    assert_eq!(events("app_down").await, 0);
    // U2: missed once, tried again before it counts as down: pending.
    let pending = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(pending.body.contains("status-pending"), "{}", pending.body);
    assert!(pending.body.contains(">Pending<"));
    round(now + 120).await;
    assert_eq!(events("app_down").await, 1);
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(page.body.contains(">Down<"), "{}", page.body);
    failing.store(false, Ordering::SeqCst);
    round(now + 180).await;
    assert_eq!(events("app_up").await, 1);
    // "Check everything now" starts a round in the background (after the
    // rounds above, so it can't change what they found), one at a time.
    let checked = server.post(&mut admin, "/admin/monitor/check", "").await;
    assert_eq!(checked.location(), "/admin/monitor?notice=checking");
    let again = server.post(&mut admin, "/admin/monitor/check", "").await;
    assert_eq!(
        again.location(),
        "/admin/monitor?notice=wait",
        "one round at a time"
    );
    for _ in 0..200 {
        if !bottleship::web::pages::monitor::round_running() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!bottleship::web::pages::monitor::round_running());

    // The status page: off (not found), then for everyone, never addresses.
    let mut visitor = Browser::default();
    let off = server.get(&mut visitor, BOTTLESHIP, "/status").await;
    assert_eq!(off.status, StatusCode::NOT_FOUND);
    server
        .post(
            &mut admin,
            "/admin/uptime/save",
            &format!("address={}&name=Shows&on_status=1", encoded(&address)),
        )
        .await;
    server
        .post(
            &mut admin,
            "/admin/uptime/status",
            "show=everyone&message=Moving+disks+tonight.",
        )
        .await;
    let shown = server.get(&mut visitor, BOTTLESHIP, "/status").await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert!(
        shown.body.contains("Shows") && shown.body.contains("Moving disks tonight."),
        "{}",
        shown.body
    );
    assert!(!shown.body.contains("127.0.0.1"), "{}", shown.body);
    // The week's stretches of being down are listed, by name, never by address.
    assert!(
        shown.body.contains("Previous incidents")
            && (shown.body.contains("Shows: down for") || shown.body.contains("Shows: still down")),
        "{}",
        shown.body
    );
    // Signed-in only: a visitor is sent to sign in.
    server
        .post(
            &mut admin,
            "/admin/uptime/status",
            "show=signed_in&message=",
        )
        .await;
    let members = server
        .get(&mut Browser::default(), BOTTLESHIP, "/status")
        .await;
    assert_eq!(members.status, StatusCode::SEE_OTHER);
    let admin_sees = server.get(&mut admin, BOTTLESHIP, "/status").await;
    assert!(admin_sees.body.contains("Shows"), "{}", admin_sees.body);
}

// ----- import from Homepage (step 42) ---------------------------------------

fn ticket_in(body: &str) -> String {
    let marker = "name=\"ticket\" value=\"";
    let at = body.find(marker).unwrap() + marker.len();
    body[at..at + 32].to_string()
}

// Uptime Kuma parity U3 (#336): which places hear a monitor, and when it is
// told again.
#[tokio::test]
async fn a_monitors_alert_places_are_chosen_on_its_page_by_admins_with_two_factor() {
    let server = Server::new().await;
    let address = "http://app.lan:8080";
    let (place_one, place_two) = server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO monitors (address, name, seen_at) VALUES (?1, 'Sonarr', 1)",
                [address],
            )?;
            let email = |to: &str| bottleship::alerts::Destination::Email { to: to.into() };
            let kinds = [bottleship::events::EventKind::AppDown];
            Ok((
                bottleship::alerts::add(db, &email("one@example.com"), &kinds, 1)?,
                bottleship::alerts::add(db, &email("two@example.com"), &kinds, 1)?,
            ))
        })
        .await
        .unwrap();
    let chosen = || {
        let db = server.db.clone();
        async move {
            db.read(move |db| bottleship::alerts::monitors::chosen_places(db, address))
                .await
                .unwrap()
        }
    };
    let form = |who: &str, places: &[i64]| {
        let mut text = format!("address={}&who={who}", encoded(address));
        for place in places {
            text.push_str(&format!("&place={place}"));
        }
        text
    };
    // An admin without two-factor is refused.
    let mut plain = server.signed_in("Sam", PASSWORD).await;
    let refused = server
        .post(
            &mut plain,
            "/admin/monitor/alerts",
            &form("chosen", &[place_one]),
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
    assert!(chosen().await.is_empty());

    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // Members are refused.
    let mut member = server.member(&mut admin, "kim", None).await;
    let refused = server
        .post(
            &mut member,
            "/admin/monitor/alerts",
            &form("chosen", &[place_one]),
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
    assert!(chosen().await.is_empty());
    // Not from another site.
    let cross = server
        .send(
            &mut admin,
            Method::POST,
            BOTTLESHIP,
            "/admin/monitor/alerts",
            &[("sec-fetch-site", "cross-site")],
            form("chosen", &[place_one]).into_bytes(),
        )
        .await;
    assert_eq!(cross.status, StatusCode::FORBIDDEN);
    assert!(chosen().await.is_empty());

    // The fieldset: the default first, then one box per place.
    let page = format!("/admin/monitor/item?address={}", encoded(address));
    let shown = server.get(&mut admin, BOTTLESHIP, &page).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert!(shown.body.contains("Who is told"), "{}", shown.body);
    assert!(shown.body.contains("Every place that takes app alerts"));
    assert!(shown.body.contains("one@example.com") && shown.body.contains("two@example.com"));
    assert!(shown.body.contains("Settings, Alerts"));

    // A place that no longer exists is refused with a notice, and nothing
    // changes; one that isn't a number is a bad request.
    let gone = server
        .post(
            &mut admin,
            "/admin/monitor/alerts",
            &form("chosen", &[place_one, 9999]),
        )
        .await;
    assert_eq!(gone.status, StatusCode::SEE_OTHER, "{}", gone.body);
    assert!(gone.location().ends_with("&notice=alerts-refused"));
    let refused_page = server.get(&mut admin, BOTTLESHIP, gone.location()).await;
    assert!(refused_page.body.contains("doesn't exist any more"));
    let words = server
        .post(
            &mut admin,
            "/admin/monitor/alerts",
            &format!("address={}&who=chosen&place=abc", encoded(address)),
        )
        .await;
    assert_eq!(words.status, StatusCode::BAD_REQUEST);
    assert!(chosen().await.is_empty());
    // "Only the places I tick" with none ticked is refused, not saved as
    // "every place".
    let none = server
        .post(&mut admin, "/admin/monitor/alerts", &form("chosen", &[]))
        .await;
    assert!(
        none.location().ends_with("&notice=alerts-none"),
        "{}",
        none.location()
    );
    let none_page = server.get(&mut admin, BOTTLESHIP, none.location()).await;
    assert!(none_page.body.contains("tick at least one place"));

    // Choosing, then the default, which clears the rows.
    let saved = server
        .post(
            &mut admin,
            "/admin/monitor/alerts",
            &form("chosen", &[place_two]),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    assert!(saved.location().ends_with("&notice=alerts-saved"));
    assert_eq!(chosen().await, [place_two]);
    let shown = server.get(&mut admin, BOTTLESHIP, &page).await;
    assert!(shown.body.contains("checked"), "{}", shown.body);
    // Deleting every chosen place leaves nobody told, and the page says so.
    server
        .db
        .call(move |db| bottleship::alerts::remove(db, place_two))
        .await
        .unwrap();
    let nobody = server.get(&mut admin, BOTTLESHIP, &page).await;
    assert!(nobody.body.contains("Nobody is told"), "{}", nobody.body);
    server
        .post(
            &mut admin,
            "/admin/monitor/alerts",
            &form("all", &[place_two]),
        )
        .await;
    assert!(chosen().await.is_empty());

    // The timing form's "tell again" number: 0 and 1000 saved, the rest refused.
    let timing = |resend: &str| {
        format!(
            "address={}&name=Sonarr&resend_every={resend}",
            encoded(address)
        )
    };
    for bad in ["1001", "-1", "often"] {
        let answer = server
            .post(&mut admin, "/admin/uptime/save", &timing(bad))
            .await;
        // Refused: back to that check's own page, saying why.
        assert_eq!(
            answer.location(),
            format!(
                "/admin/uptime/check?address={}&notice=timing-refused",
                encoded(address).replace("%2F", "/")
            ),
            "{bad}"
        );
    }
    for good in ["1000", "", "0"] {
        let answer = server
            .post(&mut admin, "/admin/uptime/save", &timing(good))
            .await;
        assert_eq!(answer.location(), "/admin/uptime?notice=saved", "{good}");
    }
    server
        .post(&mut admin, "/admin/uptime/save", &timing("7"))
        .await;
    // The list stays short; the timing is on the check's own page.
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(
        !list.body.contains("name=\"resend_every\""),
        "{}",
        list.body
    );
    let seen = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/uptime/check?address={}", encoded(address)),
        )
        .await;
    assert!(seen.body.contains("value=\"7\""), "{}", seen.body);
}

#[tokio::test]
async fn homepage_apps_are_reviewed_then_added_under_their_groups() {
    // The icon library is a pretend one with Jellyfin in it: no network in a test.
    let index = br#"[{"Name":"Jellyfin","Reference":"jellyfin","WebP":"Yes"}]"#.to_vec();
    let server = Server::with_fetch(std::sync::Arc::new(move |path: &str| {
        if path.ends_with("/index.json") {
            Some(index.clone())
        } else if path.ends_with("/webp/jellyfin.webp") {
            Some(b"RIFF\x10\0\0\0WEBPVP8 \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec())
        } else {
            None
        }
    }))
    .await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let services = b"- Media:\n    - Jellyfin:\n        href: http://jellyfin.lan:8096\n        icon: jellyfin.png\n        description: Films and shows\n    - Plex:\n        href: http://plex.lan:32400\n- Tools:\n    - Wiki:\n        href: http://wiki.lan\n    - Notes:\n        description: no link\n";
    let read = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "services.yaml", services)],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    for words in [
        "Jellyfin",
        // The file's icon name is matched in the library and shown as its picture.
        "/icon/selfhst/jellyfin",
        "Plex",
        "Wiki",
        "Skipped: no web address",
    ] {
        assert!(read.body.contains(words), "{words}: {}", read.body);
    }
    let tiles = || async {
        server
            .db
            .read(|db| db.query_row("SELECT COUNT(*) FROM tiles", [], |row| row.get::<_, i64>(0)))
            .await
            .unwrap()
    };
    assert_eq!(tiles().await, 0, "nothing is saved before confirming");
    assert_eq!(ticks(&read.body), "add=0&add=1&add=2", "all ticked");
    // Leave Plex (row 1) out.
    let ticket = ticket_in(&read.body);
    let done = server
        .post(
            &mut admin,
            "/admin/dashboards/import/confirm",
            &format!("ticket={ticket}&add=0&add=2&dashboard=new"),
        )
        .await;
    // No icon was ticked, so none is looked for afterwards either (0.0.7).
    server.give_icons().await;
    assert_eq!(
        number(
            &server,
            "SELECT COUNT(*) FROM board_apps WHERE icon IS NOT NULL"
        )
        .await,
        0
    );
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    for words in [
        "Added 2 apps to From Homepage.",
        "<strong>Plex</strong>: You left it out",
        "<strong>Notes</strong>: Skipped: no web address",
    ] {
        assert!(done.body.contains(words), "{words}: {}", done.body);
    }
    let titles: Vec<(String, String)> = server
        .db
        .read(|db| {
            db.prepare("SELECT kind, title FROM tiles ORDER BY position, id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
        .unwrap();
    let titles: Vec<(&str, &str)> = titles
        .iter()
        .map(|(k, t)| (k.as_str(), t.as_str()))
        .collect();
    assert_eq!(
        titles,
        [
            ("heading", "Media"),
            ("app", "Jellyfin"),
            ("heading", "Tools"),
            ("app", "Wiki")
        ]
    );
    // Its one-line description came across with the app (#528).
    let described: Vec<(String, String)> = server
        .db
        .read(|db| {
            db.prepare("SELECT name, description FROM board_apps ORDER BY id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
        .unwrap();
    assert!(
        described.contains(&("Jellyfin".to_string(), "Films and shows".to_string())),
        "{described:?}"
    );
    // The ticket works once.
    let again = server
        .post(
            &mut admin,
            "/admin/dashboards/import/confirm",
            &format!("ticket={ticket}&dashboard=new"),
        )
        .await;
    assert_eq!(again.location(), "/admin/import?notice=expired");
    assert_eq!(tiles().await, 4);
    // Not a services file: said so.
    let wrong = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "x.yaml", b"just: a map")],
        )
        .await;
    assert!(
        wrong
            .body
            .contains("doesn't look like a file from Homepage, Homarr or Organizr"),
        "{}",
        wrong.body
    );
}

#[tokio::test]
async fn a_big_homepage_file_imports_whole() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut services = String::from("- Everything:\n");
    for n in 0..40 {
        services.push_str(&format!(
            "    - App {n}:\n        href: http://app{n}.lan\n"
        ));
    }
    let read = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "services.yaml", services.as_bytes())],
        )
        .await;
    let done = server
        .post(
            &mut admin,
            "/admin/dashboards/import/confirm",
            &format!(
                "ticket={}&{}&dashboard=new",
                ticket_in(&read.body),
                ticks(&read.body)
            ),
        )
        .await;
    assert!(
        done.body.contains("Added 40 apps to From Homepage."),
        "{}",
        done.body
    );
    assert_eq!(tile_titles(&server).await.len(), 41, "and their heading");
}

/// The boxes of an import's list ticked as it is shown, as a browser sends
/// them.
fn ticks(page: &str) -> String {
    page.split("name=\"add\" value=\"")
        .skip(1)
        .filter_map(|rest| {
            let (value, rest) = rest.split_once('"')?;
            let tag = rest.split('>').next()?;
            tag.contains(" checked").then(|| format!("add={value}"))
        })
        .collect::<Vec<_>>()
        .join("&")
}

// ----- import from Homarr and Organizr (step 45f) ---------------------------

async fn tile_titles(server: &Server) -> Vec<(String, String)> {
    server
        .db
        .read(|db| {
            db.prepare("SELECT kind, title FROM tiles ORDER BY position, id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn organizr_tabs_are_reviewed_then_added_under_their_categories() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let tabs = include_bytes!("data/organizr-tabs.json");
    let read = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "tabs.json", tabs)],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    for words in [
        "Tabs found in Organizr",
        "From Organizr",
        "Jellyfin",
        "https://jellyfin.example.com",
        "Network",
        "Skipped: no web address",
        "Who sees it",
        "Admins only",
    ] {
        assert!(read.body.contains(words), "{words}: {}", read.body);
    }
    assert!(
        !read.body.contains("api/v2/page/settings"),
        "Organizr's own pages"
    );
    assert!(tile_titles(&server).await.is_empty(), "nothing saved yet");
    // Leave Sonarr (row 1) out; Radarr and Router have no web address.
    let done = server
        .post(
            &mut admin,
            "/admin/dashboards/import/confirm",
            &format!("ticket={}&add=0&add=3&dashboard=new", ticket_in(&read.body)),
        )
        .await;
    assert!(
        done.body.contains("Added 2 apps to From Organizr."),
        "{}",
        done.body
    );
    let titles = tile_titles(&server).await;
    let titles: Vec<(&str, &str)> = titles
        .iter()
        .map(|(k, t)| (k.as_str(), t.as_str()))
        .collect();
    assert_eq!(
        titles,
        [
            ("heading", "Media"),
            ("app", "Jellyfin"),
            ("heading", "Network"),
            ("app", "Pi-hole")
        ]
    );
    let name: String = server
        .db
        .read(|db| db.query_row("SELECT name FROM dashboards", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(name, "From Organizr");
    // The tabs were for Co-Admins and above in Organizr: still admins only.
    let access: Vec<String> = server
        .db
        .read(|db| {
            db.prepare("SELECT visibility FROM tiles WHERE kind = 'app' ORDER BY id")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(access, ["admins", "admins"]);
}

async fn menu_links(server: &Server) -> Vec<(String, String, String)> {
    server
        .db
        .read(|db| {
            db.prepare(
                "SELECT label, url, visibility FROM sidebar_items
                 WHERE kind = 'link' ORDER BY position, id",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect()
        })
        .await
        .unwrap()
}

/// An import that needs two-factor says so before a file is chosen, not
/// after it has gone up (0.0.7).
#[tokio::test]
async fn imports_say_they_need_two_factor_before_a_file_is_chosen() {
    const SAID: &str = "This import needs a sign-in with two-factor.";
    let server = Server::new().await;
    let pages = ["/admin/import", "/admin/uptime/import"];

    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for path in pages {
        let page = server.get(&mut admin, BOTTLESHIP, path).await;
        let said = page.body.find(SAID).expect(path);
        let file = page.body.find("type=\"file\"").expect(path);
        assert!(said < file, "{path}: {}", page.body);
    }

    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    for path in pages {
        let page = server.get(&mut admin, BOTTLESHIP, path).await;
        assert!(!page.body.contains(SAID), "{path}: {}", page.body);
    }
}

// #481 (2026-12-06): Organizr has no dashboard, so there is
// an Import entry under Server.
#[tokio::test]
async fn import_is_under_server_with_the_apps_upload() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let settings = server.get(&mut admin, BOTTLESHIP, "/admin").await;
    assert!(
        settings.body.contains("href=\"/admin/import\""),
        "{}",
        settings.body
    );
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/import").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    // Users are here too, as well as under Users (2026-12-14). Nothing is
    // connected yet, so their button leads to where that is done.
    // (Only the page itself: the settings menu beside it lists everything.)
    let main = page.body.split("<main").nth(1).unwrap_or_default();
    assert!(main.contains("href=\"/admin/logins\""), "{main}");
    for words in [
        "Apps and tabs",
        "Users from Jellyfin or Plex",
        "href=\"/admin/uptime/import\"",
        "action=\"/admin/import/stacks\"",
        "action=\"/admin/import/alerts\"",
        "action=\"/admin/import/devices\"",
        "action=\"/admin/import/homelable\"",
        "action=\"/admin/dashboards/import\"",
        "What isn't brought over",
    ] {
        assert!(page.body.contains(words), "{words}: {}", page.body);
    }
    // The old address still answers, and Dashboards still points here.
    let old = server
        .get(&mut admin, BOTTLESHIP, "/admin/dashboards/import")
        .await;
    assert_eq!(old.status, StatusCode::OK, "{}", old.body);
    let dashboards = server
        .get(&mut admin, BOTTLESHIP, "/admin/dashboards")
        .await;
    assert!(
        dashboards
            .body
            .contains("href=\"/admin/import?from=homarr\""),
        "{}",
        dashboards.body
    );
}

#[tokio::test]
async fn organizr_tabs_go_to_the_menu_by_default_with_their_access() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let tabs = include_bytes!("data/organizr-tabs.json");
    let read = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "tabs.json", tabs)],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(
        read.body
            .contains("<option value=\"menu\" selected>The menu</option>"),
        "Organizr starts on the menu: {}",
        read.body
    );
    assert!(menu_links(&server).await.is_empty(), "nothing saved yet");
    let done = server
        .post(
            &mut admin,
            "/admin/dashboards/import/confirm",
            &format!(
                "ticket={}&add=0&add=3&dashboard=menu",
                ticket_in(&read.body)
            ),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    for words in [
        "Added 2 apps to the menu.",
        "href=\"/admin/pages/menu\"",
        "<strong>Sonarr</strong>: You left it out",
    ] {
        assert!(done.body.contains(words), "{words}: {}", done.body);
    }
    let links = menu_links(&server).await;
    let links: Vec<(&str, &str)> = links
        .iter()
        .map(|(label, _, visibility)| (label.as_str(), visibility.as_str()))
        .collect();
    // In the file's order; Organizr's Co-Admin tabs stay admins only.
    assert_eq!(links, [("Jellyfin", "admins"), ("Pi-hole", "admins")]);
    assert!(tile_titles(&server).await.is_empty(), "no dashboard tiles");
    let dashboards: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM dashboards", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(dashboards, 0, "no dashboard made");
}

/// Homarr's refresh button: an admin's post goes back to the board; a
/// visitor's is not taken.
#[tokio::test]
async fn refresh_is_for_admins_and_goes_back_to_the_board() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let done = server
        .post(&mut admin, "/admin/dashboards/refresh", "board=1")
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let mut visitor = Browser::default();
    let refused = server
        .post(&mut visitor, "/admin/dashboards/refresh", "board=1")
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
}

/// Bottleship's own items (machines, containers, status checks, alerts)
/// start for admins only when added from the board editor.
#[tokio::test]
async fn a_new_machines_item_starts_for_admins_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let family = add_dashboard(&server, &mut admin, "Family").await;
    let edit_page = format!("/dashboard?id={family}&edit=1");
    let state = board_state(&server.get(&mut admin, BOTTLESHIP, &edit_page).await.body);
    let tab = state["tabs"][0]["id"].as_i64().unwrap();
    let changes = state["changes"].as_i64().unwrap();
    let added = server
        .post(
            &mut admin,
            "/admin/board/edit",
            &format!("do=item&board={family}&changes={changes}&tab={tab}&kind=machines&title=Mine"),
        )
        .await;
    assert!(
        added.location().starts_with("/admin/board/item?id="),
        "{}",
        added.location()
    );
    let seen: String = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT visibility FROM tiles WHERE kind = 'machines'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(seen, "admins");
}

#[tokio::test]
async fn homepage_apps_still_start_on_a_new_dashboard() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let services = b"- Media:\n    - Jellyfin:\n        href: http://jellyfin.lan:8096\n";
    let read = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "services.yaml", services)],
        )
        .await;
    assert!(
        read.body.contains("<option value=\"new\" selected>"),
        "{}",
        read.body
    );
    assert!(
        read.body
            .contains("<option value=\"menu\">The menu</option>")
    );
}

#[tokio::test]
async fn homarr_files_import_without_their_secrets() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // Before 1.0: a board with integration keys and passwords in it.
    let board = include_bytes!("data/homarr-0.15-default.json");
    let read = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "default.json", board)],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(read.body.contains("Apps found in Homarr"), "{}", read.body);
    assert!(read.body.contains("Pi-hole"));
    assert!(!read.body.contains("FIXTURE-SECRET"), "{}", read.body);
    assert!(tile_titles(&server).await.is_empty());
    let done = server
        .post(
            &mut admin,
            "/admin/dashboards/import/confirm",
            &format!(
                "ticket={}&{}&dashboard=new",
                ticket_in(&read.body),
                ticks(&read.body)
            ),
        )
        .await;
    assert!(
        done.body.contains("Added 8 apps to From Homarr."),
        "{}",
        done.body
    );
    let titles = tile_titles(&server).await;
    assert!(titles.iter().any(|(k, t)| k == "heading" && t == "Media"));
    assert!(
        !titles.iter().any(|(_, t)| t.is_empty()),
        "no empty headings"
    );
    // "Notes" has no category: above every heading, not under "Network".
    let at = |title: &str| titles.iter().position(|(_, t)| t == title).unwrap();
    assert!(at("Notes") < at("Media"), "{titles:?}");
    let everything: String = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT group_concat(title || address || body, ' ') FROM tiles",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert!(!everything.contains("FIXTURE-SECRET"));
    // 1.0 and later: the app list, no groups, so no headings.
    let apps = include_bytes!("data/homarr-apps.json");
    let read = server
        .upload(
            &mut admin,
            "/admin/dashboards/import",
            &[Part::File("services", "apps.json", apps)],
        )
        .await;
    assert!(read.body.contains("Apps found in Homarr"), "{}", read.body);
    let notes = |titles: &[(String, String)]| titles.iter().filter(|(k, _)| k == "heading").count();
    let before = tile_titles(&server).await;
    let done = server
        .post(
            &mut admin,
            "/admin/dashboards/import/confirm",
            &format!(
                "ticket={}&{}&dashboard=new",
                ticket_in(&read.body),
                ticks(&read.body)
            ),
        )
        .await;
    assert!(
        done.body.contains("Added 8 apps to From Homarr."),
        "{}",
        done.body
    );
    let titles = tile_titles(&server).await;
    assert_eq!(titles.len(), before.len() + 8, "eight app tiles");
    assert_eq!(notes(&titles), notes(&before), "and no headings");
}

/// Adds the admin Robin and signs them in, their own password chosen.
async fn second_admin(server: &Server, sam: &mut Browser) -> Browser {
    let token = sam
        .bottleship_cookie()
        .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
        .unwrap()
        .to_string();
    let who = match server.auth.session_for_token(&token, now()).await.unwrap() {
        Some(bottleship::auth::Session::TwoStepAdmin(admin)) => admin.as_admin(),
        other => panic!("{other:?}"),
    };
    server
        .auth
        .create_account(
            &who,
            "Robin",
            "robins own long password",
            Role::Admin,
            now(),
        )
        .await
        .unwrap();
    let mut first = server.signed_in("Robin", "robins own long password").await;
    let chosen = server
        .post(
            &mut first,
            "/account/password",
            "current_password=robins+own+long+password&new_password=my+own+password&new_password_again=my+own+password",
        )
        .await;
    assert_eq!(chosen.location(), "/account?notice=password_changed");
    server.signed_in_two_step("Robin", "my own password").await
}

// ----- imports that always finish, and say what they did (#296) --------------
//
// Addresses here are written as numbers wherever the answer matters, so no
// test depends on a name server.

/// Uploads a `services.yaml` and gives the review page.
async fn upload_services(server: &Server, admin: &mut Browser, services: &str) -> Answer {
    let read = server
        .upload(
            admin,
            "/admin/dashboards/import",
            &[Part::File("services", "services.yaml", services.as_bytes())],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    read
}

/// The words in the browser tab.
fn tab_title(body: &str) -> &str {
    let rest = body.split_once("<title>").unwrap().1;
    rest.split_once("</title>").unwrap().0
}

async fn confirm_import(server: &Server, admin: &mut Browser, form: &str) -> Answer {
    server
        .post(admin, "/admin/dashboards/import/confirm", form)
        .await
}

#[tokio::test]
async fn an_import_ends_on_a_page_saying_what_was_added_and_what_was_not() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    add_dashboard(&server, &mut admin, "Mine").await;
    let services = "- Media:\n    - Jellyfin:\n        href: http://192.168.1.5:8096\n    - Plex:\n        href: http://192.168.1.6\n    - Locked:\n        href: http://sam:pw@192.168.1.7\n";
    let read = upload_services(&server, &mut admin, services).await;
    let done = confirm_import(
        &server,
        &mut admin,
        &format!("ticket={}&add=0&dashboard=1", ticket_in(&read.body)),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(!done.moves_on(), "a page of its own, not a redirect");
    for words in [
        "Import finished",
        "Added 1 app to Mine.",
        "href=\"/dashboard?id=1\"",
        "href=\"/admin/dashboard?id=1\"",
        "Not added",
        "<strong>Plex</strong>: You left it out",
        "<strong>Locked</strong>: Skipped: a password in the link",
    ] {
        assert!(done.body.contains(words), "{words}: {}", done.body);
    }
    for words in ["Headings not added", "Added without a check", "sam:pw"] {
        assert!(!done.body.contains(words), "{words}: {}", done.body);
    }
    assert_eq!(
        tile_titles(&server).await,
        [
            ("heading".to_string(), "Media".to_string()),
            ("app".to_string(), "Jellyfin".to_string())
        ]
    );
}

#[tokio::test]
async fn a_forbidden_address_in_an_import_is_skipped_on_both_pages() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let services = "- Media:\n    - Cloud:\n        href: http://169.254.169.254/\n    - NAS:\n        href: http://192.168.1.5\n";
    let read = upload_services(&server, &mut admin, services).await;
    let refused = "Skipped: Bottleship never connects to this address";
    assert!(read.body.contains(refused), "{}", read.body);
    assert!(!read.body.contains("value=\"0\""), "no box: {}", read.body);
    assert_eq!(ticks(&read.body), "add=1");
    // Ticked by hand all the same: still not added.
    let done = confirm_import(
        &server,
        &mut admin,
        &format!("ticket={}&add=0&add=1&dashboard=new", ticket_in(&read.body)),
    )
    .await;
    assert!(
        done.body
            .contains(&format!("<strong>Cloud</strong>: {refused}")),
        "{}",
        done.body
    );
    assert!(done.body.contains("Added 1 app to"), "{}", done.body);
    let titles = tile_titles(&server).await;
    assert!(!titles.iter().any(|(_, title)| title == "Cloud"));
    assert_eq!(titles.len(), 2, "{titles:?}");
}

#[tokio::test]
async fn confirming_with_nothing_ticked_shows_the_list_again_and_keeps_the_ticket() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    add_dashboard(&server, &mut admin, "Mine").await;
    let services = "- Media:\n    - Jellyfin:\n        href: http://192.168.1.5:8096\n    - Plex:\n        href: http://192.168.1.6\n";
    let read = upload_services(&server, &mut admin, services).await;
    let ticket = ticket_in(&read.body);
    assert!(
        !tab_title(&read.body).starts_with("Error:"),
        "{}",
        tab_title(&read.body)
    );
    for (form, words, still_ticked) in [
        ("dashboard=1", "No apps are ticked", ""),
        (
            "add=1&dashboard=nonsense",
            "Choose where to add them",
            "add=1",
        ),
    ] {
        let again = confirm_import(&server, &mut admin, &format!("ticket={ticket}&{form}")).await;
        assert_eq!(again.status, StatusCode::OK, "{}", again.body);
        assert!(!again.moves_on(), "{form}");
        assert!(again.body.contains(words), "{words}: {}", again.body);
        assert!(
            tab_title(&again.body).starts_with("Error: "),
            "{form}: {}",
            tab_title(&again.body)
        );
        assert_eq!(ticket_in(&again.body), ticket, "{form}");
        assert!(again.body.contains("Jellyfin"), "{}", again.body);
        assert!(tile_titles(&server).await.is_empty(), "{form}");
        assert_eq!(ticks(&again.body), still_ticked, "{form}");
        if form.ends_with("=1") {
            assert!(
                again.body.contains("<option value=\"1\" selected>Mine"),
                "the choice is kept: {}",
                again.body
            );
        }
    }
    let done = confirm_import(
        &server,
        &mut admin,
        &format!("ticket={ticket}&add=0&add=1&dashboard=1"),
    )
    .await;
    assert!(done.body.contains("Added 2 apps to Mine."), "{}", done.body);

    // A dashboard deleted since the file was read: nothing is added.
    let read = upload_services(&server, &mut admin, services).await;
    let ticket = ticket_in(&read.body);
    let deleted = server
        .post(&mut admin, "/admin/dashboards/delete", "id=1")
        .await;
    assert_eq!(deleted.location(), "/admin/dashboards?notice=deleted");
    let form = format!("ticket={ticket}&add=0&dashboard=1");
    let gone = confirm_import(&server, &mut admin, &form).await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.body);
    assert!(
        gone.body
            .contains("That dashboard was deleted, so nothing was added."),
        "{}",
        gone.body
    );
    assert!(
        tab_title(&gone.body).starts_with("Error: "),
        "{}",
        tab_title(&gone.body)
    );
    assert!(tile_titles(&server).await.is_empty());
    let again = confirm_import(&server, &mut admin, &form).await;
    assert_eq!(again.location(), "/admin/import?notice=expired");
}

async fn tick_import(server: &Server, admin: &mut Browser, form: &str) -> Answer {
    server
        .post(admin, "/admin/dashboards/import/tick", form)
        .await
}

#[tokio::test]
async fn tick_all_and_untick_all_work_without_scripts_and_keep_the_ticket() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    add_dashboard(&server, &mut admin, "Mine").await;
    // Row 0 is never connected to, row 2 has no web address.
    let services = "- Media:\n    - Cloud:\n        href: http://169.254.169.254/\n    - Jellyfin:\n        href: http://192.168.1.5:8096\n    - Notes:\n        description: none\n    - Plex:\n        href: http://192.168.1.6\n";
    let read = upload_services(&server, &mut admin, services).await;
    let ticket = ticket_in(&read.body);
    assert_eq!(ticks(&read.body), "add=1&add=3");
    // With scripts "Select all" does this, so the buttons are only for
    // browsers without: ordinary form buttons.
    assert_eq!(read.body.matches("<noscript><button").count(), 1);
    for words in [
        "<th scope=\"col\">Add</th>",
        "formaction=\"/admin/dashboards/import/tick\" name=\"tick\" value=\"all\">Tick all</button>",
        "formaction=\"/admin/dashboards/import/tick\" name=\"tick\" value=\"none\">Untick all</button>",
        "Add Jellyfin</label>",
        "Add ticked apps",
    ] {
        assert!(read.body.contains(words), "{words}: {}", read.body);
    }
    for (tick, sent, ticked, said) in [
        ("none", "add=1&add=3", "", "All apps are now unticked."),
        (
            "all",
            "",
            "add=1&add=3",
            "Every app that can be added is now ticked.",
        ),
        ("none", "add=3", "", "All apps are now unticked."),
    ] {
        let form = format!("ticket={ticket}&dashboard=1&{sent}&tick={tick}");
        let again = tick_import(&server, &mut admin, &form).await;
        assert_eq!(again.status, StatusCode::OK, "{}", again.body);
        assert_eq!(ticks(&again.body), ticked, "{tick}");
        assert!(
            again.body.contains(&format!(
                "<strong class=\"notice-label\">Done:</strong> {said}</p>"
            )),
            "{said}: {}",
            again.body
        );
        assert!(
            !tab_title(&again.body).starts_with("Error:"),
            "{}",
            tab_title(&again.body)
        );
        assert_eq!(ticket_in(&again.body), ticket);
        assert!(
            again.body.contains("<option value=\"1\" selected>Mine"),
            "{}",
            again.body
        );
        assert!(tile_titles(&server).await.is_empty(), "saves nothing");
    }
    let form = format!("ticket={ticket}&add=3&dashboard=1");
    let done = confirm_import(&server, &mut admin, &form).await;
    assert!(done.body.contains("Added 1 app to Mine."), "{}", done.body);
    let form = format!("ticket={ticket}&tick=all");
    let used = tick_import(&server, &mut admin, &form).await;
    assert_eq!(used.location(), "/admin/import?notice=expired");
    // Admins only.
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let refused = tick_import(&server, &mut robin, &form).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

/// Pressing Enter in a form presses its first submit button: in the import
/// list that must be "Add ticked apps", never "Tick all".
#[tokio::test]
async fn pressing_enter_in_the_import_list_adds_the_ticked_apps() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let services = "- Media:\n    - Jellyfin:\n        href: http://192.168.1.5:8096\n";
    let read = upload_services(&server, &mut admin, services).await;
    let ticked = tick_import(
        &server,
        &mut admin,
        &format!("ticket={}&tick=none", ticket_in(&read.body)),
    )
    .await;
    for page in [&read.body, &ticked.body] {
        let start = page
            .find("action=\"/admin/dashboards/import/confirm\"")
            .unwrap();
        let form = page[start..].split_once("</form>").unwrap().0;
        let at = form.find("type=\"submit\"").unwrap();
        let opens = form[..at].rfind('<').unwrap();
        let first = form[opens..].split_once("</button>").unwrap().0;
        assert_eq!(
            first,
            "<button class=\"button\" type=\"submit\">Add ticked apps"
        );
        // Above the list as well as below it.
        assert_eq!(form.matches(">Add ticked apps</button>").count(), 2);
        assert!(at < form.find("<table").unwrap(), "{form}");
        assert!(form.rfind("Add ticked apps").unwrap() > form.find("</table>").unwrap());
    }
}

#[tokio::test]
async fn another_admins_ticket_cannot_be_ticked_or_confirmed() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = second_admin(&server, &mut sam).await;
    let services = "- Media:\n    - Jellyfin:\n        href: http://192.168.1.5:8096\n";
    let read = upload_services(&server, &mut sam, services).await;
    let form = format!("ticket={}&add=0&dashboard=new", ticket_in(&read.body));
    let ticked = tick_import(&server, &mut robin, &format!("{form}&tick=all")).await;
    assert_eq!(ticked.location(), "/admin/import?notice=expired");
    let refused = confirm_import(&server, &mut robin, &form).await;
    assert_eq!(refused.location(), "/admin/import?notice=expired");
    assert!(tile_titles(&server).await.is_empty());
    // And it is still its owner's to use.
    let done = confirm_import(&server, &mut sam, &form).await;
    assert!(done.body.contains("Added 1 app to"), "{}", done.body);
}

#[tokio::test]
async fn a_refused_heading_is_listed_and_its_apps_are_still_added() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // The second group's name is only blank and control characters.
    let services = "- Media:\n    - Jellyfin:\n        href: http://192.168.1.5:8096\n- \"\\x01 \\x01\":\n    - NAS:\n        href: http://192.168.1.6\n";
    let read = upload_services(&server, &mut admin, services).await;
    let done = confirm_import(
        &server,
        &mut admin,
        &format!("ticket={}&add=0&add=1&dashboard=new", ticket_in(&read.body)),
    )
    .await;
    for words in [
        "Added 2 apps to",
        "Headings not added",
        "<strong>(a name of only blank characters)</strong>: Enter a title for the tile",
        "without a heading",
    ] {
        assert!(done.body.contains(words), "{words}: {}", done.body);
    }
    let titles = tile_titles(&server).await;
    let titles: Vec<&str> = titles.iter().map(|(_, title)| title.as_str()).collect();
    assert_eq!(titles, ["NAS", "Media", "Jellyfin"]);
}

#[tokio::test]
async fn an_import_the_database_refuses_saves_nothing_and_says_so() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                "CREATE TRIGGER break_one BEFORE INSERT ON tiles WHEN NEW.title = 'Plex'
                 BEGIN SELECT RAISE(ABORT, 'broken on purpose'); END;",
            )
        })
        .await
        .unwrap();
    let services = "- Media:\n    - Jellyfin:\n        href: http://192.168.1.5:8096\n    - Plex:\n        href: http://192.168.1.6\n";
    let read = upload_services(&server, &mut admin, services).await;
    let done = confirm_import(
        &server,
        &mut admin,
        &format!("ticket={}&add=0&add=1&dashboard=new", ticket_in(&read.body)),
    )
    .await;
    assert_eq!(done.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        done.body
            .contains("Nothing was added. Upload the file again."),
        "{}",
        done.body
    );
    assert!(!done.body.contains("broken on purpose"), "{}", done.body);
    assert!(
        tab_title(&done.body).starts_with("Error: "),
        "{}",
        tab_title(&done.body)
    );
    assert!(tile_titles(&server).await.is_empty());
    let boards: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM dashboards", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(boards, 0);
}

/// The longest list a file can give is ticked box by box: none may be lost
/// on the way (forms keep only 64 answers elsewhere).
#[tokio::test]
async fn the_longest_list_is_added_whole() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let most = bottleship::homepage::MAX_SERVICES;
    let mut services = String::from("- Everything:\n");
    for n in 0..most {
        services.push_str(&format!(
            "    - App {n}:\n        href: http://192.168.1.5:{}\n",
            1000 + n
        ));
    }
    let read = upload_services(&server, &mut admin, &services).await;
    let ticket = ticket_in(&read.body);
    let every = ticks(&read.body);
    assert_eq!(every.split('&').count(), most);
    // Untick all and tick all again, sending every box.
    let mut page = read.body;
    for (tick, boxes) in [("none", 0), ("all", most)] {
        let form = format!("ticket={ticket}&dashboard=new&tick={tick}&{every}");
        page = tick_import(&server, &mut admin, &form).await.body;
        assert_eq!(ticks(&page).matches("add=").count(), boxes, "{tick}");
    }
    let form = format!("ticket={ticket}&dashboard=new&{}", ticks(&page));
    let done = confirm_import(&server, &mut admin, &form).await;
    assert!(
        done.body.contains(&format!("Added {most} apps to")),
        "{}",
        done.body
    );
    assert!(!done.body.contains("Not added"), "{}", done.body);
    assert_eq!(
        tile_titles(&server).await.len(),
        most + 1,
        "and the heading"
    );
}

/// #296: the editing pages lead to the same confirmation as Settings ->
/// Dashboards.
#[tokio::test]
async fn the_dashboard_editor_and_board_settings_link_to_delete() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let id = add_dashboard(&server, &mut admin, "Mine").await;
    let confirm = format!("/admin/dashboards/delete?id={id}");
    for page in ["/admin/dashboard", "/admin/board/settings"] {
        let path = format!("{page}?id={id}");
        let shown = server.get(&mut admin, BOTTLESHIP, &path).await;
        assert_eq!(shown.status, StatusCode::OK, "{path}: {}", shown.body);
        let link = format!(
            "<a href=\"{confirm}\">Delete<span class=\"visually-hidden\"> for Mine</span></a>"
        );
        assert!(shown.body.contains(&link), "{path}: {}", shown.body);
    }
    // Asked first: following it deletes nothing.
    let asked = server.get(&mut admin, BOTTLESHIP, &confirm).await;
    assert!(
        asked.body.contains("Delete this dashboard?"),
        "{}",
        asked.body
    );
    let still = server
        .get(&mut admin, BOTTLESHIP, "/admin/dashboards")
        .await;
    assert!(still.body.contains("Mine"), "{}", still.body);
}

/// 2026-11-18: a Co-Admin may revoke the Admin's tokens (Co-Admins do the
/// site's admin work), and the Admin is told; the Admin's own changes and a
/// Co-Admin's own tokens raise nothing.
#[tokio::test]
async fn a_co_admin_revoking_the_admins_token_tells_the_admin() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO accounts (username, username_key, password_hash, role, rank, created_at)
                 SELECT 'Lee', 'lee', password_hash, 'admin', 'user', created_at
                   FROM accounts WHERE username = 'Sam'",
                [],
            )
        })
        .await
        .unwrap();
    let mut lee = server.signed_in_two_step("Lee", PASSWORD).await;
    let blog = server
        .add_site(&mut sam, "blog.lan", b"<h1>blog</h1>")
        .await;
    for (who, name) in [("sam", "Deploy"), ("sam", "Backup"), ("lee", "Lees")] {
        let browser = if who == "sam" { &mut sam } else { &mut lee };
        let made = server
            .post(
                browser,
                "/admin/tokens",
                &format!("name={name}&site={blog}&days="),
            )
            .await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    }
    let notices = |server: &Server| {
        let db = server.db.clone();
        async move {
            db.read(|db| {
                db.prepare("SELECT subject FROM event_outbox WHERE kind = 'co_admin_action'")?
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap()
        }
    };
    // Lee revokes the Admin's "Deploy" (id 1): allowed, and the Admin is told.
    server.post(&mut lee, "/admin/tokens/revoke", "id=1").await;
    let revoked: Option<i64> = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT revoked_at FROM admin_tokens WHERE id = 1",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert!(revoked.is_some(), "a Co-Admin may revoke the Admin's token");
    // Lee making a token tells the Admin too (#128).
    assert_eq!(
        notices(&server).await,
        vec![
            "Lee made the token \u{201c}Lees\u{201d}".to_string(),
            "Lee revoked the Admin's token \u{201c}Deploy\u{201d}".to_string(),
        ]
    );
    // Lee's own token, and the Admin revoking their own: nothing more.
    server.post(&mut lee, "/admin/tokens/revoke", "id=3").await;
    server.post(&mut sam, "/admin/tokens/revoke", "id=2").await;
    assert_eq!(notices(&server).await.len(), 2);
}

#[tokio::test]
async fn tiles_for_apps_that_show_private_activity_start_admins_only() {
    const KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let (address, _) = fake_sonarr(KEY).await;
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut sam, "Home").await;
    let opened = server
        .post(
            &mut sam,
            "/admin/dashboards",
            &format!("id={board}&name=Home&access=signed_in"),
        )
        .await;
    assert_eq!(opened.location(), "/admin/dashboards?notice=saved");
    let (other, _) = fake_sonarr(KEY).await;
    let tile = |service: &str, access: &str, at: &str, key: &str| {
        format!(
            "kind=widget&title=T&service={service}&access={access}&fetch_from={}&secret={key}",
            encoded(at)
        )
    };
    // Logchef shows what is in the logs: "same as the dashboard" becomes admins only, said plainly.
    let added = add_tile(
        &server,
        &mut sam,
        &board,
        &tile("logchef", "same", &address, KEY),
    )
    .await;
    assert!(
        added.location().ends_with("notice=tile_added_private"),
        "{}",
        added.body
    );
    let editor = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}&notice=tile_added_private"),
        )
        .await;
    assert!(editor.body.contains("added for admins only"));
    // "everyone" sent by hand is the same as "same", and is caught too.
    let added = add_tile(
        &server,
        &mut sam,
        &board,
        &tile("logchef", "everyone", &address, ""),
    )
    .await;
    assert!(
        added.location().ends_with("notice=tile_added_private"),
        "{}",
        added.body
    );
    // An explicit narrower choice is kept, and an app like Sonarr isn't changed.
    let added = add_tile(
        &server,
        &mut sam,
        &board,
        &tile("logchef", "power_users", &address, ""),
    )
    .await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );
    let added = add_tile(
        &server,
        &mut sam,
        &board,
        &tile("sonarr", "same", &other, KEY),
    )
    .await;
    assert!(
        added.location().ends_with("notice=tile_added"),
        "{}",
        added.body
    );
    // On the editor, exactly one tile (Logchef's first) says admins only.
    let editor = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    assert_eq!(
        editor
            .body
            .matches(r#"option value="admins" selected"#)
            .count(),
        2,
        "{}",
        editor.body
    );
}

#[tokio::test]
async fn a_heartbeat_is_made_once_pinged_and_never_counted_as_a_visit() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let made = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/make",
            "name=Offsite+backup&every=86400&grace=1800",
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    // Shown once, on the answer to making it.
    let start = made
        .body
        .find("/heartbeat/hb_")
        .expect("the address is shown");
    let path: String = made.body[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "/_-".contains(*c))
        .collect();
    assert!(path.len() > "/heartbeat/hb_".len() + 30, "{path}");
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(page.body.contains("Offsite backup"), "{}", page.body);
    assert!(!page.body.contains(&path), "never shown again");

    // A job pings it: 204, no session needed (never 200: only a 200 to a GET is
    // counted on the visits page, so the secret never lands there); anything
    // else is not found.
    let mut job = Browser::default();
    let ping = server.get(&mut job, BOTTLESHIP, &path).await;
    assert_eq!(ping.status, StatusCode::NO_CONTENT);
    // #144: a POST, as `curl -X POST` sends it (no Origin, no
    // Sec-Fetch-Site), works too.
    let posted = server
        .send(&mut job, Method::POST, BOTTLESHIP, &path, &[], Vec::new())
        .await;
    assert_eq!(posted.status, StatusCode::NO_CONTENT, "{}", posted.body);
    let wrong = server.get(&mut job, BOTTLESHIP, "/heartbeat/hb_nope").await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND);
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(page.body.contains("On time"), "{}", page.body);
    // Removed: its address stops working.
    let id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM heartbeats", [], |row| row.get(0)))
        .await
        .unwrap();
    server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/remove",
            &format!("id={id}"),
        )
        .await;
    let gone = server.get(&mut job, BOTTLESHIP, &path).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn status_checks_list_first_with_one_add_button_and_a_page_per_check() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // Empty: the list says where to start, and links Add a check.
    let empty = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(
        empty.body.contains("href=\"/admin/uptime/new\""),
        "{}",
        empty.body
    );
    // Add a check: the kinds first, then only the chosen kind's form.
    let new = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new")
        .await;
    assert_eq!(new.status, StatusCode::OK);
    for kind in ["web", "tcp", "dns", "ping", "heartbeat"] {
        assert!(
            new.body.contains(&format!("/admin/uptime/new?kind={kind}")),
            "{kind}"
        );
    }
    assert!(!new.body.contains("action=\"/admin/uptime/checks/add\""));
    let tcp = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new?kind=tcp")
        .await;
    assert!(tcp.body.contains("action=\"/admin/uptime/checks/add\""));
    assert!(
        tcp.body.contains("name=\"kind\" value=\"tcp\""),
        "{}",
        tcp.body
    );
    assert!(
        !tcp.body.contains("name=\"lookup\""),
        "TCP has no name to look up"
    );
    let dns = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new?kind=dns")
        .await;
    assert!(
        dns.body.contains("name=\"kind\" value=\"dns\""),
        "{}",
        dns.body
    );
    assert!(
        dns.body.contains("name=\"lookup\" required"),
        "{}",
        dns.body
    );
    assert!(dns.body.contains("name=\"record\""), "{}", dns.body);
    assert!(dns.body.contains("name=\"wanted\""), "{}", dns.body);
    assert!(!tcp.body.contains("name=\"record\""));
    let beat = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new?kind=heartbeat")
        .await;
    assert!(
        beat.body
            .contains("action=\"/admin/uptime/heartbeats/make\"")
    );
    // The network page's prefill still lands in the form.
    let filled = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/uptime/new?kind=tcp&host=192.168.104.9&port=1883&name=Broker",
        )
        .await;
    assert!(
        filled.body.contains("value=\"192.168.104.9\""),
        "{}",
        filled.body
    );
    assert!(filled.body.contains("value=\"1883\""));

    // A refused name server check goes back to the name server form.
    let refused = server
        .post(
            &mut admin,
            "/admin/uptime/checks/add",
            "name=Bad&kind=dns&host=na+s&port=&lookup=nas.home",
        )
        .await;
    assert_eq!(
        refused.location(),
        "/admin/uptime/new?kind=dns&notice=check-refused"
    );
    for bad in ["record=SOA&wanted=", "record=A&wanted=nas"] {
        let refused = server
            .post(
                &mut admin,
                "/admin/uptime/checks/add",
                &format!("name=Bad&kind=dns&host=nas&port=&lookup=example.org&{bad}"),
            )
            .await;
        assert_eq!(
            refused.location(),
            "/admin/uptime/new?kind=dns&notice=check-refused",
            "{bad}"
        );
    }
    // Its mail records, with what the answer should contain; its own page
    // opens by that address.
    let mail = server
        .post(
            &mut admin,
            "/admin/uptime/checks/add",
            "name=Mail&kind=dns&host=192.168.104.2&port=&lookup=example.org&record=MX&wanted=mail.example.org",
        )
        .await;
    assert_eq!(mail.location(), "/admin/uptime?notice=check-added#checks");
    let own = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/uptime/check?address=dns%3A//192.168.104.2%3A53/example.org%3Frecord%3DMX%26has%3Dmail.example.org",
        )
        .await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.body);
    assert!(own.body.contains("Mail"), "{}", own.body);
    // A check added shows in the list at once, before its first round.
    let added = server
        .post(
            &mut admin,
            "/admin/uptime/checks/add",
            "name=Broker&kind=tcp&host=192.168.104.9&port=1883&lookup=",
        )
        .await;
    assert_eq!(added.location(), "/admin/uptime?notice=check-added#checks");
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    let page = "/admin/uptime/check?address=tcp%3A//192.168.104.9%3A1883";
    assert!(list.body.contains("Broker"), "{}", list.body);
    assert!(
        list.body.contains(&page.replace('&', "&amp;")),
        "{}",
        list.body
    );
    // No check's settings form on the list itself.
    assert!(!list.body.contains("action=\"/admin/uptime/save\""));
    // Search and filter keep or drop it.
    let found = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime?q=brok&show=port")
        .await;
    assert!(found.body.contains("Broker"));
    let other = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime?q=brok&show=web")
        .await;
    assert!(!other.body.contains(page), "{}", other.body);
    // A check that is down is listed first, whatever its name.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO monitors (address, name, up, seen_at) VALUES ('http://zz.lan', 'Zulu', 0, 0)",
                [],
            )
        })
        .await
        .unwrap();
    let ordered = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    let (zulu, broker) = (
        ordered.body.find("Zulu").unwrap(),
        ordered.body.find("Broker").unwrap(),
    );
    assert!(zulu < broker, "down first");
    // Its own page: the form and Remove.
    let one = server.get(&mut admin, BOTTLESHIP, page).await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert!(one.body.contains("action=\"/admin/uptime/save\""));
    assert!(one.body.contains("action=\"/admin/uptime/checks/remove\""));
    let unknown = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/uptime/check?address=nothing",
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    // The status page's settings are their own page, and saving returns there.
    let status = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/status")
        .await;
    assert!(status.body.contains("name=\"show\""), "{}", status.body);
    // A Status tab like the others (0.0.5): the main layout, not Settings'.
    assert!(!status.body.contains("settings-layout"), "{}", status.body);
    let saved = server
        .post(&mut admin, "/admin/uptime/status", "show=off&message=")
        .await;
    assert_eq!(saved.location(), "/admin/uptime/status?notice=saved");

    // Members get none of it.
    let mut robin = server.member(&mut admin, "Robin", None).await;
    for path in [
        "/admin/uptime",
        "/admin/uptime/new",
        page,
        "/admin/uptime/status",
    ] {
        let refused = server.get(&mut robin, BOTTLESHIP, path).await;
        assert_ne!(refused.status, StatusCode::OK, "{path}");
        assert!(!refused.body.contains("Broker"), "{path}");
    }
}

/// Ping checks (2026-12-06): a machine and a name, no port; listed and
/// filtered as Ping. Where the system allows no pings, the form says so and
/// nothing is added.
#[tokio::test]
async fn ping_checks_are_added_listed_and_filtered() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let form = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new?kind=ping")
        .await;
    assert_eq!(form.status, StatusCode::OK);
    assert!(
        form.body.contains("name=\"kind\" value=\"ping\""),
        "{}",
        form.body
    );
    assert!(!form.body.contains("name=\"port\""), "a ping has no port");
    assert!(!form.body.contains("name=\"lookup\""));
    let allowed = bottleship::uptime::probes::ping_allowed();
    assert_eq!(
        form.body.contains("doesn&#39;t let Bottleship send pings")
            || form.body.contains("doesn't let Bottleship send pings"),
        !allowed
    );
    let added = server
        .post(
            &mut admin,
            "/admin/uptime/checks/add",
            "name=Printer&kind=ping&host=Printer.home",
        )
        .await;
    if !allowed {
        assert_eq!(
            added.location(),
            "/admin/uptime/new?kind=ping&notice=check-refused"
        );
        return;
    }
    assert_eq!(added.location(), "/admin/uptime?notice=check-added#checks");
    for refused in [
        "name=Again&kind=ping&host=printer.home",
        "name=Bad&kind=ping&host=na+s",
        "name=Printer&kind=ping&host=other.home",
    ] {
        let answer = server
            .post(&mut admin, "/admin/uptime/checks/add", refused)
            .await;
        assert_eq!(
            answer.location(),
            "/admin/uptime/new?kind=ping&notice=check-refused",
            "{refused}"
        );
    }
    let list = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime?show=ping")
        .await;
    assert!(list.body.contains("ping://printer.home"), "{}", list.body);
    let port = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime?show=port")
        .await;
    assert!(!port.body.contains("ping://printer.home"));
    let one = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/uptime/check?address=ping%3A//printer.home",
        )
        .await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert!(one.body.contains("action=\"/admin/uptime/checks/remove\""));
}

#[tokio::test]
async fn tcp_and_dns_checks_are_added_checked_and_removed() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let added = server
        .post(
            &mut admin,
            "/admin/uptime/checks/add",
            &format!("name=Mosquitto&kind=tcp&host=127.0.0.1&port={port}&lookup="),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let dns = server
        .post(
            &mut admin,
            "/admin/uptime/checks/add",
            "name=Pi-hole&kind=dns&host=192.168.104.2&port=&lookup=nas.home",
        )
        .await;
    assert_eq!(dns.status, StatusCode::SEE_OTHER);
    // Refused: no port for TCP, a bad host, a port that isn't one, a name again.
    for refused in [
        "name=A&kind=tcp&host=nas&port=&lookup=",
        "name=B&kind=tcp&host=na+s&port=22&lookup=",
        "name=C&kind=tcp&host=nas&port=99999&lookup=",
        "name=Mosquitto&kind=tcp&host=nas&port=22&lookup=",
    ] {
        let answer = server
            .post(&mut admin, "/admin/uptime/checks/add", refused)
            .await;
        assert!(
            answer.header("location").contains("check-refused"),
            "{refused}"
        );
    }
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(page.body.contains("Mosquitto"), "{}", page.body);
    assert!(page.body.contains(&format!("tcp://127.0.0.1:{port}")));
    assert!(page.body.contains("dns://192.168.104.2:53/nas.home"));

    // Uptime finds them with the rest, and an open port is up.
    let targets = server
        .db
        .read(|db| bottleship::uptime::targets(db, false))
        .await
        .unwrap();
    let mqtt = targets
        .iter()
        .find(|target| target.name == "Mosquitto")
        .expect("the TCP check is a target");
    assert!(bottleship::uptime::check(mqtt).await.0);
    assert!(targets.iter().any(|target| target.name == "Pi-hole"));

    // Removed: gone from the page and from uptime.
    let id: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT id FROM port_checks WHERE name = 'Mosquitto'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    server
        .post(
            &mut admin,
            "/admin/uptime/checks/remove",
            &format!("id={id}"),
        )
        .await;
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(!page.body.contains("Mosquitto"));
    drop(listener);
}

#[tokio::test]
async fn prometheus_reads_bottleships_own_metrics_with_a_scrape_token_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let made = server
        .post(&mut admin, "/admin/uptime/metrics/make", "name=Prometheus")
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let start = made.body.find("bsm_").expect("the token is shown");
    let token: String = made.body[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "_-".contains(*c))
        .collect();
    assert!(token.len() > 40, "{token}");
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(page.body.contains("Prometheus"));
    assert!(!page.body.contains(&token), "never shown again");

    let scrape = |bearer: Option<String>| {
        let server = &server;
        async move {
            let headers: Vec<(&str, String)> =
                bearer.map(|b| ("authorization", b)).into_iter().collect();
            let headers: Vec<(&str, &str)> =
                headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
            server
                .send(
                    &mut Browser::default(),
                    Method::GET,
                    BOTTLESHIP,
                    "/metrics",
                    &headers,
                    Vec::new(),
                )
                .await
        }
    };
    let read = scrape(Some(format!("Bearer {token}"))).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(
        read.headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/plain; version=0.0.4")
    );
    assert!(
        read.body.contains("bottleship_build_info{version="),
        "{}",
        read.body
    );
    assert!(read.body.contains("bottleship_alerts_waiting "));

    // No token, a program token, a wrong one, or only a signed-in cookie.
    assert_eq!(scrape(None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        scrape(Some(
            "Bearer bst_0000000000000000000000000000000000000000000".into()
        ))
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        scrape(Some("Bearer bsm_wrong".into())).await.status,
        StatusCode::UNAUTHORIZED
    );
    let with_cookie = server.get(&mut admin, BOTTLESHIP, "/metrics").await;
    assert_eq!(with_cookie.status, StatusCode::UNAUTHORIZED);

    // Removed: it stops working.
    let id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM scrape_tokens", [], |row| row.get(0)))
        .await
        .unwrap();
    server
        .post(
            &mut admin,
            "/admin/uptime/metrics/remove",
            &format!("id={id}"),
        )
        .await;
    assert_eq!(
        scrape(Some(format!("Bearer {token}"))).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Step 51: the container map shows pods, projects, the way in and images,
/// as text, to two-step admins only.
#[tokio::test]
async fn the_container_map_is_for_two_step_admins_and_shows_the_way_in() {
    use bottleship::machines::inventory::{self, Inventory};
    use ghostship_proto::inventory::{ContainerDetail, ImageDetail, QuadletFile, VerifiedUnit};
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut password_only = server.password_only_admin(&mut sam).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;
    let added = server
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Sonarr&address=sonarr.example.com&upstream=sonarr%3A8989&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let at = now();
    let id = server
        .db
        .call(move |db| {
            let (id, _) = bottleship::machines::add_by(db, "Media server", None, at)?.unwrap();
            let containers = serde_json::json!([
                {"name": "sonarr", "image": "lscr.io/linuxserver/sonarr:4", "state": "running",
                 "status": "Up", "health": null, "ports": []},
                {"name": "jellyfin", "image": "jellyfin/jellyfin:10.11", "state": "running",
                 "status": "Up", "health": null, "ports": ["0.0.0.0:8096->8096/tcp"]},
                {"name": "<script>x</script>", "image": "x", "state": "exited",
                 "status": "Exited", "health": null, "ports": []}
            ]);
            db.execute(
                "UPDATE machines SET ghostship_key = ?2, paired_at = ?3, last_seen = ?3,
                        allowed = 'stats,containers', hostname = 'media', containers = ?4
                  WHERE id = ?1",
                (&id, [7u8; 32].as_slice(), at, containers.to_string()),
            )?;
            let kept = Inventory {
                at,
                containers: vec![
                    ContainerDetail {
                        name: "sonarr".into(),
                        project: Some("arr".into()),
                        image_id: "sha256:aaa".into(),
                        ..ContainerDetail::default()
                    },
                    ContainerDetail {
                        name: "jellyfin".into(),
                        unit_verified: Some(VerifiedUnit {
                            unit: "jellyfin.service".into(),
                            source_path: "/etc/containers/systemd/jellyfin.container".into(),
                        }),
                        ..ContainerDetail::default()
                    },
                ],
                images: vec![
                    ImageDetail {
                        id: "sha256:aaa".into(),
                        tags: vec!["lscr.io/linuxserver/sonarr:4".into()],
                        ..ImageDetail::default()
                    },
                    ImageDetail {
                        id: "sha256:0123456789abcdef".into(),
                        ..ImageDetail::default()
                    },
                ],
                networks: Vec::new(),
                quadlets: vec![
                    QuadletFile {
                        name: "jellyfin.container".into(),
                        kind: "container".into(),
                        keys: vec![("Pod".into(), "media.pod".into())],
                        ..QuadletFile::default()
                    },
                    QuadletFile {
                        name: "media.pod".into(),
                        kind: "pod".into(),
                        keys: vec![("PodName".into(), "media-pod".into())],
                        ..QuadletFile::default()
                    },
                ],
                truncated: false,
            };
            inventory::store(db, &id, &[7u8; 32], kept)?;
            Ok::<_, rusqlite::Error>(id)
        })
        .await
        .unwrap();

    // Container settings has settings only (2026-12-14): the map is one
    // host's page, a link away.
    let settings = server.get(&mut sam, BOTTLESHIP, "/admin/containers").await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.body);
    assert!(
        settings
            .body
            .contains(&format!("/admin/containers?machine={id}")),
        "{}",
        settings.body
    );
    assert!(!settings.body.contains("0123456789ab"), "{}", settings.body);
    let page = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/containers?machine={id}"),
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    // Grouped: the compose project and the quadlet's pod.
    assert!(
        body.contains(">arr<") && body.contains("media-pod"),
        "{body}"
    );
    // The way in for the app that reaches sonarr by name.
    assert!(
        body.contains("sonarr.example.com → Caddy → through the gate → sonarr:8989"),
        "{body}"
    );
    // The unused image is marked, by its short id.
    assert!(body.contains("0123456789ab") && body.contains("unused"));
    // Names from a machine are text.
    assert!(body.contains("&lt;script&gt;x&lt;/script&gt;") && !body.contains("<script>x"));
    // One machine on its own, and from its machine page.
    let one = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/containers?machine={id}"),
        )
        .await;
    assert!(one.body.contains("All hosts"));
    let machine = server
        .get(&mut sam, BOTTLESHIP, &format!("/admin/machine?id={id}"))
        .await;
    assert!(
        machine
            .body
            .contains(&format!("/admin/containers?machine={id}"))
    );

    // Not for a member, nor an admin signed in with a password alone.
    for who in [&mut robin, &mut password_only] {
        let refused = server.get(who, BOTTLESHIP, "/admin/containers").await;
        assert_ne!(refused.status, StatusCode::OK);
        assert!(!refused.body.contains("sonarr.example.com → Caddy"));
    }
}

/// Step 52: waking a device needs a two-step admin who confirms it's them,
/// and a machine that allows `wake` and has seen the device.
#[tokio::test]
async fn waking_a_device_needs_a_two_step_admin_and_a_machine_that_may() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut password_only = server.password_only_admin(&mut sam).await;
    let mac = "02:00:00:00:00:01";
    let at = now();
    let machine = server
        .db
        .call(move |db| {
            let (id, _) = bottleship::machines::add_by(db, "Media server", None, at)?.unwrap();
            db.execute(
                "UPDATE machines SET ghostship_key = ?2, paired_at = ?3, allowed = 'devices'
                  WHERE id = ?1",
                (&id, [5u8; 32].as_slice(), at),
            )?;
            Ok::<_, rusqlite::Error>(id)
        })
        .await
        .unwrap();
    let source = bottleship::network::machine_source(&machine);
    server
        .db
        .call(move |db| {
            let device = bottleship::integrations::devices::Device {
                mac: mac.to_string(),
                name: None,
                ips: vec!["192.168.1.40".parse().unwrap()],
                kind: None,
                uplink: None,
                signal: None,
                maker: None,
                name_from: None,
                seen_ago: Some(0),
                announced: Vec::new(),
                now: Default::default(),
            };
            bottleship::network::record(db, &source, &[device], at)?;
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .unwrap();
    let page = format!("/admin/network/device?mac={mac}");
    // The machine doesn't allow wake: no form at all.
    let shown = server.get(&mut sam, BOTTLESHIP, &page).await;
    assert!(
        !shown.body.contains("/admin/network/wake"),
        "{}",
        shown.body
    );
    let form = format!(
        "mac={mac}&machine={machine}&confirm_it_is_you={}",
        encoded(PASSWORD)
    );
    // Asked anyway: refused, with words.
    let refused = server.post(&mut sam, "/admin/network/wake", &form).await;
    assert_eq!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
    let after = server.get(&mut sam, BOTTLESHIP, refused.location()).await;
    assert!(
        after.body.contains("can&#39;t wake this device")
            || after.body.contains("can't wake this device"),
        "{}",
        after.body
    );
    // Allowed: the form shows for a two-step admin, not for a password-only one.
    let id = machine.clone();
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE machines SET allowed = 'devices,wake' WHERE id = ?1",
                [&id],
            )
        })
        .await
        .unwrap();
    let shown = server.get(&mut sam, BOTTLESHIP, &page).await;
    assert!(shown.body.contains("/admin/network/wake") && shown.body.contains("Media server"));
    let plain = server.get(&mut password_only, BOTTLESHIP, &page).await;
    assert!(!plain.body.contains("/admin/network/wake"));
    assert!(plain.body.contains("sign in with two-factor"));
    // A password-only admin can't post it either.
    let refused = server
        .post(&mut password_only, "/admin/network/wake", &form)
        .await;
    let sent_on = refused
        .headers
        .get("location")
        .is_some_and(|to| to.to_str().unwrap().contains("answer="));
    assert!(!sent_on, "{}", refused.status);
}

/// A redirect built from posted text that can't be a header (a line break)
/// goes home rather than panicking (with `panic = "abort"`, a panic would
/// stop the whole server).
#[tokio::test]
async fn a_line_break_in_a_redirect_goes_home_instead_of_stopping_the_server() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let answer = server
        .post(
            &mut sam,
            "/admin/machines/action",
            "id=a%0D%0ASet-Cookie%3A%20x%3Dy&container=sonarr&action=start",
        )
        .await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
    assert_eq!(answer.location(), "/");
    assert!(
        !answer.headers.contains_key("set-cookie")
            || !answer.headers["set-cookie"]
                .to_str()
                .unwrap()
                .contains("x=y")
    );
}

/// #75: "Did anyone use an open door?" The watchdog's warning that an app
/// can be opened around the gate says what Suricata flagged on that port,
/// with the network map's names as text, to two-step admins only; without
/// Suricata it says so calmly. The Security page filters to the port.
#[tokio::test]
async fn an_open_doors_warning_says_what_suricata_saw_on_that_port() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut password_only = server.password_only_admin(&mut sam).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;
    let at = now();
    let (watched, unwatched) = server
        .db
        .call(move |db| {
            let mut ids = Vec::new();
            for name in ["Media server", "Garage box"] {
                let (id, _) = bottleship::machines::add_by(db, name, None, at)?.unwrap();
                db.execute(
                    "INSERT INTO machine_conditions
                         (machine_id, kind, subject, level, detail, first_seen, last_seen)
                     VALUES (?1, 'container', 'watchdog: sonarr.example.com', 'warning', ?2, ?3, ?3)",
                    (
                        &id,
                        bottleship::machines::words::watchdog_around_gate("Sonarr", "sonarr", 8989),
                        at,
                    ),
                )?;
                ids.push(id);
            }
            let watched = ids[0].clone();
            db.execute(
                "INSERT INTO suricata_health (machine_id, at, stopped, quiet_seconds, packets,
                     kernel_drops, capture_drops)
                 VALUES (?1, ?2, 0, 0, 1000, 0, 0)",
                (&watched, at),
            )?;
            db.execute(
                "INSERT INTO network_devices (mac, name, first_seen, last_seen)
                 VALUES ('02:00:00:00:00:01', '<script>tv</script>', ?1, ?1)",
                [at],
            )?;
            db.execute(
                "INSERT INTO network_seen (mac, source, ips, seen)
                 VALUES ('02:00:00:00:00:01', 'machine:' || ?1, '192.168.1.30', ?2)",
                (&watched, at),
            )?;
            for (src, port) in [("192.168.1.30", 8989), ("203.0.113.9", 8989), ("203.0.113.9", 22)] {
                db.execute(
                    "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
                         signature_id, signature, category, severity, proto, src_ip, src_port,
                         dest_ip, dest_port, in_iface)
                     VALUES (?1, 'alert', ?2, ?2, ?2, 2001, 'ET scan to ' || ?4, '', 2, 'TCP',
                         ?3, 40000, '192.168.1.10', ?4, 'eth0')",
                    rusqlite::params![&watched, at, src, port],
                )?;
            }
            Ok::<_, rusqlite::Error>((watched, ids[1].clone()))
        })
        .await
        .unwrap();

    let page = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/machine?id={watched}"),
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let body = &page.body;
    assert!(
        body.contains(
            "Suricata flagged 2 alerts aimed at port 8989, as seen by this host's Suricata, in the last 30 days, from 2 devices."
        ),
        "{body}"
    );
    assert!(body.contains("&lt;script&gt;tv&lt;/script&gt;") && !body.contains("<script>tv"));
    assert!(body.contains("203.0.113.9"), "{body}");
    assert!(
        body.contains("href=\"/admin/security?port=8989\""),
        "{body}"
    );

    // Not watched by Suricata: a calm hint, no numbers.
    let page = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/machine?id={unwatched}"),
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body.contains("Suricata isn&#39;t watching this host")
            || page.body.contains("Suricata isn't watching this host"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("Suricata flagged"), "{}", page.body);

    // The Security page, filtered to the port: only those, and a way back.
    let filtered = server
        .get(&mut sam, BOTTLESHIP, "/admin/security?port=8989")
        .await;
    assert_eq!(filtered.status, StatusCode::OK, "{}", filtered.body);
    assert!(filtered.body.contains("Only alerts to port 8989."));
    assert!(filtered.body.contains("ET scan to 8989"));
    assert!(!filtered.body.contains("ET scan to 22"));
    assert!(
        filtered
            .body
            .contains("/admin/security?view=rule&amp;port=8989")
    );
    for bad in ["0", "65536", "80x", "%3Cb%3E"] {
        let page = server
            .get(&mut sam, BOTTLESHIP, &format!("/admin/security?port={bad}"))
            .await;
        assert_eq!(page.status, StatusCode::OK, "{bad}");
        assert!(page.body.contains("number from 1 to 65535"), "{bad}");
        assert!(page.body.contains("ET scan to 22"), "every port: {bad}");
        assert!(!page.body.contains("<b>"), "{bad}");
    }

    // Not for a member. An admin signed in with a password alone may look
    // (2026-11-28: viewing Machines needs an admin, changes two-step).
    let refused = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/admin/machine?id={watched}"),
        )
        .await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("Suricata flagged"));
    let looked = server
        .get(
            &mut password_only,
            BOTTLESHIP,
            &format!("/admin/machine?id={watched}"),
        )
        .await;
    assert_eq!(looked.status, StatusCode::OK);
    let refused = server
        .get(&mut robin, BOTTLESHIP, "/admin/security?port=8989")
        .await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("ET scan"));

    // Intrusion alerts switched off (#301): no open-door summary and no
    // link to the Security page.
    set_features(&server, |on| on.security = false).await;
    let page = server
        .get(
            &mut sam,
            BOTTLESHIP,
            &format!("/admin/machine?id={watched}"),
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        !page.body.contains("/admin/security") && !page.body.contains("Suricata flagged"),
        "{}",
        page.body
    );
}

/// #126: a Co-Admin may add a place for alerts and test one, and the Admin
/// is told; changing which alerts a place gets, or removing it, is the
/// Admin's alone (unticking "a Co-Admin did something" would blind them).
#[tokio::test]
async fn only_the_admin_changes_or_removes_where_alerts_go() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let sam_session = {
        let token = sam
            .bottleship_cookie()
            .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
            .unwrap()
            .to_string();
        match server.auth.session_for_token(&token, now()).await.unwrap() {
            Some(bottleship::auth::Session::TwoStepAdmin(admin)) => admin.as_admin(),
            other => panic!("{other:?}"),
        }
    };
    server
        .auth
        .create_account(
            &sam_session,
            "Robin",
            "robins own long password",
            Role::Admin,
            now(),
        )
        .await
        .unwrap();
    let mut first = server.signed_in("Robin", "robins own long password").await;
    let chosen = server
        .post(
            &mut first,
            "/account/password",
            "current_password=robins+own+long+password&new_password=my+own+password&new_password_again=my+own+password",
        )
        .await;
    assert_eq!(chosen.location(), "/account?notice=password_changed");
    let mut robin = server.signed_in_two_step("Robin", "my own password").await;

    let added = server
        .post(
            &mut sam,
            "/admin/notifications/save",
            "do=add&address=mailto%3Asam%40example.com&kind=co_admin_action",
        )
        .await;
    assert_eq!(added.location(), "/admin/notifications?notice=added");
    let id: i64 = server
        .db
        .read(|db| {
            db.query_row("SELECT max(id) FROM alert_destinations", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();

    // Robin sees it, with no way to change or remove it.
    let page = server
        .get(&mut robin, BOTTLESHIP, "/admin/notifications")
        .await;
    assert!(page.body.contains("sam@example.com"), "{}", page.body);
    assert!(
        page.body
            .contains("Only the Admin can change or remove this place."),
        "{}",
        page.body
    );
    assert!(!page.body.contains(r#"value="remove""#), "{}", page.body);
    assert!(!page.body.contains(r#"value="kinds""#), "{}", page.body);

    // Posting anyway is refused, and nothing changes.
    for form in [
        format!("do=remove&id={id}"),
        format!("do=kinds&id={id}&kind=app_down"),
        format!("do=kinds&id={id}"),
    ] {
        let refused = server
            .post(&mut robin, "/admin/notifications/save", &form)
            .await;
        assert_eq!(
            refused.location(),
            "/admin/notifications?notice=owner_only",
            "{form}"
        );
    }
    let page = server
        .get(&mut sam, BOTTLESHIP, "/admin/notifications")
        .await;
    assert!(page.body.contains("sam@example.com"), "{}", page.body);
    let told_before: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM event_outbox WHERE kind = 'co_admin_action'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(told_before, 0, "a refused change tells no one");

    // Robin adds a place of their own: allowed, and Sam is told.
    let mine = server
        .post(
            &mut robin,
            "/admin/notifications/save",
            "do=add&address=mailto%3Arobin%40example.com&kind=app_down",
        )
        .await;
    assert_eq!(mine.location(), "/admin/notifications?notice=added");
    let told: Vec<String> = server
        .db
        .read(|db| {
            db.prepare("SELECT subject FROM event_outbox WHERE kind = 'co_admin_action'")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("Robin changed Alerts"), "{told:?}");

    // Sam still changes and removes it.
    let removed = server
        .post(
            &mut sam,
            "/admin/notifications/save",
            &format!("do=remove&id={id}"),
        )
        .await;
    assert_eq!(removed.location(), "/admin/notifications?notice=removed");
}

#[tokio::test]
async fn a_website_cant_take_bottleships_domain_or_an_apps_address() {
    // Step 48-0: websites are answered first, by exact address, so one at
    // Bottleship's domain or an app's address would hide it.
    let server = Server::new().await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO settings (key, value) VALUES ('caddy_domain', 'example.com');
                 INSERT INTO apps (name, address, created_at) VALUES ('Sonarr', 'tv.example.com', 0);",
            )
        })
        .await
        .unwrap();
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let kind = format!("multipart/form-data; boundary={BOUNDARY}");
    for (address, words) in [
        ("example.com", "own address. Choose a different one"),
        (
            "tv.example.com",
            "Another subdomain already uses that address",
        ),
    ] {
        let refused = server
            .send(
                &mut admin,
                Method::POST,
                BOTTLESHIP,
                "/admin/pages/subdomains/website/add",
                &[
                    ("sec-fetch-site", "same-origin"),
                    ("content-type", kind.as_str()),
                ],
                multipart(&[
                    Part::Text("address", address),
                    Part::File("site_file", "site.zip", &zip(&[("index.html", b"hi")])),
                ]),
            )
            .await;
        assert_eq!(
            refused.status,
            StatusCode::OK,
            "{address}: {}",
            refused.body
        );
        assert!(refused.body.contains(words), "{address}: {}", refused.body);
    }
    let kept: i64 = server
        .db
        .call(|db| db.query_row("SELECT COUNT(*) FROM sites", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(kept, 0);
}

#[tokio::test]
async fn bottleship_answers_at_its_own_names_even_where_a_subdomain_was_stored() {
    // #466: a Subdomain stored at what later became Bottleship's domain
    // (say the admin went online with the same name) must never answer in
    // Bottleship's place, or nobody could sign in online to fix it.
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut visitor = Browser::default();
    server
        .add_blog(&mut admin, &zip(&[("index.html", b"<h1>Blog</h1>")]))
        .await;
    assert_eq!(
        server.get(&mut visitor, BLOG, "/").await.body,
        "<h1>Blog</h1>"
    );
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('caddy_domain', 'blog.bottleship.lan')",
                [],
            )
        })
        .await
        .unwrap();
    let answered = server.get(&mut visitor, BLOG, "/").await;
    assert_ne!(answered.body, "<h1>Blog</h1>");
    // The Subdomains list says why it is never shown.
    let list = server
        .get(&mut admin, BOTTLESHIP, "/admin/pages/subdomains")
        .await;
    assert!(
        list.body
            .contains("Never shown: Bottleship&#39;s own address")
            || list.body.contains("Never shown: Bottleship's own address"),
        "{}",
        list.body
    );
}

/// #125: a Co-Admin never makes a new pairing code for, or removes, a
/// machine the Admin added (a new code lets another Ghostship take its
/// place, and with it the watcher's copy of the notification settings).
/// Their own machines, yes, and the Admin is told.
#[tokio::test]
async fn a_co_admin_cannot_repair_or_remove_the_admins_machine() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let sam_session = {
        let token = sam
            .bottleship_cookie()
            .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
            .unwrap()
            .to_string();
        match server.auth.session_for_token(&token, now()).await.unwrap() {
            Some(bottleship::auth::Session::TwoStepAdmin(admin)) => admin.as_admin(),
            other => panic!("{other:?}"),
        }
    };
    server
        .auth
        .create_account(
            &sam_session,
            "Robin",
            "robins own long password",
            Role::Admin,
            now(),
        )
        .await
        .unwrap();
    let mut first = server.signed_in("Robin", "robins own long password").await;
    let chosen = server
        .post(
            &mut first,
            "/account/password",
            "current_password=robins+own+long+password&new_password=my+own+password&new_password_again=my+own+password",
        )
        .await;
    assert_eq!(chosen.location(), "/account?notice=password_changed");
    let mut robin = server.signed_in_two_step("Robin", "my own password").await;

    for (browser, name, allow, own_user) in [
        (&mut sam, "Vault", "&allow=containers", false),
        (
            &mut robin,
            "Spare",
            "&allow=containers&allow=unit_control",
            true,
        ),
    ] {
        let added = server
            .post(
                browser,
                "/admin/machines",
                &format!("name={name}&address=https%3A%2F%2Fship.example.com{allow}"),
            )
            .await;
        assert_eq!(added.status, StatusCode::OK, "{}", added.body);
        // Three ways to run apps, each with its own steps (#520): root
        // Podman reads the quadlet folder, and needs a user and a rule of its
        // own only for what Ghostship can't do as root.
        for part in [
            "How do your apps run?",
            "sudo podman ps",
            "docker ps",
            "GHOSTSHIP_QUADLETS=/quadlets",
            "With Docker",
        ] {
            assert!(added.body.contains(part), "{part}: {}", added.body);
        }
        for (part, shown) in [
            ("User=0:0", !own_user),
            ("User=61500:61500", own_user),
            ("SocketGroup=ghostship", own_user),
        ] {
            assert_eq!(added.body.contains(part), shown, "{part}: {}", added.body);
        }
    }
    let id_of = |name: &'static str| {
        let db = server.db.clone();
        async move {
            db.read(move |db| {
                db.query_row("SELECT id FROM machines WHERE name = ?1", [name], |row| {
                    row.get::<_, String>(0)
                })
            })
            .await
            .unwrap()
        }
    };
    let (vault, spare) = (id_of("Vault").await, id_of("Spare").await);

    for (path, form) in [
        ("/admin/machines/code", format!("id={vault}")),
        ("/admin/machines/remove", format!("id={vault}")),
        // #211: containers, services and what it allows are the Admin's too.
        (
            "/admin/machines/action",
            format!("id={vault}&container=web&action=stop"),
        ),
        // #520: "Check again" on its container list is the Admin's too.
        ("/admin/machines/recheck", format!("id={vault}")),
        (
            "/admin/machines/unit",
            format!("id={vault}&unit=nginx.service&action=stop"),
        ),
        (
            "/admin/machines/allow",
            format!("id={vault}&allow=stats&code=123456"),
        ),
        // Updating its Ghostship, alone or among other hosts.
        ("/admin/machines/update-ghostship", format!("id={vault}")),
        // Words that would be signed with a passkey (#610) change nothing
        // either: the form itself is the same route.
        (
            "/admin/machines/allow",
            format!("id={vault}&allow=stats&signature=AAAA"),
        ),
        (
            "/admin/machines/limits",
            format!("id={vault}&disk_warning=70&disk_critical=80"),
        ),
        (
            "/admin/machines/reach",
            format!("id={vault}&reach=192.168.1.20"),
        ),
        // Naming or archiving a drive is the Admin's on the Admin's machine.
        (
            "/admin/machines/drive",
            format!("id={vault}&device=sda&model=X&archive=1"),
        ),
        (
            "/admin/machines/drive-limit",
            format!("id={vault}&device=sda&model=X&attribute=5&most=8&reason=Old"),
        ),
        // #208: the watcher is the Admin's choice, on any machine.
        ("/admin/machines/watcher", format!("id={spare}&on=1")),
    ] {
        let refused = server.post(&mut robin, path, &form).await;
        assert_eq!(
            refused.location(),
            "/admin/machines?notice=owner_only",
            "{path}"
        );
    }
    // The old logs address sends on to the container page's Logs tab, which refuses. The
    // page needs a paired machine that reported the container (an unpaired one only offers
    // pairing, to everyone), so the Admin's machine pairs and reports "web" first.
    let paired = vault.clone();
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE machines SET ghostship_key = randomblob(32), paired_at = ?2, last_seen = ?2,
                 allowed = 'containers,logs', containers = ?3 WHERE id = ?1",
                (
                    paired,
                    now(),
                    r#"[{"name":"web","image":"nginx","state":"running","status":"Up","health":null,"ports":[]}]"#,
                ),
            )
        })
        .await
        .unwrap();
    let moved = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/admin/machines/logs?id={vault}&container=web"),
        )
        .await;
    let tab = moved.location().to_owned();
    assert!(tab.contains("tab=logs"), "{tab}");
    let logs = server.get(&mut robin, BOTTLESHIP, &tab).await;
    assert!(
        logs.body.contains("Only the Admin can read the logs"),
        "{}",
        logs.body
    );
    // "Choose from a host" on Import (2026-12-25): neither in its list, nor a
    // file from it.
    let hosts = server
        .get(&mut robin, BOTTLESHIP, "/admin/import/known?for=stacks")
        .await;
    let (_, shown) = hosts.body.split_once("<main").unwrap();
    assert!(
        shown.contains("Files found on your hosts") && !shown.contains("Vault"),
        "{shown}"
    );
    let number = "0".repeat(32);
    let refused = server
        .post(
            &mut robin,
            "/admin/import/known",
            &format!("for=stacks&machine={vault}&file={number}"),
        )
        .await;
    assert!(
        refused
            .body
            .contains(bottleship::imports::words::HOST_NOT_YOURS),
        "{}",
        refused.body
    );
    // Back to unpaired, as the rest of this test expects.
    let unpaired = vault.clone();
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE machines SET ghostship_key = NULL, paired_at = NULL, last_seen = NULL,
                 allowed = '', containers = NULL WHERE id = ?1",
                [unpaired],
            )
        })
        .await
        .unwrap();
    let shown = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/admin/machine?id={vault}"),
        )
        .await;
    assert!(
        shown.body.contains("The Admin added this host"),
        "{}",
        shown.body
    );
    assert!(
        !shown.body.contains("/admin/machines/allow"),
        "{}",
        shown.body
    );
    assert!(
        !shown.body.contains("/admin/machines/watcher"),
        "{}",
        shown.body
    );
    // #624: the file for its host-only permissions neither.
    let file = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/admin/machines/file?id={vault}&word=console"),
        )
        .await;
    assert_eq!(file.location(), "/admin/machines?notice=owner_only");
    // On a machine of their own it shows, with no pairing code in it.
    let file = server
        .get(
            &mut robin,
            BOTTLESHIP,
            &format!("/admin/machines/file?id={spare}&word=system_logs&word=stats"),
        )
        .await;
    assert!(
        file.body.contains("/var/log/journal:/journal:ro"),
        "{}",
        file.body
    );
    assert!(!file.body.contains("GHOSTSHIP_PAIR_CODE"), "{}", file.body);
    // Which lines to leave out for readings only, as when it was added.
    assert!(
        file.body.contains("/run/user-bus, /quadlets, journal"),
        "{}",
        file.body
    );
    // Not connected: its passkeys can't be read, and the page says so.
    assert!(
        file.body.contains("GHOSTSHIP_PASSKEY line"),
        "{}",
        file.body
    );
    let codes: i64 = {
        let vault = vault.clone();
        server
            .db
            .read(move |db| {
                db.query_row(
                    "SELECT COUNT(*) FROM machine_codes WHERE machine_id = ?1",
                    [&vault],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap()
    };
    assert_eq!(codes, 1, "only the code it was added with");
    let page = server.get(&mut sam, BOTTLESHIP, "/admin/machines").await;
    assert!(page.body.contains("Vault"), "{}", page.body);

    // Robin's own machine: a new code and removing it are fine, and Sam is
    // told of both.
    let code = server
        .post(&mut robin, "/admin/machines/code", &format!("id={spare}"))
        .await;
    assert_eq!(code.status, StatusCode::OK, "{}", code.body);
    let removed = server
        .post(&mut robin, "/admin/machines/remove", &format!("id={spare}"))
        .await;
    assert_eq!(removed.location(), "/admin/machines?notice=removed");
    let told: Vec<String> = server
        .db
        .read(|db| {
            db.prepare(
                "SELECT subject FROM event_outbox WHERE kind = 'co_admin_action' ORDER BY rowid",
            )?
            .query_map([], |row| row.get(0))?
            .collect()
        })
        .await
        .unwrap();
    assert_eq!(
        told,
        vec![
            "Robin made a new pairing code for Spare".to_string(),
            "Robin removed the host Spare".to_string(),
        ]
    );

    // Sam still does both to Vault.
    let removed = server
        .post(&mut sam, "/admin/machines/remove", &format!("id={vault}"))
        .await;
    assert_eq!(removed.location(), "/admin/machines?notice=removed");
}

/// Stage 3: removing the last paired machine hides its pages again, and
/// Settings → Host settings says so once, and that nothing was deleted.
#[tokio::test]
async fn removing_the_last_paired_machine_says_nothing_was_deleted() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            for (id, name) in [("machine-0001", "Box one"), ("machine-0002", "Box two")] {
                db.execute(
                    "INSERT INTO machines (id, name, made_at, paired_at, ghostship_key, allowed)
                     VALUES (?1, ?2, 1, 1, randomblob(32), 'stats')",
                    (id, name),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let removed = server
        .post(&mut sam, "/admin/machines/remove", "id=machine-0001")
        .await;
    assert_eq!(removed.location(), "/admin/machines?notice=removed");
    let removed = server
        .post(&mut sam, "/admin/machines/remove", "id=machine-0002")
        .await;
    assert_eq!(removed.location(), "/admin/machines?notice=last_removed");
    let page = server
        .get(&mut sam, BOTTLESHIP, "/admin/machines?notice=last_removed")
        .await;
    assert!(
        page.body
            .contains("Host pages are hidden until a host is paired again. Nothing was deleted.")
    );
    assert!(page.body.contains("Manage your hosts and containers"));
    let home = server.get(&mut sam, BOTTLESHIP, "/").await;
    assert!(!home.body.contains("href=\"/machines\""));
}

/// #128: making an account or a token, changing someone's email and
/// forgetting the outside check all ask "Confirm it's you" when the sign-in
/// isn't fresh, and do nothing until it is answered.
#[tokio::test]
async fn high_impact_admin_changes_ask_confirm_its_you() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    // Signed in an hour ago, and not confirmed since.
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE sessions SET created_at = created_at - 3600, confirmed_at = NULL",
                [],
            )
        })
        .await
        .unwrap();
    let counts = |server: &Server| {
        let db = server.db.clone();
        async move {
            db.read(|db| {
                Ok((
                    db.query_row("SELECT COUNT(*) FROM accounts", [], |row| {
                        row.get::<_, i64>(0)
                    })?,
                    db.query_row("SELECT COUNT(*) FROM admin_tokens", [], |row| {
                        row.get::<_, i64>(0)
                    })?,
                ))
            })
            .await
            .unwrap()
        }
    };
    let before = counts(&server).await;
    for (path, form) in [
        (
            "/admin/users/new",
            "username=Kim&password=a+long+enough+password&role=member",
        ),
        ("/admin/users/email", "id=1&email=sam%40example.com"),
        ("/admin/tokens", "kind=program&program_name=Backup&days=30"),
        ("/admin/caddy/forget-check", ""),
    ] {
        let asked = server.post(&mut sam, path, form).await;
        assert_eq!(asked.status, StatusCode::OK, "{path}: {}", asked.body);
        assert!(
            asked.body.contains(r#"name="confirm_it_is_you""#),
            "{path}: {}",
            asked.body
        );
    }
    assert_eq!(counts(&server).await, before, "nothing was made");
}

/// #636, #637: with an old sign-in, everyday actions, the safer side of a
/// switch, and what a host's own code protects don't ask for the password.
/// The other side, and a host's permissions without a code, do.
#[tokio::test]
async fn everyday_and_safer_changes_do_not_ask_for_the_password() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE sessions SET created_at = created_at - 3600, confirmed_at = NULL",
                [],
            )
        })
        .await
        .unwrap();
    for (path, form, asks) in [
        (
            "/admin/machines/action",
            "id=x&container=web&action=restart",
            false,
        ),
        (
            "/admin/machines/unit",
            "id=x&unit=ssh.service&action=restart",
            false,
        ),
        (
            "/admin/network/wake",
            "mac=02:00:00:00:00:01&machine=x",
            false,
        ),
        ("/admin/machines/pod", "id=x&pod=web&action=restart", false),
        ("/admin/machines/pod", "id=x&pod=web&action=remove", true),
        ("/admin/notifications/save", "do=domain&on=1", false),
        (
            "/admin/notifications/save",
            "do=add&address=ntfy%3A%2F%2Fx",
            true,
        ),
        ("/admin/notifications/save", "do=remove&id=1", true),
        ("/admin/cloudflare/mode", "mode=off&caddy=caddy", false),
        ("/admin/cloudflare/mode", "mode=direct&caddy=caddy", true),
        (
            "/admin/cloudflare/online/address",
            "domain=example.com",
            true,
        ),
        (
            "/admin/cloudflare/online/way",
            "caddy=https%3A%2F%2Fcaddy",
            true,
        ),
        ("/admin/cloudflare/online/token", "token=x", true),
        ("/admin/cloudflare/online/trust", "address=127.0.0.1", true),
        ("/admin/cloudflare/online/go", "", true),
        (
            "/admin/caddy/strict-limits",
            "strict_account_limits=1",
            false,
        ),
        ("/admin/caddy/strict-limits", "", true),
        ("/admin/caddy/admin-home-only", "admin_home_only=1", false),
        ("/admin/caddy/admin-home-only", "", true),
        (
            "/admin/machines/allow",
            "id=x&allow=logs&code=123456",
            false,
        ),
        ("/admin/machines/allow", "id=x&allow=logs&code=", true),
        ("/admin/machines/allow", "id=x&allow=logs", true),
        (
            "/machines/system/change",
            "id=x&do=lock&on=robin&code=123456",
            false,
        ),
        ("/admin/machines/remove", "id=x", true),
        ("/admin/caddy/offline", "", false),
    ] {
        let answer = server.post(&mut sam, path, form).await;
        assert_eq!(
            answer.body.contains("confirm_it_is_you"),
            asks,
            "{path} {form}: {} {}",
            answer.status,
            answer.body
        );
        assert_ne!(answer.status, StatusCode::NOT_FOUND, "{path}");
    }
}

/// #177, #192, #193: Co-Admins run Bottleship, but the Admin's own outside
/// accounts are the Admin's: a Co-Admin can't set the backup passphrase or
/// download a backup (it opens every secret), change or forget the mail
/// service, or change anything on Cloudflare. The pages say so and offer no
/// form; the Admin still sees every form.
#[tokio::test]
async fn an_empty_cloudflare_token_is_a_mistake_not_a_removal() {
    // Design review 2 (#234): "leave it empty and save to remove" hid a
    // destructive action inside an ordinary Save.
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let empty = server
        .post(&mut sam, "/admin/cloudflare/token", "token=")
        .await;
    assert_eq!(empty.status, StatusCode::OK, "{}", empty.body);
    assert!(
        empty.body.contains("Paste a token first."),
        "{}",
        empty.body
    );
    // With no token saved, there is nothing to remove, so no Remove button.
    let page = server.get(&mut sam, BOTTLESHIP, "/admin/cloudflare").await;
    assert!(!page.body.contains("Remove token"), "{}", page.body);
    // The Remove button's form goes through as a removal.
    let removed = server
        .post(&mut sam, "/admin/cloudflare/token", "remove=1")
        .await;
    assert_ne!(removed.status, StatusCode::OK, "{}", removed.body);
}

#[tokio::test]
async fn a_co_admin_cant_use_the_admins_backups_mail_or_cloudflare() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO accounts (username, username_key, password_hash, role, rank, created_at)
                 SELECT 'Lee', 'lee', password_hash, 'admin', 'user', created_at
                   FROM accounts WHERE username = 'Sam'",
                [],
            )
        })
        .await
        .unwrap();
    let mut lee = server.signed_in_two_step("Lee", PASSWORD).await;

    let tries = [
        (
            "/admin/backups/passphrase",
            "passphrase=a+long+enough+one&passphrase_again=a+long+enough+one",
            "/admin/backups",
        ),
        (
            "/admin/backups/download",
            "website_files=no",
            "/admin/backups",
        ),
        (
            "/admin/mail",
            "preset=custom&host=mail.example.com&port=587&username=lee&password=x",
            "/admin/mail",
        ),
        ("/admin/mail/forget", "", "/admin/mail"),
        (
            "/admin/cloudflare/token",
            "token=lees-own-token",
            "/admin/cloudflare",
        ),
        ("/admin/cloudflare/check", "", "/admin/cloudflare"),
        (
            "/admin/cloudflare/mode",
            "mode=tunnel&caddy=https%3A%2F%2Felsewhere.example",
            "/admin/cloudflare",
        ),
        ("/admin/cloudflare/tunnel/show", "", "/admin/cloudflare"),
        (
            "/admin/cloudflare/online/address",
            "domain=lees.example.com",
            "/admin/cloudflare/online",
        ),
        (
            "/admin/cloudflare/online/way",
            "caddy=https%3A%2F%2Felsewhere.example",
            "/admin/cloudflare/online",
        ),
        (
            "/admin/cloudflare/online/token",
            "token=lees-own-token",
            "/admin/cloudflare/online",
        ),
        (
            "/admin/cloudflare/online/trust",
            "address=127.0.0.1",
            "/admin/cloudflare/online",
        ),
        ("/admin/cloudflare/tunnel/remove", "", "/admin/cloudflare"),
        (
            "/admin/cloudflare/publish",
            "name=new.example.com",
            "/admin/cloudflare",
        ),
        // #207: plugins and integrations can use the Admin's app keys.
        ("/admin/plugins/unsigned", "on=1", "/admin/plugins"),
        ("/admin/plugins/on", "key=anything", "/admin/plugins"),
        ("/admin/plugins/remove", "key=anything", "/admin/plugins"),
        ("/admin/plugins/library", "", "/admin/plugins"),
        (
            "/admin/integrations/switch",
            "key=sonarr&on=0",
            "/admin/integrations",
        ),
        // #210: who may sign in, and the Admin's Plex and Jellyfin.
        (
            "/admin/logins",
            "issuer=https%3A%2F%2Fid.example.com&client_id=x&secret=y&label=X",
            "/admin/logins",
        ),
        ("/admin/logins/remove", "provider=1", "/admin/logins"),
        ("/admin/plex/forget", "", "/admin/logins"),
        ("/admin/jellyfin/forget", "", "/admin/logins"),
        // #209: the proxy and its key.
        ("/admin/caddy/offline", "", "/admin/caddy"),
        (
            "/admin/caddy/admin-home-only",
            "admin_home_only=0",
            "/admin/caddy",
        ),
        ("/admin/caddy/new-key", "", "/admin/caddy"),
        ("/admin/caddy/other-proxies", "", "/admin/caddy"),
        ("/admin/caddy/front-proxy", "front_proxy=1", "/admin/caddy"),
    ];
    for (path, form, page) in tries {
        let refused = server.post(&mut lee, path, form).await;
        assert_eq!(
            refused.location(),
            format!("{page}?notice=owner_only"),
            "{path}: {}",
            refused.body
        );
    }
    // Nothing was saved.
    let (passphrase, cloudflare_token): (i64, i64) = server
        .db
        .read(|db| {
            Ok((
                db.query_row(
                    "SELECT COUNT(*) FROM backup_settings WHERE sealed_key IS NOT NULL",
                    [],
                    |row| row.get(0),
                )?,
                db.query_row(
                    "SELECT COUNT(*) FROM cloudflare WHERE token IS NOT NULL",
                    [],
                    |row| row.get(0),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!((passphrase, cloudflare_token), (0, 0));

    // The download form shows only once a passphrase is set, so the Admin
    // isn't offered it here either; the passphrase form is.
    for (page, form_action, admin_sees) in [
        ("/admin/backups", "/admin/backups/download", false),
        ("/admin/backups", "/admin/backups/passphrase", true),
        ("/admin/mail", "action=\"/admin/mail\"", true),
        ("/admin/cloudflare", "/admin/cloudflare/token", true),
        ("/admin/cloudflare", "/admin/cloudflare/mode", true),
    ] {
        let shown = server.get(&mut lee, BOTTLESHIP, page).await;
        assert_eq!(shown.status, StatusCode::OK, "{page}: {}", shown.body);
        assert!(
            shown.body.contains("Only the Admin can change this"),
            "{page}: {}",
            shown.body
        );
        assert!(!shown.body.contains(form_action), "{page}: {}", shown.body);
        let admins = server.get(&mut sam, BOTTLESHIP, page).await;
        assert_eq!(
            admins.body.contains(form_action),
            admin_sees,
            "{page}: {}",
            admins.body
        );
        assert!(!admins.body.contains("Only the Admin can change this"));
    }
    let notice = server
        .get(&mut lee, BOTTLESHIP, "/admin/mail?notice=owner_only")
        .await;
    assert!(notice.body.contains("Only the Admin can do that"));

    // The add forms don't offer a Co-Admin the Cloudflare box either: it
    // would publish with the Admin's account.
    server
        .db
        .call(|db| db.execute("UPDATE cloudflare SET mode = 'tunnel'", []))
        .await
        .unwrap();
    for kind in ["app", "website"] {
        let path = format!("/admin/pages/subdomains/new?kind={kind}");
        let form = server.get(&mut lee, BOTTLESHIP, &path).await;
        assert_eq!(form.status, StatusCode::OK, "{kind}: {}", form.body);
        assert!(!form.body.contains(r#"name="cloudflare""#), "{kind}");
        assert!(
            form.body.contains("Only the Admin can make the DNS record"),
            "{kind}: {}",
            form.body
        );
        let admins = server.get(&mut sam, BOTTLESHIP, &path).await;
        assert!(admins.body.contains(r#"name="cloudflare""#), "{kind}");
    }
}

/// #207-#212: the routes that turn a Co-Admin away with `owner_only` do not
/// turn the Admin away. Mirrors the Co-Admin table above. Left out because
/// they reach outside the test: the Cloudflare routes, saving the mail
/// service, adding a sign-in provider, the plugin library, and a new Caddy
/// key (which writes Caddy's real files).
#[tokio::test]
async fn the_admin_is_never_sent_to_owner_only_by_the_admin_only_routes() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    // Path, form, the status expected, and where it moves on to when known
    // from the handler (`None`: only that it is not owner_only or confirm).
    let tries: [(&str, &str, StatusCode, Option<&str>); 14] = [
        (
            "/admin/backups/passphrase",
            "passphrase=a+long+enough+one&passphrase_again=a+long+enough+one",
            StatusCode::SEE_OTHER,
            Some("/admin/backups?notice=passphrase_saved"),
        ),
        // The test has no backups folder, so it moves on with a notice; it
        // only has to get past the Admin check.
        (
            "/admin/backups/download",
            "website_files=no",
            StatusCode::SEE_OTHER,
            None,
        ),
        (
            "/admin/mail/forget",
            "",
            StatusCode::SEE_OTHER,
            Some("/admin/mail?notice=forgotten"),
        ),
        (
            "/admin/plugins/unsigned",
            "on=1",
            StatusCode::SEE_OTHER,
            Some("/admin/plugins?notice=unsigned_on#unsigned"),
        ),
        (
            "/admin/plugins/on",
            "key=anything",
            StatusCode::SEE_OTHER,
            Some("/admin/plugins?notice=on"),
        ),
        (
            "/admin/plugins/remove",
            "key=anything",
            StatusCode::SEE_OTHER,
            Some("/admin/plugins?notice=removed"),
        ),
        (
            "/admin/integrations/switch",
            "key=sonarr&on=0",
            StatusCode::SEE_OTHER,
            Some("/admin/integrations?notice=switched"),
        ),
        (
            "/admin/logins/remove",
            "provider=1",
            StatusCode::SEE_OTHER,
            Some("/admin/logins"),
        ),
        (
            "/admin/plex/forget",
            "",
            StatusCode::SEE_OTHER,
            Some("/admin/logins?notice=plex_forgotten#plex"),
        ),
        (
            "/admin/jellyfin/forget",
            "",
            StatusCode::SEE_OTHER,
            Some("/admin/logins?notice=jellyfin_forgotten#jellyfin"),
        ),
        // Going offline answers with its own "back on the home network"
        // page, not a redirect.
        ("/admin/caddy/offline", "", StatusCode::OK, None),
        (
            "/admin/caddy/admin-home-only",
            "admin_home_only=0",
            StatusCode::SEE_OTHER,
            None,
        ),
        ("/admin/caddy/other-proxies", "", StatusCode::OK, None),
        (
            "/admin/caddy/front-proxy",
            "front_proxy=1",
            StatusCode::SEE_OTHER,
            Some("/admin/caddy?tab=checks#edge-heading"),
        ),
    ];
    for (path, form, status, exact) in tries {
        let answer = server.post(&mut sam, path, form).await;
        assert_eq!(answer.status, status, "{path}: {}", answer.body);
        if status == StatusCode::SEE_OTHER {
            let moved_to = answer.location();
            assert!(
                !moved_to.contains("owner_only") && !moved_to.contains("confirm"),
                "{path} sent the Admin to {moved_to}"
            );
            if let Some(exact) = exact {
                assert_eq!(moved_to, exact, "{path}");
            }
        } else {
            assert!(
                !answer.body.contains("Only the Admin can do that"),
                "{path}: {}",
                answer.body
            );
        }
    }
}

#[tokio::test]
async fn security_with_nothing_yet_keeps_its_port_filter_and_way_back() {
    // Review of #239: a port view of an empty page isn't "nothing yet".
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let filtered = server
        .get(&mut sam, BOTTLESHIP, "/admin/security?port=8989")
        .await;
    assert_eq!(filtered.status, StatusCode::OK);
    assert!(
        filtered.body.contains("Only alerts to port 8989."),
        "{}",
        filtered.body
    );
    assert!(
        filtered.body.contains("Show every port"),
        "{}",
        filtered.body
    );
    let bad = server
        .get(&mut sam, BOTTLESHIP, "/admin/security?port=80x")
        .await;
    assert!(bad.body.contains("number from 1 to 65535"), "{}", bad.body);
}

// ----- optional features (#301) ---------------------------------------------

/// Changes some of the four switches (the tests start with all on).
async fn set_features(server: &Server, change: impl FnOnce(&mut bottleship::features::Features)) {
    let mut on = bottleship::features::Features::ALL;
    change(&mut on);
    server.db.call(move |db| on.write(db)).await.unwrap();
}

#[tokio::test]
async fn the_optional_features_page_is_for_two_step_admins_and_logs_one_line() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut password_only = server.password_only_admin(&mut sam).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;

    // The switches live on General now; the old address leads there (#524).
    let old = server.get(&mut sam, BOTTLESHIP, "/admin/features").await;
    assert_eq!(old.location(), "/admin/settings#extras");
    let page = server.get(&mut sam, BOTTLESHIP, "/admin/settings").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    for words in [
        "Intrusion alerts",
        "Prometheus metrics",
        "Publish from Git",
        "Contact forms",
    ] {
        assert!(page.body.contains(words), "{words}");
    }
    assert!(
        !page.body.contains("href=\"/admin/features\""),
        "not in the menu any more"
    );
    // A password-only admin sees the switches locked, with the reason.
    let locked = server
        .get(&mut password_only, BOTTLESHIP, "/admin/settings")
        .await;
    assert!(
        locked.body.contains("needs a two-step sign-in")
            && locked.body.contains("Intrusion alerts"),
        "{}",
        locked.body
    );
    for who in [&mut robin, &mut password_only] {
        let refused = server.get(who, BOTTLESHIP, "/admin/features").await;
        assert_ne!(refused.status, StatusCode::OK);
        let refused = server
            .post(
                who,
                "/admin/features",
                "security=1&metrics=1&git=1&contact=1",
            )
            .await;
        assert!(
            !refused.moves_on() || refused.location() != "/admin/settings?notice=saved#extras",
            "{}",
            refused.body
        );
    }
    let still = server
        .db
        .read(bottleship::features::Features::read)
        .await
        .unwrap();
    assert_eq!(still, bottleship::features::Features::ALL);

    // Only metrics ticked.
    let saved = server.post(&mut sam, "/admin/features", "metrics=1").await;
    assert_eq!(
        saved.location(),
        "/admin/settings?notice=saved#extras",
        "{}",
        saved.body
    );
    let on = server
        .db
        .read(bottleship::features::Features::read)
        .await
        .unwrap();
    assert_eq!(
        on,
        bottleship::features::Features {
            security: false,
            metrics: true,
            git: false,
            contact: false,
            visits: false,
        }
    );
    // Saving the same again logs nothing more.
    server.post(&mut sam, "/admin/features", "metrics=1").await;
    let lines: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity WHERE subject = 'optional features'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(lines, 1);
    let log = server.get(&mut sam, BOTTLESHIP, "/admin/activity").await;
    assert!(log.body.contains("Changed a setting"), "{}", log.body);
    // Off: no menu entry for the Security page or the Inbox.
    let home = server.get(&mut sam, BOTTLESHIP, "/admin").await;
    assert!(!home.body.contains("href=\"/admin/security\""));
    assert!(!home.body.contains("href=\"/admin/messages\""));
}

#[tokio::test]
async fn a_co_admins_change_to_the_optional_features_tells_the_admin() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let sam_session = {
        let token = sam
            .bottleship_cookie()
            .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
            .unwrap()
            .to_string();
        match server.auth.session_for_token(&token, now()).await.unwrap() {
            Some(bottleship::auth::Session::TwoStepAdmin(admin)) => admin.as_admin(),
            other => panic!("{other:?}"),
        }
    };
    server
        .auth
        .create_account(
            &sam_session,
            "Kit",
            PASSWORD,
            bottleship::auth::Role::Admin,
            now(),
        )
        .await
        .unwrap();
    // Kit chooses an own password first, as a new account does.
    let mut first = server.signed_in("Kit", PASSWORD).await;
    let chosen = server
        .post(
            &mut first,
            "/account/password",
            "current_password=correct+horse+battery&new_password=my+own+password&new_password_again=my+own+password",
        )
        .await;
    assert_eq!(chosen.location(), "/account?notice=password_changed");
    let mut kit = server.signed_in_two_step("Kit", "my own password").await;
    let saved = server.post(&mut kit, "/admin/features", "git=1").await;
    assert_eq!(
        saved.location(),
        "/admin/settings?notice=saved#extras",
        "{}",
        saved.body
    );
    let told: Vec<String> = server
        .db
        .read(|db| {
            db.prepare("SELECT subject FROM event_outbox WHERE kind = 'co_admin_action'")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()
        })
        .await
        .unwrap();
    assert_eq!(
        told,
        ["Kit changed Optional features. See the activity log."],
        "told"
    );
    // Sam's own change tells nobody.
    server
        .post(&mut sam, "/admin/features", "git=1&metrics=1")
        .await;
    let again: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM event_outbox WHERE kind = 'co_admin_action'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(again, 1);
}

#[tokio::test]
async fn forgejo_for_reports_is_connected_only_by_the_admin_and_checks_the_address() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;
    // Not connected: the page says so and offers the form to the Admin.
    let page = server.get(&mut sam, BOTTLESHIP, "/admin/reports").await;
    assert!(
        page.body.contains("Not connected") && page.body.contains("name=\"repository\""),
        "{}",
        page.body
    );
    // A bad address, a plain http address that isn't at home: told why, nothing saved.
    for (form, notice) in [
        ("repository=not+an+address&token=x", "forge_bad_address"),
        (
            "repository=http%3A%2F%2Fgit.example.com%2Fclub%2Fhelp&token=x",
            "forge_needs_https",
        ),
    ] {
        let sent = server
            .post(&mut sam, "/admin/reports/forge/connect", form)
            .await;
        assert_eq!(
            sent.location(),
            format!("/admin/reports?notice={notice}#report-forge"),
            "{}",
            sent.body
        );
    }
    let kept: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM report_forge", [], |r| r.get(0)))
        .await
        .unwrap();
    assert_eq!(kept, 0);
    // A member can't use any of it.
    for path in [
        "/admin/reports/forge/connect",
        "/admin/reports/forge/choices",
        "/admin/reports/forge/disconnect",
        "/admin/reports/forge/send",
    ] {
        let refused = server
            .post(
                &mut robin,
                path,
                "repository=https%3A%2F%2Fgit.example.com%2Fa%2Fb&token=x",
            )
            .await;
        assert_ne!(refused.status, StatusCode::SEE_OTHER, "{path}");
    }
    // Sending with nothing connected says so.
    let sent = server
        .post(&mut sam, "/admin/reports/forge/send", "id=1")
        .await;
    assert_eq!(
        sent.location(),
        "/admin/reports?notice=forge_not_connected#report-forge"
    );
}

#[tokio::test]
async fn with_intrusion_alerts_off_the_security_page_is_hidden() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;
    set_features(&server, |on| on.security = false).await;

    let page = server.get(&mut sam, BOTTLESHIP, "/admin/security").await;
    assert!(page.body.contains("This is switched off."), "{}", page.body);
    assert!(
        page.body.contains("href=\"/admin/settings#extras\""),
        "{}",
        page.body
    );
    for (path, form) in [
        ("/admin/security/floor", "floor=everything"),
        ("/admin/security/unmute", "id=1"),
    ] {
        let refused = server.post(&mut sam, path, form).await;
        assert!(refused.body.contains("This is switched off."), "{path}");
    }
    // A member is refused as on every other admin page.
    let not_found = server.get(&mut robin, BOTTLESHIP, "/admin/security").await;
    let other = server.get(&mut robin, BOTTLESHIP, "/admin/users").await;
    assert_ne!(not_found.status, StatusCode::OK);
    assert_eq!(not_found.status, other.status, "{}", not_found.body);
    assert!(!not_found.body.contains("This is switched off."));
    // Not in the menu, the Settings home or search.
    let home = server.get(&mut sam, BOTTLESHIP, "/admin").await;
    assert!(!home.body.contains("href=\"/admin/security\""));
    // The three kinds are not offered on the Notifications page.
    let alerts = server
        .get(&mut sam, BOTTLESHIP, "/admin/notifications")
        .await;
    assert_eq!(alerts.status, StatusCode::OK, "{}", alerts.body);
    assert!(!alerts.body.contains("Suricata flags a security alert"));
    assert!(!alerts.body.contains("Suricata stops reporting"));
    assert!(!alerts.body.contains("Suricata reports again"));
    // On again: all there.
    set_features(&server, |_| {}).await;
    let page = server.get(&mut sam, BOTTLESHIP, "/admin/security").await;
    assert!(!page.body.contains("This is switched off."));
    let alerts = server
        .get(&mut sam, BOTTLESHIP, "/admin/notifications")
        .await;
    assert!(alerts.body.contains("Suricata flags a security alert"));
}

#[tokio::test]
async fn with_metrics_off_metrics_is_not_found_whatever_the_token() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let made = server
        .post(&mut sam, "/admin/uptime/metrics/make", "name=Prometheus")
        .await;
    let start = made.body.find("bsm_").expect("the token is shown");
    let token: String = made.body[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "_-".contains(*c))
        .collect();
    set_features(&server, |on| on.metrics = false).await;
    let bearer = format!("Bearer {token}");
    for headers in [vec![("authorization", bearer.as_str())], vec![]] {
        let answer = server
            .send(
                &mut Browser::default(),
                Method::GET,
                BOTTLESHIP,
                "/metrics",
                &headers,
                Vec::new(),
            )
            .await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
    }
    let page = server.get(&mut sam, BOTTLESHIP, "/admin/uptime").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("/admin/uptime/metrics/make"));
    let refused = server
        .post(&mut sam, "/admin/uptime/metrics/make", "name=Other")
        .await;
    assert!(refused.body.contains("This is switched off."));
    // The token is kept, and works again once it is on.
    set_features(&server, |_| {}).await;
    let answer = server
        .send(
            &mut Browser::default(),
            Method::GET,
            BOTTLESHIP,
            "/metrics",
            &[("authorization", bearer.as_str())],
            Vec::new(),
        )
        .await;
    assert_eq!(answer.status, StatusCode::OK);
}

#[tokio::test]
async fn with_git_off_the_webhook_is_refused_like_no_source_and_uploads_still_work() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let blog = server
        .add_site(&mut sam, "blog.lan", b"<h1>first</h1>")
        .await;
    set_features(&server, |on| on.git = false).await;

    let saved = server
        .post(
            &mut sam,
            "/admin/pages/subdomains/website/git",
            &format!("id={blog}&git_kind=forgejo&repository=https%3A%2F%2Fgit.example.com%2Fsam%2Fblog&branch=main"),
        )
        .await;
    assert!(
        saved.body.contains("This is switched off."),
        "{}",
        saved.body
    );
    let none: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM git_sources", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(none, 0);
    let refused = hook(&server, &blog, &[("x-forgejo-signature", "00")], b"{}").await;
    let no_source = hook(&server, "9999", &[("x-forgejo-signature", "00")], b"{}").await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    assert_eq!(refused.status, no_source.status);
    assert_eq!(refused.body, no_source.body);
    // An upload token for the website still can be made (upload tokens are
    // not a Git feature).
    let token = server
        .post(
            &mut sam,
            "/admin/tokens",
            &format!("name=CI&site={blog}&days="),
        )
        .await;
    assert_eq!(token.status, StatusCode::OK, "{}", token.body);
}

#[tokio::test]
async fn with_contact_forms_off_the_mark_draws_nothing_and_post_contact_is_not_found() {
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin", None).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO pages (title, slug, body, position, visibility, created_at, updated_at)
                 VALUES ('Hello', 'hello', 'Hi' || char(10) || '{{contact form}}', 9, 'everyone', 0, 0)",
                [],
            )
        })
        .await
        .unwrap();
    let shown = server
        .get(&mut Browser::default(), BOTTLESHIP, "/p/hello")
        .await;
    assert!(shown.body.contains("contact-form"), "{}", shown.body);
    set_features(&server, |on| on.contact = false).await;
    let shown = server
        .get(&mut Browser::default(), BOTTLESHIP, "/p/hello")
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert!(!shown.body.contains("contact-form"), "{}", shown.body);
    assert!(!shown.body.contains("{{contact form}}"), "{}", shown.body);
    let posted = server
        .post(&mut Browser::default(), "/contact", "page=1&body=hello")
        .await;
    assert_eq!(posted.status, StatusCode::NOT_FOUND, "{}", posted.body);
    let inbox = server.get(&mut sam, BOTTLESHIP, "/admin/messages").await;
    assert!(
        inbox.body.contains("This is switched off."),
        "{}",
        inbox.body
    );
    let hidden = server.get(&mut robin, BOTTLESHIP, "/admin/messages").await;
    let other = server.get(&mut robin, BOTTLESHIP, "/admin/users").await;
    assert_ne!(hidden.status, StatusCode::OK);
    assert_eq!(hidden.status, other.status, "{}", hidden.body);
    assert!(!hidden.body.contains("This is switched off."));
    let home = server.get(&mut sam, BOTTLESHIP, "/admin").await;
    assert!(!home.body.contains("href=\"/admin/messages\""));
}

/// #315: when a member's time runs out, a private website's pass stops
/// working at once, with no job run; more time opens it again.
#[tokio::test]
async fn an_ended_members_pass_to_a_private_website_stops_at_once() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.get(&mut admin, BOTTLESHIP, "/admin").await;
    let blog = server
        .add_site(&mut admin, "blog.bottleship.lan", b"members")
        .await;
    server.set_access(&mut admin, &blog, "signed_in").await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    assert_eq!(server.open_private(&mut robin, BLOG).await.body, "members");
    // With the pass, the site opens straight away.
    assert_eq!(
        server.get(&mut robin, BLOG, "/").await.status,
        StatusCode::OK
    );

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
    // The very next request: the pass is no good.
    let shut = server.get(&mut robin, BLOG, "/").await;
    assert_eq!(shut.status, StatusCode::SEE_OTHER, "{}", shut.body);
    assert_ne!(server.open_private(&mut robin, BLOG).await.body, "members");

    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET access_until = NULL WHERE username = 'Robin'",
                [],
            )
        })
        .await
        .unwrap();
    // The old sessions are gone: Robin signs in again and is let in.
    let mut again = server.signed_in("Robin", "my own password").await;
    assert_eq!(server.open_private(&mut again, BLOG).await.body, "members");
}

/// A board's columns can be changed on Board settings; every item moves to
/// fit, nothing overlaps or falls off the side (a real Homarr board, part 2).
#[tokio::test]
async fn a_boards_columns_change_and_every_item_still_fits() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Wide").await;
    for index in 0..8 {
        let form = format!("kind=note&title=N{index}&body=x&width=2&height=1&access=same");
        add_tile(&server, &mut admin, &board, &form).await;
    }
    let places = || {
        let db = server.db.clone();
        async move {
            db.call(|db| {
                db.prepare(
                    "SELECT p.x, p.y, p.w, p.h, l.columns FROM board_item_places p
                     JOIN board_layouts l ON l.id = p.layout_id AND l.role = 'base'",
                )?
                .query_map([], |row| {
                    Ok((
                        row.get::<_, u16>(0)?,
                        row.get::<_, u16>(1)?,
                        row.get::<_, u16>(2)?,
                        row.get::<_, u16>(3)?,
                        row.get::<_, u16>(4)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()
            })
            .await
            .unwrap()
        }
    };
    let layout: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM board_layouts WHERE role = 'base'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/board/settings?id={board}"),
        )
        .await;
    assert!(
        page.body.contains(&format!("name=\"columns-{layout}\"")),
        "{}",
        page.body
    );

    for columns in [24, 4] {
        let saved = server
            .post(
                &mut admin,
                "/admin/board/columns",
                &format!("id={board}&columns-{layout}={columns}"),
            )
            .await;
        assert!(
            saved.location().contains("notice=columns_saved"),
            "{columns}: {}",
            saved.body
        );
        let now = places().await;
        assert_eq!(now.len(), 8);
        for (i, a) in now.iter().enumerate() {
            assert_eq!(a.4, columns);
            assert!(a.0 + a.2 <= columns, "off the side: {a:?}");
            for b in &now[i + 1..] {
                let apart =
                    a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1;
                assert!(apart, "overlap at {columns}: {a:?} {b:?}");
            }
        }
    }
    // Outside the range: refused, nothing changed.
    let refused = server
        .post(
            &mut admin,
            "/admin/board/columns",
            &format!("id={board}&columns-{layout}=40"),
        )
        .await;
    assert!(refused.location().contains("notice=columns_refused"));
    assert!(places().await.iter().all(|place| place.4 == 4));
    // A member can't.
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let theirs = server
        .post(
            &mut robin,
            "/admin/board/columns",
            &format!("id={board}&columns-{layout}=12"),
        )
        .await;
    assert_ne!(theirs.status, StatusCode::SEE_OTHER);
    assert!(places().await.iter().all(|place| place.4 == 4));
}

/// Widget faces, part 4: a line's picture is served from memory, only to a
/// visitor who may see the item, only while the item draws the rich face,
/// and only for a key among its lines. The app's path never reaches a page.
#[tokio::test]
async fn line_pictures_go_only_to_who_may_see_the_item_and_never_name_the_path() {
    use bottleship::boards::line_pictures;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    open_to_members(&server, &mut admin, &board).await;
    let path = "/Items/0123abcd/Images/Primary?fillHeight=144&quality=80";
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_connections (id, name, kind, address, created_at)
                 VALUES (1, 'Films', 'jellyfin', 'http://jf.lan', 0)",
                [],
            )?;
            db.execute(
                "INSERT INTO connection_reads (connection_id, kind, address, result, fetched_at)
                 VALUES (1, 'jellyfin', 'http://jf.lan', ?1, 0)",
                [serde_json::json!({"lines": [
                    {"main": "Test Pattern", "sub": "robin", "picture": path},
                    {"main": "No poster", "sub": ""},
                ]})
                .to_string()],
            )?;
            Ok::<(), rusqlite::Error>(())
        })
        .await
        .unwrap();
    let tile = add_item(&server, &mut admin, &board, "mediaserver").await;
    let save =
        |face: &str| format!("id={tile}&title=Now&o_maximum=10&o_connections=1&o_face={face}");
    let saved = server
        .post(&mut admin, "/admin/board/item", &save("rich"))
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    // A picture Bottleship fetched while reading, in memory.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(96u32.to_be_bytes());
    png.extend(144u32.to_be_bytes());
    png.extend([8, 2, 0, 0, 0]);
    line_pictures::keep(
        (1, "http://jf.lan".into(), path.into()),
        "image/png",
        png.clone(),
        bottleship::web::now(),
    );
    let key = line_pictures::key(1, "http://jf.lan", path);
    let address = format!("/dashboard/line-picture?id={board}&tile={tile}&p={key}");

    let page = server
        .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    assert!(page.body.contains("widget-rich"), "{}", page.body);
    assert!(
        page.body.contains(&address.replace('&', "&amp;")),
        "{}",
        page.body
    );
    assert!(
        !page.body.contains("/Items/0123abcd"),
        "the app's path stays on the server"
    );
    let status = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard/status?id={board}"),
        )
        .await;
    assert!(!status.body.contains("/Items/0123abcd"), "{}", status.body);

    let picture = server.get(&mut admin, BOTTLESHIP, &address).await;
    assert_eq!(picture.status, StatusCode::OK);
    assert_eq!(picture.headers["content-type"], "image/png");
    assert_eq!(picture.headers["content-security-policy"], "sandbox");
    assert_eq!(picture.headers["x-content-type-options"], "nosniff");
    assert!(
        picture.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("private")
    );

    // A Jellyfin item is for admins: a member, and a visitor, get nothing.
    let mut stranger = Browser::default();
    for browser in [&mut robin, &mut stranger] {
        let refused = server.get(browser, BOTTLESHIP, &address).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND);
    }
    // A key that isn't one of its lines', a made-up one, another item's.
    for wrong in [
        format!(
            "/dashboard/line-picture?id={board}&tile={tile}&p={}",
            line_pictures::key(1, "http://jf.lan", "/other")
        ),
        format!("/dashboard/line-picture?id={board}&tile={tile}&p=../../etc"),
        format!("/dashboard/line-picture?id={board}&tile=999999&p={key}"),
    ] {
        let refused = server.get(&mut admin, BOTTLESHIP, &wrong).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{wrong}");
    }
    // A list draws no pictures, so none is served.
    server
        .post(&mut admin, "/admin/board/item", &save("list"))
        .await;
    let refused = server.get(&mut admin, BOTTLESHIP, &address).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
}

/// GeoMetrikks part 3: the Visitor map's Map look draws the world with each
/// country shaded by its requests, the countries' table below, and only
/// codes the map knows; still admins only.
#[tokio::test]
async fn the_visitor_map_draws_countries_shaded_and_a_table_for_the_numbers() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    open_to_members(&server, &mut admin, &board).await;
    let country = |name: &str, code: &str, hits: u64| {
        serde_json::json!({"main": name, "sub": format!("{hits} requests"), "code": code,
            "cells": [["Requests", hits.to_string()], ["Errors", "0"], ["Visitors", "1"]]})
    };
    let lines = serde_json::json!({"lines": [
        {"main": "80", "sub": "Requests", "look": "number"},
        country("United States", "US", 40),
        country("Australia", "AU", 16),
        country("San Marino", "SM", 8),
        country("Nowhere", "ZZ", 5),
        {"main": "<script>x</script>", "sub": "", "code": "<b>", "cells": [["Requests", "3"]]},
    ]})
    .to_string();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_connections (id, name, kind, address, created_at)
                 VALUES (1, 'Geo', 'geometrikks', 'http://geo.lan:8000', 0)",
                [],
            )?;
            db.execute(
                "INSERT INTO connection_reads (connection_id, kind, address, view, result, fetched_at)
                 VALUES (1, 'geometrikks', 'http://geo.lan:8000', 'visitors_24h', ?1, 0)",
                [lines],
            )?;
            Ok::<(), rusqlite::Error>(())
        })
        .await
        .unwrap();
    let tile = add_item(&server, &mut admin, &board, "visitormap").await;
    let saved = server
        .post(
            &mut admin,
            "/admin/board/item",
            &format!(
                "id={tile}&title=Visitors&o_connections=1&o_window=day&o_maximum=10&o_face=map"
            ),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    let page = server
        .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    if let Ok(out) = std::env::var("BOTTLESHIP_PAGE_OUT") {
        let _ = std::fs::write(out, &page.body);
    }
    assert!(page.body.contains("class=\"visitor-map\""), "{}", page.body);
    assert!(
        page.body.contains("class=\"visitor-shade-5\""),
        "the busiest"
    );
    assert!(page.body.contains("<title>United States: 40</title>"));
    assert!(page.body.contains("<title>Australia: 16</title>"));
    // San Marino is too small for the map, ZZ isn't a country it has, and a
    // made-up code is never drawn; all are still in the table.
    assert!(!page.body.contains("Nowhere: 5"));
    assert!(!page.body.contains("<b>"));
    assert!(!page.body.contains("<script>x"));
    for name in ["San Marino", "Nowhere", "&lt;script&gt;x&lt;/script&gt;"] {
        assert!(page.body.contains(name), "{name}");
    }
    assert!(
        page.body.contains("widget-table"),
        "the numbers as a table too"
    );
    // GeoMetrikks is private: a member doesn't get the item.
    let theirs = server
        .get(&mut robin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    assert!(!theirs.body.contains("visitor-map"));
}

/// #261: Homarr's other tabs and its containers come over as tabs and
/// containers, each item in its own, placed where it was.
#[tokio::test]
async fn homarr_tabs_and_containers_come_over() {
    let _turn = HOMARR_IMPORTS.lock().await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let bytes = homarr_database(
        r#"INSERT INTO section (id, board_id, kind, x_offset, y_offset, name, options) VALUES
               ('s6', 'b1', 'empty', 0, 1, 'Media', '{"json": {}}'),
               ('s7', 'b1', 'container', NULL, NULL, NULL,
                '{"json": {"title": "Downloads", "collapsible": true}}');
           INSERT INTO section_layout VALUES
               ('s7', 'l2', 's2', 10, 0, 6, 3), ('s7', 'l1', 's2', 0, 5, 3, 2);
           INSERT INTO item (id, board_id, kind, options) VALUES
               ('i5', 'b1', 'clock', '{"json": {}}'), ('i6', 'b1', 'clock', '{"json": {}}');
           INSERT INTO item_layout VALUES
               ('i5', 's7', 'l2', 1, 1, 2, 1), ('i5', 's7', 'l1', 0, 0, 1, 1),
               ('i6', 's6', 'l2', 0, 0, 2, 2), ('i6', 's6', 'l1', 0, 0, 1, 1);"#,
    );
    let page = upload_homarr(&server, &mut admin, &bytes).await;
    let form = format!("ticket={}&board=0", ticket(&page.body));
    let done = server
        .post(&mut admin, "/admin/dashboards/import/homarr", &form)
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let rows = |sql: &'static str| {
        let db = server.db.clone();
        async move {
            db.call(move |db| {
                let mut statement = db.prepare(sql)?;
                let found: Vec<String> = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<_, _>>()?;
                Ok::<_, rusqlite::Error>(found)
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(
        rows("SELECT kind || ':' || name || ':' || options FROM board_sections ORDER BY position")
            .await,
        [
            "tab:Home:{}".to_string(),
            "tab:Media:{}".to_string(),
            "container:Downloads:{\"collapsible\":true,\"showLabel\":true}".to_string(),
        ]
    );
    // The container sits where it was in the first tab: one rail column in.
    assert_eq!(
        rows(
            "SELECT p.x || ',' || p.y || ',' || p.w || ',' || p.h || ':' || t.name
             FROM board_section_places p JOIN board_sections t ON t.id = p.parent_id
             JOIN board_layouts l ON l.id = p.layout_id AND l.role = 'base'"
        )
        .await,
        ["11,0,6,3:Home".to_string()]
    );
    // Each clock in its own tab or container, where it was.
    let mut placed = rows(
        "SELECT s.kind || ':' || s.name || ':' || p.x || ',' || p.y FROM board_item_places p
         JOIN board_sections s ON s.id = p.section_id
         JOIN board_layouts l ON l.id = p.layout_id AND l.role = 'base'
         JOIN tiles t ON t.id = p.tile_id WHERE t.kind = 'clock'",
    )
    .await;
    placed.sort();
    assert_eq!(
        placed,
        [
            "container:Downloads:1,1".to_string(),
            "tab:Media:1,0".to_string()
        ]
    );
    // The board draws, and edit mode starts, with both.
    let board: i64 = server
        .db
        .call(|db| db.query_row("SELECT id FROM dashboards", [], |row| row.get(0)))
        .await
        .unwrap();
    let edit = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/dashboard?id={board}&edit=1"),
        )
        .await;
    assert_eq!(edit.status, StatusCode::OK);
    let state = board_state(&edit.body);
    assert_eq!(state["tabs"].as_array().unwrap().len(), 2);
    assert_eq!(state["containers"].as_array().unwrap().len(), 1);
}

/// #116 (Homarr batch, never merged before): an app item with no picture
/// shows its first letter on its colour, never an empty card; a link item
/// keeps no picture.
#[tokio::test]
async fn an_app_item_with_no_picture_shows_its_letter() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    for form in [
        "kind=app&title=Pantry&address=http%3A%2F%2Fpantry.lan&width=1&height=1&access=same",
        "kind=link&title=Zebra&address=https%3A%2F%2Fzebra.lan&width=1&height=1&access=same",
    ] {
        let added = add_tile(&server, &mut admin, &board, form).await;
        assert!(added.location().ends_with("notice=tile_added"), "{form}");
    }
    let page = server
        .get(&mut admin, BOTTLESHIP, &format!("/dashboard?id={board}"))
        .await;
    assert!(
        page.body.contains("class=\"item-icon letter-icon tint-"),
        "{}",
        page.body
    );
    assert!(page.body.contains(">P</span>"), "{}", page.body);
    assert!(!page.body.contains(">Z</span>"), "a link keeps no letter");
}

/// #396: on a board shared with members, admins see who is watching and on
/// what; a member's page, and its refresh, have neither.
#[tokio::test]
async fn who_is_watching_reaches_admins_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    open_to_members(&server, &mut admin, &board).await;
    let line = bottleship::widgets::Line::new("Test Pattern", "kimberly · Hallway TV · 25%", None)
        .with_cells(vec![
            bottleship::widgets::Cell {
                label: "User".into(),
                text: "kimberly".into(),
            },
            bottleship::widgets::Cell {
                label: "Player".into(),
                text: "Hallway TV".into(),
            },
            bottleship::widgets::Cell {
                label: "Progress".into(),
                text: "25%".into(),
            },
        ])
        .shared_as(None, "25%", vec![0, 1]);
    let stored = bottleship::widgets::to_stored_up_to(&[line], 10);
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_connections (id, name, kind, address, created_at)
                 VALUES (1, 'Films', 'jellyfin', 'http://jf.lan', 0)",
                [],
            )?;
            db.execute(
                "INSERT INTO connection_reads (connection_id, kind, address, result, fetched_at)
                 VALUES (1, 'jellyfin', 'http://jf.lan', ?1, 0)",
                [stored],
            )?;
            Ok::<(), rusqlite::Error>(())
        })
        .await
        .unwrap();
    let tile = add_item(&server, &mut admin, &board, "mediaserver").await;
    for face in ["list", "table"] {
        let saved = server
            .post(
                &mut admin,
                "/admin/board/item",
                &format!("id={tile}&title=Now&o_maximum=10&o_connections=1&o_face={face}"),
            )
            .await;
        assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
        // The item starts admins-only; the admin opens it to members.
        let id: i64 = tile.parse().unwrap();
        server
            .db
            .call(move |db| db.execute("UPDATE tiles SET visibility = 'same' WHERE id = ?1", [id]))
            .await
            .unwrap();
        for address in [
            format!("/dashboard?id={board}"),
            format!("/dashboard/status?id={board}"),
        ] {
            let page = server.get(&mut admin, BOTTLESHIP, &address).await;
            assert!(page.body.contains("Test Pattern"), "{face} {address}");
            for name in ["kimberly", "Hallway TV"] {
                assert!(page.body.contains(name), "{face} {address}: {name}");
            }
            let theirs = server.get(&mut robin, BOTTLESHIP, &address).await;
            assert!(
                theirs.body.contains("Test Pattern"),
                "{face} {address}: {}",
                theirs.body
            );
            assert!(theirs.body.contains("25%"), "{face} {address}");
            for name in ["kimberly", "Hallway TV"] {
                assert!(!theirs.body.contains(name), "{face} {address}: {name}");
            }
        }
    }
}

/// #382: on a board laid out by its layouts, the dashboard form doesn't
/// offer moving and sizing that wouldn't change the board; it points to the
/// board's own edit mode instead.
#[tokio::test]
async fn a_laid_out_board_is_moved_and_resized_on_the_board() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Family").await;
    add_item(&server, &mut admin, &board, "clock").await;
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/dashboard?id={board}"),
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        !page.body.contains("action=\"/admin/dashboard/tile/size\""),
        "{}",
        page.body
    );
    assert!(!page.body.contains("Move later"));
    assert!(!page.body.contains("data-resize-url"));
    assert!(!page.body.contains("data-arrange-url"));
    assert!(!page.body.contains("resize-handle"));
    assert!(!page.body.contains("drag-handle"));
    assert!(
        page.body
            .contains(&format!("/dashboard?id={board}&amp;edit=1")),
        "{}",
        page.body
    );
}

// ---------------------------------------------------- Uptime Kuma (#486)

/// Waiting imports are kept per account, and every test server's admin is
/// account 1: one Kuma test at a time.
static KUMA_IMPORTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn kuma_file(name: &str) -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/kuma/").to_string() + name)
        .unwrap()
}

async fn upload_kuma(server: &Server, admin: &mut Browser, name: &str, bytes: &[u8]) -> Answer {
    server
        .upload(
            admin,
            "/admin/uptime/import",
            &[Part::File("kuma", name, bytes)],
        )
        .await
}

async fn count_in(server: &Server, sql: &'static str) -> i64 {
    server
        .db
        .call(move |db| db.query_row(sql, [], |row| row.get::<_, i64>(0)))
        .await
        .unwrap()
}

/// #486: Kuma 2's database becomes apps and TCP, DNS and ping checks with their
/// settings. It needs two-factor to save, shows what is left out and why,
/// never shows or keeps a secret from an address, and a second import finds
/// everything already checked.
#[tokio::test]
async fn uptime_kuma_database_becomes_apps_and_checks() {
    let _turn = KUMA_IMPORTS.lock().await;
    let server = Server::new().await;
    let bytes = kuma_file("kuma2.db");

    // A password alone sees what it would become, and can't save it.
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // The way there is on the checks' own page while it is empty.
    let checks = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(checks.body.contains("import-link"), "{}", checks.body);
    let page = upload_kuma(&server, &mut admin, "kuma.db", &bytes).await;
    assert!(
        page.body.contains("signed in with two-factor"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("Import these checks"), "{}", page.body);

    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = upload_kuma(&server, &mut admin, "kuma.db", &bytes).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    for words in [
        "Coming in (10)",
        "Left out (5)",
        "A ping check of",
        "point its job at a Bottleship heartbeat",
        "holds a password or a key",
        "isn&#39;t one word",
    ] {
        assert!(
            page.body.contains(words) || page.body.contains(&words.replace("&#39;", "'")),
            "{words}: {}",
            page.body
        );
    }
    for secret in ["kuma-test-key-123", "hunter2", "apikey"] {
        assert!(!page.body.contains(secret), "{secret}");
    }
    assert_eq!(
        count_in(&server, "SELECT COUNT(*) FROM board_apps").await,
        0
    );

    let form = format!("ticket={}", ticket(&page.body));
    let done = server
        .post(&mut admin, "/admin/uptime/import/confirm", &form)
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(
        done.body
            .contains("Added 7 apps and 3 TCP, DNS or ping checks"),
        "{}",
        done.body
    );
    assert_eq!(
        count_in(&server, "SELECT COUNT(*) FROM board_apps").await,
        7
    );
    assert_eq!(
        count_in(&server, "SELECT COUNT(*) FROM port_checks").await,
        3
    );
    // Each check's settings came with it.
    assert_eq!(
        count_in(
            &server,
            "SELECT COUNT(*) FROM monitors WHERE address = 'https://cloud.home:443'
               AND path = '/status.php' AND timeout_seconds = 20 AND resend_every = 5"
        )
        .await,
        1
    );
    assert_eq!(
        count_in(
            &server,
            "SELECT COUNT(*) FROM monitors WHERE skip = 1
               AND address IN ('https://blog.example.org:443', 'http://wiki.home:80')"
        )
        .await,
        2,
        "paused, and paused by its group"
    );
    assert_eq!(
        count_in(
            &server,
            "SELECT COUNT(*) FROM monitors WHERE every_minutes = 2 AND retries = 3"
        )
        .await,
        1
    );
    assert_eq!(
        count_in(
            &server,
            "SELECT COUNT(*) FROM monitors WHERE upside_down = 1 AND path = '/down'"
        )
        .await,
        1
    );
    // No secret anywhere it could be kept.
    assert_eq!(
        count_in(
            &server,
            "SELECT (SELECT COUNT(*) FROM board_apps WHERE address LIKE '%hunter2%' OR address LIKE '%apikey%')
                  + (SELECT COUNT(*) FROM monitors WHERE address LIKE '%hunter2%' OR address LIKE '%apikey%')
                  + (SELECT COUNT(*) FROM activity WHERE coalesce(after, '') LIKE '%apikey%')"
        )
        .await,
        0
    );
    assert_eq!(
        count_in(
            &server,
            "SELECT COUNT(*) FROM activity WHERE after LIKE 'from Uptime Kuma: 7 apps, 3 checks (%Jellyfin%'"
        )
        .await,
        1
    );

    // The ticket is used up; the same file again finds it all checked.
    let again = server
        .post(&mut admin, "/admin/uptime/import/confirm", &form)
        .await;
    assert!(
        again.location().ends_with("notice=expired"),
        "{}",
        again.location()
    );
    let page = upload_kuma(&server, &mut admin, "kuma.db", &bytes).await;
    assert!(page.body.contains("Coming in (0)"), "{}", page.body);
    assert!(page.body.contains("already checks this"), "{}", page.body);

    // A member can do none of it.
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let refused = upload_kuma(&server, &mut robin, "kuma.db", &bytes).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

/// #486: Kuma 1's JSON backup comes in the same way, and another admin can't
/// use someone else's ticket.
#[tokio::test]
async fn uptime_kuma_backup_comes_in_too() {
    let _turn = KUMA_IMPORTS.lock().await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = upload_kuma(
        &server,
        &mut admin,
        "backup.json",
        &kuma_file("kuma1-backup.json"),
    )
    .await;
    assert!(page.body.contains("Coming in (10)"), "{}", page.body);
    let form = format!("ticket={}", ticket(&page.body));
    let mut alex = server.member(&mut admin, "Alex", None).await;
    let refused = server
        .post(&mut alex, "/admin/uptime/import/confirm", &form)
        .await;
    assert_ne!(refused.status, StatusCode::OK);
    let done = server
        .post(&mut admin, "/admin/uptime/import/confirm", &form)
        .await;
    assert!(
        done.body
            .contains("Added 7 apps and 3 TCP, DNS or ping checks"),
        "{} {}",
        done.status,
        done.location()
    );
}

/// #486: files that aren't Kuma's say so and save nothing; a database copied
/// while Kuma ran (its checks still in the -wal file) says how to copy it.
#[tokio::test]
async fn files_that_are_not_kumas_say_so() {
    let _turn = KUMA_IMPORTS.lock().await;
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = upload_kuma(&server, &mut admin, "notes.txt", b"hello there").await;
    assert!(
        page.body.contains("isn't Uptime Kuma") || page.body.contains("isn&#39;t Uptime Kuma"),
        "{}",
        page.body
    );
    let page = upload_kuma(&server, &mut admin, "x.json", b"{\"boards\": []}").await;
    assert!(
        page.body.contains("not a backup from Uptime Kuma 1"),
        "{}",
        page.body
    );

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kuma.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE monitor (id INTEGER PRIMARY KEY, name TEXT, type TEXT)")
        .unwrap();
    let page = upload_kuma(
        &server,
        &mut admin,
        "kuma.db",
        &std::fs::read(&path).unwrap(),
    )
    .await;
    assert!(page.body.contains("kuma.db-wal"), "{}", page.body);
    let page = upload_kuma(&server, &mut admin, "kuma.db", b"").await;
    assert!(page.body.contains("database or backup"), "{}", page.body);
    assert_eq!(
        count_in(&server, "SELECT COUNT(*) FROM board_apps").await,
        0
    );
}

/// #486: another admin can't use someone's ticket, and a Co-Admin's import
/// is told to the Admin.
#[tokio::test]
async fn a_co_admins_kuma_import_is_told_to_the_admin() {
    let _turn = KUMA_IMPORTS.lock().await;
    let server = Server::new().await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let _pat = server.password_only_admin(&mut sam).await;
    let mut pat = server.signed_in_two_step("Pat", "my own password").await;
    let sams = upload_kuma(&server, &mut sam, "kuma.db", &kuma_file("kuma2.db")).await;
    let sams = format!("ticket={}", ticket(&sams.body));
    let refused = server
        .post(&mut pat, "/admin/uptime/import/confirm", &sams)
        .await;
    assert!(
        refused.location().ends_with("notice=expired"),
        "{}",
        refused.location()
    );

    let told = || async {
        count_in(
            &server,
            "SELECT COUNT(*) FROM event_outbox WHERE kind = 'co_admin_action'",
        )
        .await
    };
    let before = told().await;
    let page = upload_kuma(&server, &mut pat, "kuma.db", &kuma_file("kuma2.db")).await;
    let form = format!("ticket={}", ticket(&page.body));
    let done = server
        .post(&mut pat, "/admin/uptime/import/confirm", &form)
        .await;
    assert!(done.body.contains("Added 7 apps"), "{}", done.body);
    assert_eq!(told().await, before + 1);
    // Sam's own ticket still works after Pat's refusal (Pat didn't use it
    // up); everything is checked by now.
    let done = server
        .post(&mut sam, "/admin/uptime/import/confirm", &sams)
        .await;
    assert!(done.body.contains("Added 0 apps"), "{}", done.body);
}

/// A web check and an app can share one check, spelled with and without the
/// port. Deleting it takes the web check too, so the address is free again.
#[tokio::test]
async fn a_deleted_check_shared_with_an_app_can_be_added_again() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let add = "name=Page&address=https%3A%2F%2Fm.example";
    let added = server.post(&mut admin, "/admin/uptime/web/add", add).await;
    assert_eq!(added.location(), "/admin/uptime?notice=check-added#checks");
    let row = "INSERT INTO monitors (address, name, seen_at)
               VALUES ('https://m.example:443', 'App', 1)";
    for sql in [
        "INSERT INTO board_apps (name, address, created_at)
         VALUES ('App', 'https://m.example:443', 1)",
        row,
    ] {
        server.db.call(move |db| db.execute(sql, [])).await.unwrap();
    }
    let delete = "address=https%3A%2F%2Fm.example%3A443";
    // The question says that the web check goes too, one or ticked.
    let says = "Your own web page check at the same address goes too";
    let one = ["/admin/monitor/delete?", delete].concat();
    let asked = server.get(&mut admin, BOTTLESHIP, &one).await;
    assert!(asked.body.contains(says), "{}", asked.body);
    let ticked = ["do=delete&", delete].concat();
    let asked = server
        .post(&mut admin, "/admin/monitor/bulk", &ticked)
        .await;
    assert!(asked.body.contains(says), "{}", asked.body);
    let gone = server
        .post(&mut admin, "/admin/monitor/delete", delete)
        .await;
    assert_eq!(gone.location(), "/admin/monitor?notice=deleted-kept");
    let again = server.post(&mut admin, "/admin/uptime/web/add", add).await;
    assert_eq!(again.location(), "/admin/uptime?notice=check-added#checks");

    // Another web check can be moved there after the next delete, too.
    let other = "name=Other&address=https%3A%2F%2Fo.example";
    server
        .post(&mut admin, "/admin/uptime/web/add", other)
        .await;
    server.db.call(move |db| db.execute(row, [])).await.unwrap();
    server
        .post(&mut admin, "/admin/monitor/delete", delete)
        .await;
    let id: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM web_checks WHERE name = 'Other'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    let form = format!("id={id}&address=https%3A%2F%2Fm.example&from=https%3A%2F%2Fo.example");
    let moved = server.post(&mut admin, "/admin/uptime/edit", &form).await;
    assert!(
        moved.location().ends_with("notice=address-changed"),
        "{}",
        moved.location()
    );
}

/// #521 task 2: the Web page kind of Add a check is a real form, with Test.
#[tokio::test]
async fn a_web_page_check_is_added_from_one_form_and_can_be_tried_first() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // The kind opens on an address box with Test and Add.
    let form = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new?kind=web")
        .await;
    assert_eq!(form.status, StatusCode::OK);
    assert!(form.body.contains("action=\"/admin/uptime/web/add\""));
    assert!(form.body.contains("name=\"address\""), "{}", form.body);
    assert!(form.body.contains("formaction=\"/admin/uptime/web/test\""));

    // A refused form keeps what was typed and says what is wrong; nothing is saved.
    let refused = server
        .post(
            &mut admin,
            "/admin/uptime/web/add",
            "name=Status+page&address=ftp%3A%2F%2Fexample.com%2Fstatus",
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(refused.body.contains("value=\"Status page\""));
    assert!(refused.body.contains("ftp://example.com/status"));
    assert!(
        refused.body.contains("isn&#39;t a web address")
            || refused.body.contains("isn't a web address")
    );
    assert!(
        refused.body.contains("id=\"address-problem\"") || refused.body.contains("address-problem")
    );

    // A link-local address is refused at once.
    let blocked = server
        .post(
            &mut admin,
            "/admin/uptime/web/test",
            "name=Meta&address=http%3A%2F%2F169.254.169.254%2Flatest",
        )
        .await;
    assert!(
        blocked.body.contains("never asks that address"),
        "{}",
        blocked.body
    );

    // Test saves nothing, even when it answers: a throwaway server.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = vec![0; 2048];
            let _ = stream.read(&mut buffer).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });
    let tried = server
        .post(
            &mut admin,
            "/admin/uptime/web/test",
            &format!("name=Local&address=http%3A%2F%2F127.0.0.1%3A{port}%2Fstatus%3Fx%3D1"),
        )
        .await;
    assert_eq!(tried.status, StatusCode::OK, "{}", tried.body);
    assert!(tried.body.contains("It answered"), "{}", tried.body);
    assert!(tried.body.contains("Nothing was saved"));
    assert!(tried.body.contains("value=\"Local\""));
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(!list.body.contains("127.0.0.1"), "a test saves nothing");

    // Saving stores it; the list shows it before its first round.
    let added = server
        .post(
            &mut admin,
            "/admin/uptime/web/add",
            "name=Status+page&address=https%3A%2F%2Fexample.com%2Fstatus%3Fx%3D1",
        )
        .await;
    assert_eq!(added.location(), "/admin/uptime?notice=check-added#checks");
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(list.body.contains("Status page"), "{}", list.body);
    // The same address again says where it is kept.
    let again = server
        .post(
            &mut admin,
            "/admin/uptime/web/add",
            "name=Other&address=https%3A%2F%2Fexample.com%2Fstatus%3Fx%3D1",
        )
        .await;
    assert!(again.body.contains("already checked"), "{}", again.body);

    // The eleventh test in a minute is refused.
    let mut last = String::new();
    for _ in 0..11 {
        last = server
            .post(
                &mut admin,
                "/admin/uptime/web/test",
                "name=x&address=ftp%3A%2F%2Fx",
            )
            .await
            .body;
    }
    assert!(last.contains("more than 10 tests"), "{last}");

    // A visitor who isn't signed in can do neither.
    let mut visitor = Browser::default();
    for path in ["/admin/uptime/web/add", "/admin/uptime/web/test"] {
        let answer = server
            .post(
                &mut visitor,
                path,
                "name=x&address=https%3A%2F%2Fexample.org%2F",
            )
            .await;
        assert_ne!(answer.status, StatusCode::OK, "{path}");
        assert!(!answer.body.contains("example.org"), "{path}");
    }
}

/// #521 task 4: a check made here can be paused, cloned and deleted; one
/// that belongs to an app can only be paused.
#[tokio::test]
async fn a_check_can_be_paused_resumed_cloned_and_deleted() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = vec![0; 2048];
            let _ = stream.read(&mut buffer).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        }
    });
    let address = format!("http://127.0.0.1:{port}/status");
    let added = server
        .post(
            &mut admin,
            "/admin/uptime/web/add",
            &format!("name=Status+page&address={}", encoded(&address)),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    bottleship::uptime::check_all(&server.db, false, bottleship::web::now()).await;
    let page = format!("/admin/monitor?address={}", encoded(&address));
    let open = server.get(&mut admin, BOTTLESHIP, &page).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    for word in [">Pause<", ">Edit<", ">Clone<", ">Delete<"] {
        assert!(open.body.contains(word), "{word}: {}", open.body);
    }
    // Pausing shows "Resume" afterwards.
    let paused = server
        .post(
            &mut admin,
            "/admin/monitor/pause",
            &format!("address={}&pause=1", encoded(&address)),
        )
        .await;
    assert!(
        paused.location().ends_with("&notice=paused"),
        "{}",
        paused.body
    );
    let shown = server.get(&mut admin, BOTTLESHIP, paused.location()).await;
    assert!(shown.body.contains(">Resume<"), "{}", shown.body);
    assert!(shown.body.contains("Paused. It is not checked"));
    let resumed = server
        .post(
            &mut admin,
            "/admin/monitor/pause",
            &format!("address={}&pause=0", encoded(&address)),
        )
        .await;
    assert!(resumed.location().ends_with("&notice=resumed"));
    // Clone opens the form with the name and no address, and saves nothing.
    let clone = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/uptime/new?kind=web&name=Status+page",
        )
        .await;
    assert!(
        clone.body.contains("value=\"Status page\""),
        "{}",
        clone.body
    );
    assert!(!clone.body.contains("127.0.0.1"));
    // Delete asks first, then removes the check with its history.
    let ask = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/monitor/delete?address={}", encoded(&address)),
        )
        .await;
    assert!(ask.body.contains("Delete this check?"), "{}", ask.body);
    let gone = server
        .post(
            &mut admin,
            "/admin/monitor/delete",
            &format!("address={}", encoded(&address)),
        )
        .await;
    assert_eq!(gone.location(), "/admin/monitor?notice=deleted");
    let after = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    // By its address: "Status page" is also the name of one of Status's tabs.
    assert!(!after.body.contains(&address), "{}", after.body);
    // An address with no check says so.
    let kept = server
        .post(
            &mut admin,
            "/admin/monitor/delete",
            "address=http%3A%2F%2Fapp.lan",
        )
        .await;
    assert_eq!(
        kept.location(),
        "/admin/monitor?notice=gone",
        "{}",
        kept.body
    );
    // A visitor can do none of it.
    let mut visitor = Browser::default();
    for path in ["/admin/monitor/pause", "/admin/monitor/delete"] {
        let answer = server.post(&mut visitor, path, "address=x&pause=1").await;
        assert_ne!(answer.status, StatusCode::SEE_OTHER, "{path}");
    }
}

/// #521 (tick boxes): several checks are paused, resumed and deleted at
/// once, deleting asks first, and nothing happens with nothing ticked.
#[tokio::test]
async fn several_checks_can_be_paused_resumed_and_deleted_at_once() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut addresses = Vec::new();
    for name in ["Alpha", "Beta", "Gamma"] {
        let address = format!("http://{}.lan/", name.to_lowercase());
        let added = server
            .post(
                &mut admin,
                "/admin/uptime/web/add",
                &format!("name={name}&address={}", encoded(&address)),
            )
            .await;
        assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
        addresses.push(address);
    }
    bottleship::uptime::check_all(&server.db, false, bottleship::web::now()).await;
    // Every row has a box, and the list has the three buttons.
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    for word in [
        "name=\"address\"",
        "Pause selected",
        "Resume selected",
        "Delete selected",
    ] {
        assert!(list.body.contains(word), "{word}: {}", list.body);
    }
    // Nothing ticked: no change, and it says so.
    let none = server
        .post(&mut admin, "/admin/monitor/bulk", "do=pause")
        .await;
    assert_eq!(none.location(), "/admin/monitor?notice=bulk-none");
    // Pause two of the three.
    let two = format!(
        "do=pause&address={}&address={}",
        encoded(&addresses[0]),
        encoded(&addresses[1])
    );
    let paused = server.post(&mut admin, "/admin/monitor/bulk", &two).await;
    assert_eq!(paused.location(), "/admin/monitor?notice=bulk-paused");
    let monitors = server
        .db
        .read(|db| bottleship::uptime::monitors(db, bottleship::web::now()))
        .await
        .unwrap();
    let skipped: Vec<(&str, bool)> = monitors.iter().map(|m| (m.name.as_str(), m.skip)).collect();
    assert!(skipped.contains(&("Alpha", true)) && skipped.contains(&("Beta", true)));
    assert!(skipped.contains(&("Gamma", false)), "{skipped:?}");
    // Resume them.
    let resumed = server
        .post(
            &mut admin,
            "/admin/monitor/bulk",
            &two.replace("do=pause", "do=resume"),
        )
        .await;
    assert_eq!(resumed.location(), "/admin/monitor?notice=bulk-resumed");
    // Delete asks first and names the checks, then removes only those.
    let ask = server
        .post(
            &mut admin,
            "/admin/monitor/bulk",
            &two.replace("do=pause", "do=delete"),
        )
        .await;
    assert_eq!(ask.status, StatusCode::OK, "{}", ask.body);
    for word in ["Delete these checks?", "Alpha", "Beta"] {
        assert!(ask.body.contains(word), "{word}: {}", ask.body);
    }
    assert!(!ask.body.contains("Gamma"));
    let still = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(still.body.contains("Alpha"), "asking must not delete");
    let gone = server
        .post(
            &mut admin,
            "/admin/monitor/bulk-delete",
            &format!(
                "address={}&address={}",
                encoded(&addresses[0]),
                encoded(&addresses[1])
            ),
        )
        .await;
    assert_eq!(
        gone.location(),
        "/admin/monitor?notice=bulk-deleted&gone=2&kept=0&missing=0"
    );
    let after = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(after.body.contains("Gamma"), "{}", after.body);
    assert!(!after.body.contains(">Alpha<") && !after.body.contains(">Beta<"));
    // A visitor can do none of it.
    let mut visitor = Browser::default();
    for path in ["/admin/monitor/bulk", "/admin/monitor/bulk-delete"] {
        let answer = server.post(&mut visitor, path, "do=pause&address=x").await;
        assert_ne!(answer.status, StatusCode::SEE_OTHER, "{path}");
    }
}

/// #521 task 5: groups and tags are made and set from the open check's
/// page, filter the list and are deleted without losing a check.
#[tokio::test]
async fn checks_can_be_grouped_and_tagged() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = vec![0; 2048];
            let _ = stream.read(&mut buffer).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        }
    });
    let mut addresses = Vec::new();
    for name in ["First", "Second"] {
        let address = format!("http://127.0.0.1:{port}/{}", name.to_lowercase());
        server
            .post(
                &mut admin,
                "/admin/uptime/web/add",
                &format!("name={name}&address={}", encoded(&address)),
            )
            .await;
        addresses.push(address);
    }
    bottleship::uptime::check_all(&server.db, false, bottleship::web::now()).await;
    let first = &addresses[0];
    // A new group and a new tag, made and set in one go.
    let saved = server
        .post(
            &mut admin,
            "/admin/monitor/group",
            &format!(
                "address={}&group=&new_group=Media&new_tag=Web&new_tag_colour=teal",
                encoded(first)
            ),
        )
        .await;
    assert!(
        saved.location().ends_with("&notice=organised"),
        "{}",
        saved.body
    );
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(list.body.contains("monitor-group-head"), "{}", list.body);
    // The check left out of it has a heading of its own.
    assert_eq!(list.body.matches("monitor-group-head").count(), 2);
    assert!(
        list.body.contains("<strong>No group</strong>") && list.body.contains("1 of 1 up"),
        "{}",
        list.body
    );
    assert!(
        list.body.contains("class=\"monitor-tag tag-teal\""),
        "{}",
        list.body
    );
    // A made-up colour and a repeated name are refused, and nothing changes.
    let refused = server
        .post(
            &mut admin,
            "/admin/monitor/group",
            &format!("address={}&group=&new_group=media", encoded(&addresses[1])),
        )
        .await;
    assert!(refused.location().ends_with("&notice=group-refused"));
    let bad = server
        .post(
            &mut admin,
            "/admin/monitor/group",
            &format!(
                "address={}&group=&new_tag=Odd&new_tag_colour=plaid",
                encoded(&addresses[1])
            ),
        )
        .await;
    assert!(bad.location().ends_with("&notice=tag-refused"));
    // Filtering by the tag keeps only the first check.
    let tagged = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor?tag=1")
        .await;
    assert!(tagged.body.contains(">First<"), "{}", tagged.body);
    assert!(!tagged.body.contains(">Second<"), "{}", tagged.body);
    // Deleting the group keeps both checks.
    let gone = server
        .post(&mut admin, "/admin/monitor/organise", "group=1")
        .await;
    assert_eq!(gone.location(), "/admin/monitor?notice=label-deleted");
    let after = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(after.body.contains(">First<") && after.body.contains(">Second<"));
    assert!(!after.body.contains("monitor-group-head"));
    // A member can do none of it.
    let mut member = server.member(&mut admin, "kim", None).await;
    let no = server
        .post(&mut member, "/admin/monitor/organise", "tag=1")
        .await;
    assert_ne!(no.status, StatusCode::SEE_OTHER);
}

/// The Status board: groups are added, renamed, ordered and put inside each
/// other from the page, ticked checks move between them, and deleting one
/// moves what was in it up. Members can do none of it.
#[tokio::test]
async fn groups_are_managed_on_the_board() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let address = "http://127.0.0.1:9/one";
    server
        .post(
            &mut admin,
            "/admin/uptime/web/add",
            &format!("name=One&address={}", encoded(address)),
        )
        .await;
    bottleship::uptime::check_all(&server.db, false, bottleship::web::now()).await;
    for body in [
        "do=add&name=House&inside=",
        "do=add&name=Cellar&inside=1",
        "do=add&name=Shed&inside=",
        "do=add&name=Cellar&inside=3",
        "do=rename&group=3&name=Barn",
        "do=up&group=3",
    ] {
        let saved = server.post(&mut admin, "/admin/monitor/groups", body).await;
        assert_eq!(
            saved.location(),
            "/admin/monitor?notice=group-saved",
            "{body}"
        );
    }
    // A name taken beside it, and a group inside itself, are refused.
    for body in [
        "do=add&name=barn&inside=",
        "do=into&group=1&inside=2",
        "do=into&group=2&inside=3",
        "do=rename&group=99&name=Gone",
    ] {
        let refused = server.post(&mut admin, "/admin/monitor/groups", body).await;
        assert_eq!(
            refused.location(),
            "/admin/monitor?notice=group-refused",
            "{body}"
        );
    }
    let moved = server
        .post(
            &mut admin,
            "/admin/monitor/bulk",
            &format!("do=move&into=2&address={}", encoded(address)),
        )
        .await;
    assert_eq!(moved.location(), "/admin/monitor?notice=moved");
    let board = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    let at = |text: &str| board.body.find(text).expect(text);
    assert!(at("<strong>Barn</strong>") < at("<strong>House</strong>"));
    // House's own Cellar follows it (Barn's comes earlier on the page).
    assert!(board.body[at("<strong>House</strong>")..].contains("<strong>Cellar</strong>"));
    assert!(at("class=\"monitor-board-inner\"") > 0);
    // Its checks and the group inside it move up.
    let gone = server
        .post(&mut admin, "/admin/monitor/organise", "group=1")
        .await;
    assert_eq!(gone.location(), "/admin/monitor?notice=label-deleted");
    let after = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(!after.body.contains("<strong>House</strong>"));
    assert!(
        after.body.contains("<strong>Cellar</strong>"),
        "{}",
        after.body
    );
    let mut member = server.member(&mut admin, "kim", None).await;
    let no = server
        .post(
            &mut member,
            "/admin/monitor/groups",
            "do=add&name=Mine&inside=",
        )
        .await;
    assert_ne!(no.status, StatusCode::SEE_OTHER);
}

/// #521 task 6: a check in a maintenance time is not asked and is said to be
/// in maintenance, on the monitor page and the public status page; when the
/// time is deleted it is asked again.
#[tokio::test]
async fn a_check_in_maintenance_is_not_asked_and_the_status_page_says_so() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = vec![0; 2048];
            let _ = stream.read(&mut buffer).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        }
    });
    let address = format!("http://127.0.0.1:{port}/status");
    server
        .post(
            &mut admin,
            "/admin/uptime/web/add",
            &format!("name=Shows&address={}", encoded(&address)),
        )
        .await;
    let now = bottleship::web::now();
    bottleship::uptime::check_all(&server.db, false, now).await;
    server
        .post(
            &mut admin,
            "/admin/uptime/save",
            &format!("address={}&name=Shows&on_status=1", encoded(&address)),
        )
        .await;
    server
        .post(&mut admin, "/admin/uptime/status", "show=everyone&message=")
        .await;
    let checks = || {
        let db = server.db.clone();
        async move {
            db.read(|db| {
                db.query_row("SELECT count(*) FROM uptime_checks", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .await
            .unwrap()
        }
    };
    let before = checks().await;
    // A refused form (no check chosen) saves nothing.
    let refused = server
        .post(
            &mut admin,
            "/admin/monitor/maintenance",
            "name=Disks&kind=weekly&day=0&at=03%3A00&length=60",
        )
        .await;
    assert_eq!(
        refused.location(),
        "/admin/monitor/maintenance?notice=refused"
    );
    // Every day, all day: on now, whatever the time.
    let added = server
        .post(
            &mut admin,
            "/admin/monitor/maintenance",
            &format!(
                "name=Disks&kind=weekly&day=0&day=1&day=2&day=3&day=4&day=5&day=6&at=00%3A00&length=10080&check={}",
                encoded(&address)
            ),
        )
        .await;
    assert_eq!(added.location(), "/admin/monitor/maintenance?notice=added");
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor/maintenance")
        .await;
    assert!(page.body.contains("On now"), "{}", page.body);
    // Not asked during it.
    bottleship::uptime::check_all(&server.db, false, now + 120).await;
    assert_eq!(
        checks().await,
        before,
        "a check in maintenance is not asked"
    );
    let monitor = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(monitor.body.contains(">Maintenance<"), "{}", monitor.body);
    let public = server
        .get(&mut Browser::default(), BOTTLESHIP, "/status")
        .await;
    assert!(public.body.contains(">Maintenance<"), "{}", public.body);
    // Deleting it asks again.
    let gone = server
        .post(&mut admin, "/admin/monitor/maintenance/delete", "id=1")
        .await;
    assert_eq!(gone.location(), "/admin/monitor/maintenance?notice=deleted");
    bottleship::uptime::check_all(&server.db, false, now + 180).await;
    assert!(checks().await > before);
    let public = server
        .get(&mut Browser::default(), BOTTLESHIP, "/status")
        .await;
    assert!(!public.body.contains(">Maintenance<"), "{}", public.body);
    // A visitor can add nothing.
    let mut visitor = Browser::default();
    let no = server
        .post(&mut visitor, "/admin/monitor/maintenance", "name=x")
        .await;
    assert_ne!(no.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn an_admin_makes_a_custom_api_and_a_bad_form_says_why() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    // A path with a host in it is refused, and says why.
    let bad = server
        .post(
            &mut admin,
            "/admin/integrations/custom",
            "name=Stats&sign_in=none&path=%2F%2Fevil.example%2Fx&label0=Users&path0=data.users&how0=text",
        )
        .await;
    assert!(bad.body.contains("must start with a slash"), "{}", bad.body);
    // A good one is kept and listed on its page and with the integrations.
    let made = server
        .post(
            &mut admin,
            "/admin/integrations/custom",
            "name=Stats&sign_in=bearer&path=%2Fapi%2Fstats&label0=Users&path0=data.users&how0=thousands",
        )
        .await;
    assert_eq!(made.location(), "/admin/integrations/custom?notice=made");
    let page = server
        .get(&mut admin, BOTTLESHIP, "/admin/integrations/custom")
        .await;
    assert!(page.body.contains("custom-stats"), "{}", page.body);
    let list = server
        .get(&mut admin, BOTTLESHIP, "/admin/integrations")
        .await;
    assert!(list.body.contains("Made here"), "{}", list.body);
}

#[tokio::test]
async fn a_custom_api_widget_shows_its_values_and_never_its_key() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const KEY: &str = "tok-4f9a1c27d0e84b5aa9c3";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = std::sync::Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = vec![0; 8192];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            log.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buffer[..read]).into_owned());
            let body = r#"{"data": {"users": 12345}}"#;
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin", None).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    server
        .post(
            &mut admin,
            "/admin/dashboards",
            &format!("id={board}&name=Home&access=signed_in"),
        )
        .await;
    let made = server
        .post(
            &mut admin,
            "/admin/integrations/custom",
            "name=Stats&sign_in=bearer&path=%2Fapi%2Fstats&label0=Users&path0=data.users&how0=thousands",
        )
        .await;
    assert_eq!(made.location(), "/admin/integrations/custom?notice=made");
    let form = format!(
        "kind=widget&title=My+stats&address=https%3A%2F%2Fstats.example.com&service=custom-stats&access=same&fetch_from={}&secret={KEY}",
        encoded(&app)
    );
    let added = add_tile(&server, &mut admin, &board, &form).await;
    assert!(
        // An admin-made API starts admins-only, like a private app.
        added.location().ends_with("notice=tile_added_private"),
        "{}",
        added.body
    );
    let dashboards =
        bottleship::dashboards::Dashboards::new(server.db.clone(), server.auth.widget_sealer());
    bottleship::widgets::fetch_all(&dashboards, now()).await;
    let requests = seen.lock().unwrap().clone();
    assert!(
        requests.iter().any(|r| r.starts_with("GET /api/stats ")
            && r.to_ascii_lowercase()
                .contains(&format!("authorization: bearer {KEY}"))),
        "{requests:?}"
    );
    let url = format!("/dashboard?id={board}");
    let page = server.get(&mut admin, BOTTLESHIP, &url).await;
    assert!(page.body.contains("Users: 12,345"), "{}", page.body);
    assert!(!page.body.contains(KEY) && !page.body.contains("127.0.0.1"));
    let theirs = server.get(&mut robin, BOTTLESHIP, &url).await;
    assert!(!theirs.body.contains("12,345") && !theirs.body.contains(KEY));
}

/// Stage 3: the pickers offer machine items only once a machine is paired,
/// and Containers once one allows containers. Items already on a board are
/// left as they are.
#[tokio::test]
async fn machine_tiles_offered_only_once_paired() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    let kinds = |body: &str| -> Vec<String> {
        let start = body.find("data-board-state=\"").unwrap() + 18;
        let end = start + body[start..].find("\" ").unwrap();
        let json = body[start..end]
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        let state: serde_json::Value = serde_json::from_str(&json).unwrap();
        state["kinds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["kind"].as_str().unwrap().to_string())
            .collect()
    };
    let url = format!("/dashboard?id={board}&edit=1");
    let legacy = format!("/admin/dashboard?id={board}");
    let page = server.get(&mut admin, BOTTLESHIP, &url).await;
    let before = kinds(&page.body);
    assert!(before.contains(&"clock".to_string()), "{before:?}");
    for kind in ["machines", "containers"] {
        assert!(!before.contains(&kind.to_string()), "{kind}");
        assert!(
            !page.body.contains(&format!("option value=\"{kind}\"")),
            "{kind}"
        );
    }
    let form = server.get(&mut admin, BOTTLESHIP, &legacy).await;
    assert!(!form.body.contains("id=\"kind-machine\""), "{}", form.body);

    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO machines (id, name, made_at, paired_at, ghostship_key, allowed)
                 VALUES ('machine-0001', 'Box', 1, 1, randomblob(32), 'stats')",
                [],
            )
        })
        .await
        .unwrap();
    let after = kinds(&server.get(&mut admin, BOTTLESHIP, &url).await.body);
    assert!(after.contains(&"machines".to_string()), "{after:?}");
    assert!(!after.contains(&"containers".to_string()));
    let form = server.get(&mut admin, BOTTLESHIP, &legacy).await;
    assert!(form.body.contains("id=\"kind-machine\""));
    server
        .db
        .call(|db| db.execute("UPDATE machines SET allowed = 'stats,containers'", []))
        .await
        .unwrap();
    let after = kinds(&server.get(&mut admin, BOTTLESHIP, &url).await.body);
    assert!(after.contains(&"containers".to_string()), "{after:?}");
}

#[tokio::test]
async fn the_picker_says_which_widgets_still_need_a_connection() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut admin, "Home").await;
    let kinds = |body: &str| -> Vec<(String, bool)> {
        let start = body.find("data-board-state=\"").unwrap() + 18;
        let end = start
            + body[start..]
                .find('"')
                .map_or(0, |_| body[start..].find("\" ").unwrap());
        let json = body[start..end]
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        let state: serde_json::Value = serde_json::from_str(&json).unwrap();
        state["kinds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| {
                (
                    k["kind"].as_str().unwrap().to_string(),
                    k["needs"].as_bool().unwrap(),
                )
            })
            .collect()
    };
    let url = format!("/dashboard?id={board}&edit=1");
    let before = kinds(&server.get(&mut admin, BOTTLESHIP, &url).await.body);
    assert!(before.contains(&("weather".to_string(), true)));
    assert!(before.contains(&("clock".to_string(), false)));
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Weather', 'weather', 'https://api.open-meteo.com', 1)",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let after = kinds(&server.get(&mut admin, BOTTLESHIP, &url).await.body);
    assert!(after.contains(&("weather".to_string(), false)));
    assert!(after.contains(&("airquality".to_string(), true)));
}

#[tokio::test]
async fn choosing_how_long_reports_are_kept_needs_two_step_and_is_written_down() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let saved = server
        .post(&mut admin, "/admin/reports/keep", "keep=90")
        .await;
    assert_eq!(saved.location(), "/admin/reports?notice=keep#report-keep");
    let logged: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity WHERE subject = 'reports:keep' AND after = '90'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(logged, 1);
}

/// #521 audit, task 2: the Add a check page opens on Web page with an
/// address box, and each kind is chosen with a plain link (the kind list needs no script), so it works
/// with JavaScript off.
#[tokio::test]
async fn the_add_page_opens_on_web_page_and_each_kind_is_a_plain_link() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let new = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new")
        .await;
    assert_eq!(new.status, StatusCode::OK);
    assert!(new.body.contains("name=\"address\""), "{}", new.body);
    assert!(new.body.contains("action=\"/admin/uptime/web/add\""));
    // The chosen kind is marked, and the others are links that need no script.
    assert!(
        new.body
            .contains("href=\"/admin/uptime/new?kind=web\" aria-current=\"true\""),
        "{}",
        new.body
    );
    for kind in ["tcp", "dns", "ping", "heartbeat"] {
        let href = format!("<a class=\"uptime-kind\" href=\"/admin/uptime/new?kind={kind}\">");
        assert!(new.body.contains(&href), "{kind}: {}", new.body);
    }
    // A kind that isn't there opens on nothing rather than on a wrong form.
    let ping = server
        .get(&mut admin, BOTTLESHIP, "/admin/uptime/new?kind=ping")
        .await;
    assert!(!ping.body.contains("action=\"/admin/uptime/web/add\""));
}

/// A check that comes from an app is deleted like any other: the app stays,
/// the check stays away, and it can be turned on again.
#[tokio::test]
async fn a_check_from_an_app_can_be_deleted_and_turned_on_again() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let address = "http://app.example.com:8080";
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO monitors (address, name, seen_at) VALUES (?1, 'Sonarr', 1)",
                [address],
            )?;
            db.execute(
                "INSERT INTO board_apps (name, address, created_at) VALUES ('Sonarr', ?1, 1)",
                [address],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let open = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/monitor?address={}", encoded(address)),
        )
        .await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    for word in [">Pause<", ">Edit<", ">Delete<"] {
        assert!(open.body.contains(word), "{word}");
    }
    assert!(!open.body.contains(">Clone<"), "nothing to clone");
    let edit = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/uptime/check?address={}", encoded(address)),
        )
        .await;
    assert!(
        edit.body.contains("comes from"),
        "Edit says where it comes from: {}",
        edit.body
    );
    assert!(!edit.body.contains("name=\"from\""), "no address box");
    let ask = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/monitor/delete?address={}", encoded(address)),
        )
        .await;
    assert!(ask.body.contains("it belongs to stays"), "{}", ask.body);
    let gone = server
        .post(
            &mut admin,
            "/admin/monitor/delete",
            &format!("address={}", encoded(address)),
        )
        .await;
    assert_eq!(gone.location(), "/admin/monitor?notice=deleted-kept");
    // The next round leaves the address alone; the app is still there.
    let db = &server.db;
    let asked = db
        .read(|db| bottleship::uptime::targets(db, true))
        .await
        .unwrap();
    assert!(
        asked.iter().all(|target| target.address != address),
        "{asked:?}"
    );
    let apps: i64 = db
        .read(|db| db.query_row("SELECT count(*) FROM board_apps", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(apps, 1);
    let listed = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(listed.body.contains("Removed checks"), "{}", listed.body);
    let back = server
        .post(
            &mut admin,
            "/admin/monitor/restore",
            &format!("address={}", encoded(address)),
        )
        .await;
    assert_eq!(back.location(), "/admin/monitor?notice=restored");
    let again = db
        .read(|db| bottleship::uptime::targets(db, true))
        .await
        .unwrap();
    assert!(
        again.iter().any(|target| target.address == address),
        "{again:?}"
    );
}

/// #521 audit, review focus 3: editing a web check's address keeps its
/// history and group; a refused address changes nothing.
#[tokio::test]
async fn editing_a_web_checks_address_keeps_its_history_and_group() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let old = "https://status.example.com/health";
    let new = "https://status.example.com/ready";
    let added = server
        .post(
            &mut admin,
            "/admin/uptime/web/add",
            &format!("name=Health&address={}", encoded(old)),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let id = server.db.read(bottleship::uptime::web::list).await.unwrap()[0].id;
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO monitors (address, name, seen_at, up) VALUES (?1, 'Health', 1, 1)",
                [old],
            )?;
            db.execute(
                "INSERT INTO uptime_checks (address, at, up, ms) VALUES (?1, 5, 1, 7)",
                [old],
            )?;
            let group = bottleship::uptime::groups::add_group(db, "Core", None)?;
            if let Ok(group) = group {
                bottleship::uptime::groups::assign(db, old, Some(group), &[])?;
            }
            Ok(())
        })
        .await
        .unwrap();
    // The Edit page for a web check has the address box.
    let edit = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/uptime/edit?address={}", encoded(old)),
        )
        .await;
    assert_eq!(edit.status, StatusCode::OK, "{}", edit.body);
    assert!(edit.body.contains("action=\"/admin/uptime/edit\""));
    // A refused address changes nothing and says why.
    let bad = server
        .post(
            &mut admin,
            "/admin/uptime/edit",
            &format!("id={id}&from={}&address=ftp%3A%2F%2Fx", encoded(old)),
        )
        .await;
    assert!(
        bad.location().ends_with("&notice=address-bad"),
        "{}",
        bad.body
    );
    // A good one moves everything with it.
    let moved = server
        .post(
            &mut admin,
            "/admin/uptime/edit",
            &format!("id={id}&from={}&address={}", encoded(old), encoded(new)),
        )
        .await;
    assert!(
        moved.location().ends_with("&notice=address-changed"),
        "{}",
        moved.body
    );
    let (checks, group, web) = server
        .db
        .read(move |db| {
            let count = |sql: &str, address: &str| -> rusqlite::Result<i64> {
                db.query_row(sql, [address], |row| row.get(0))
            };
            Ok((
                count("SELECT count(*) FROM uptime_checks WHERE address = ?1", new)?,
                count(
                    "SELECT count(*) FROM check_group_members WHERE address = ?1",
                    new,
                )?,
                count("SELECT count(*) FROM web_checks WHERE address = ?1", new)?,
            ))
        })
        .await
        .unwrap();
    assert_eq!((checks, group, web), (1, 1, 1));
    // Nothing is left under the old address, and a visitor can't do this.
    let list = server.get(&mut admin, BOTTLESHIP, "/admin/uptime").await;
    assert!(!list.body.contains("/health"), "{}", list.body);
    let mut visitor = Browser::default();
    let refused = server
        .post(
            &mut visitor,
            "/admin/uptime/edit",
            &format!("id={id}&from=x&address={}", encoded(old)),
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
}

/// #521 audit, task 3: on the Monitor page down checks come first and
/// paused ones last, and a paused check says so in words.
#[tokio::test]
async fn the_monitor_list_puts_down_checks_first_and_paused_ones_last() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO monitors (address, name, up, skip, seen_at) VALUES
                   ('http://a.example.com', 'Alpha', 1, 0, 1),
                   ('http://m.example.com', 'Mike', NULL, 1, 1),
                   ('http://z.example.com', 'Zulu', 0, 0, 1);",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let page = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let at = |name: &str| page.body.find(&format!(">{name}<")).unwrap_or(usize::MAX);
    assert!(at("Zulu") < at("Alpha"), "down first");
    assert!(at("Alpha") < at("Mike"), "paused last");
    assert!(page.body.contains(">Paused<"), "{}", page.body);
    assert!(page.body.contains(">Down<"));
}

/// Status → Alerts is gone (2026-12-18): its rules are at the top of
/// Settings → Notifications, and saved links are sent on, never a 404.
#[tokio::test]
async fn the_old_alerts_page_sends_saved_links_on() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let plain = server
        .get(&mut admin, BOTTLESHIP, "/admin/monitor/firing")
        .await;
    assert_eq!(plain.location(), "/admin/notifications");
    let host = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/monitor/firing?host=machine-0001",
        )
        .await;
    // The host's own overview (its alerts are on it).
    assert_eq!(
        host.location(),
        "/machines/one?id=machine-0001&tab=overview"
    );
    let status = server.get(&mut admin, BOTTLESHIP, "/admin/monitor").await;
    assert!(
        !status.body.contains("/admin/monitor/firing"),
        "{}",
        status.body
    );
    let notifications = server
        .get(&mut admin, BOTTLESHIP, "/admin/notifications")
        .await;
    assert!(
        notifications.body.contains("Everything that can alert you"),
        "{}",
        notifications.body
    );
    assert!(notifications.body.contains("Status checks"));
    // No link to the old page; the bell's "See all alerts" is Activity → Alerts.
    assert!(!notifications.body.contains("/admin/monitor/firing"));
}

#[tokio::test]
async fn a_check_can_have_a_badge_anyone_can_see_that_says_only_what_was_chosen() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO monitors (address, name, up, since, misses, seen_at)
                 VALUES ('http://hidden.lan:8096', 'Secret name', 1, 0, 0,
                         CAST(strftime('%s', 'now') AS INTEGER))",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let check = "/admin/uptime/check?address=http%3A%2F%2Fhidden.lan%3A8096";
    let page = server.get(&mut admin, BOTTLESHIP, check).await;
    assert!(
        page.body.contains("Give this check a badge"),
        "{}",
        page.body
    );
    assert!(
        !page.body.contains("badge-line-address"),
        "no address without a badge"
    );

    let form =
        "address=http%3A%2F%2Fhidden.lan%3A8096&on=on&shows=status&days=30&label=site&shape=round";
    let saved = server.post(&mut admin, "/admin/uptime/badge", form).await;
    assert!(
        saved.location().contains("badge-saved"),
        "{}",
        saved.location()
    );
    let code = || async {
        server
            .db
            .read(|db| {
                db.query_row("SELECT code FROM check_badges", [], |row| {
                    row.get::<_, String>(0)
                })
            })
            .await
            .unwrap()
    };
    let path = format!("/badge/{}.svg", code().await);
    let page = server.get(&mut admin, BOTTLESHIP, check).await;
    assert!(page.body.contains(&path), "{}", page.body);

    // A stranger sees the picture; what they add to the address changes nothing.
    let mut stranger = Browser::default();
    let seen = server
        .get(
            &mut stranger,
            BOTTLESHIP,
            &format!("{path}?label=rude&shape=large"),
        )
        .await;
    assert_eq!(seen.status, StatusCode::OK);
    assert_eq!(seen.header("content-type"), "image/svg+xml");
    assert_eq!(seen.header("cross-origin-resource-policy"), "cross-origin");
    assert!(seen.body.contains("site: Up"), "{}", seen.body);
    for hidden in ["rude", "hidden.lan", "Secret name"] {
        assert!(!seen.body.contains(hidden), "{hidden}: {}", seen.body);
    }

    // Choices that aren't offered are refused and change nothing.
    let refused = server
        .post(
            &mut admin,
            "/admin/uptime/badge",
            &form.replace("shows=status", "shows=address"),
        )
        .await;
    assert!(refused.location().contains("badge-refused"));

    // Other choices keep the address; a new address stops the old one.
    server
        .post(
            &mut admin,
            "/admin/uptime/badge",
            &form.replace("shows=status", "shows=uptime"),
        )
        .await;
    let seen = server.get(&mut stranger, BOTTLESHIP, &path).await;
    assert!(seen.body.contains("site: ?"), "{}", seen.body);
    server
        .post(
            &mut admin,
            "/admin/uptime/badge/address",
            "address=http%3A%2F%2Fhidden.lan%3A8096",
        )
        .await;
    let old = server.get(&mut stranger, BOTTLESHIP, &path).await;
    assert_eq!(old.status, StatusCode::NOT_FOUND);
    let path = format!("/badge/{}.svg", code().await);
    let new = server.get(&mut stranger, BOTTLESHIP, &path).await;
    assert_eq!(new.status, StatusCode::OK);

    // Without the tick the badge is gone.
    server
        .post(
            &mut admin,
            "/admin/uptime/badge",
            &form.replace("&on=on", ""),
        )
        .await;
    let gone = server.get(&mut stranger, BOTTLESHIP, &path).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_heartbeat_can_be_changed_paused_and_tagged_from_its_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/make",
            "name=Offsite+backup&every=86400&grace=1800",
        )
        .await;
    let id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM heartbeats", [], |row| row.get(0)))
        .await
        .unwrap();
    let tag: i64 = server
        .db
        .call(|db| {
            Ok(bottleship::uptime::groups::add_tag(db, "Backups", "teal")?
                .ok()
                .unwrap())
        })
        .await
        .unwrap();
    let edited = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/edit",
            &format!("id={id}&name=Weekly+backup&every=604800&grace=3600&tag={tag}"),
        )
        .await;
    assert!(
        edited.location().ends_with("notice=saved"),
        "{}",
        edited.location()
    );
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/monitor/heartbeat?id={id}"),
        )
        .await;
    assert!(page.body.contains("Weekly backup"), "{}", page.body);
    assert!(page.body.contains("Backups"), "{}", page.body);
    assert!(page.body.contains("Change this heartbeat"));
    // A taken or empty name is refused and nothing changes.
    let refused = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/edit",
            &format!("id={id}&name=&every=604800&grace=3600"),
        )
        .await;
    assert!(refused.location().ends_with("notice=refused"));
    // Paused: the page says so, and it is resumable.
    let paused = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/pause",
            &format!("id={id}&do=pause"),
        )
        .await;
    assert!(paused.location().ends_with("notice=paused"));
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/monitor/heartbeat?id={id}"),
        )
        .await;
    assert!(page.body.contains("Paused"), "{}", page.body);
    assert!(page.body.contains("Resume"));
    let resumed = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/pause",
            &format!("id={id}&do=resume"),
        )
        .await;
    assert!(resumed.location().ends_with("notice=resumed"));
}

#[tokio::test]
async fn a_heartbeat_can_follow_a_cron_schedule_in_a_time_zone() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let made = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/make",
            "name=Nightly+backup&every=86400&grace=1800&schedule=30+2+*+*+*&zone=Europe%2FLondon",
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM heartbeats", [], |row| row.get(0)))
        .await
        .unwrap();
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/monitor/heartbeat?id={id}"),
        )
        .await;
    assert!(
        page.body.contains("30 2 * * * (Europe/London)"),
        "{}",
        page.body
    );
    assert!(page.body.contains("Next expected"), "{}", page.body);
    // A schedule nobody can follow is refused, and the heartbeat stays as it was.
    let refused = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/edit",
            &format!(
                "id={id}&name=Nightly+backup&every=86400&grace=1800&schedule=nonsense&zone=UTC"
            ),
        )
        .await;
    assert!(refused.location().ends_with("notice=refused"));
    let kept: String = server
        .db
        .read(|db| db.query_row("SELECT schedule FROM heartbeats", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(kept, "30 2 * * *");
    // Emptied, it goes back to its wait.
    let back = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/edit",
            &format!("id={id}&name=Nightly+backup&every=86400&grace=1800&schedule=&zone=UTC"),
        )
        .await;
    assert!(back.location().ends_with("notice=saved"));
}

#[tokio::test]
async fn a_ping_can_carry_an_exit_code_a_run_id_and_a_text() {
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let made = server
        .post(
            &mut admin,
            "/admin/uptime/heartbeats/make",
            "name=Offsite+backup&every=86400&grace=1800",
        )
        .await;
    let start = made.body.find("/heartbeat/hb_").unwrap();
    let path: String = made.body[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "/_-".contains(*c))
        .collect();
    let id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM heartbeats", [], |row| row.get(0)))
        .await
        .unwrap();
    let mut job = Browser::default();
    let begun = server
        .get(&mut job, BOTTLESHIP, &format!("{path}/start?rid=run-1"))
        .await;
    assert_eq!(begun.status, StatusCode::NO_CONTENT);
    // Exit code 3 and a text, as `curl --data-binary @log` sends them.
    let failed = server
        .send(
            &mut job,
            Method::POST,
            BOTTLESHIP,
            &format!("{path}/3?rid=run-1"),
            &[],
            b"<b>disk</b> is full".to_vec(),
        )
        .await;
    assert_eq!(failed.status, StatusCode::NO_CONTENT, "{}", failed.body);
    // A bad run ID or exit code is refused, and a made-up address still isn't found.
    let bad = server
        .get(&mut job, BOTTLESHIP, &format!("{path}?rid=a%20b"))
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let big = server
        .get(&mut job, BOTTLESHIP, &format!("{path}/256"))
        .await;
    assert_eq!(big.status, StatusCode::NOT_FOUND);
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            &format!("/admin/monitor/heartbeat?id={id}"),
        )
        .await;
    assert!(page.body.contains("Exit code 3"), "{}", page.body);
    assert!(page.body.contains("run-1"), "{}", page.body);
    // And today's cell in the month history counts it.
    assert!(page.body.contains("History"), "{}", page.body);
    assert!(page.body.contains("1 failed"), "{}", page.body);
    // The text is shown as text: the markup in it is escaped.
    assert!(
        page.body.contains("&lt;b&gt;disk&lt;/b&gt; is full"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("<b>disk</b>"));
}

/// A database check's account and password change in place: the history
/// stays, an empty password box keeps the saved password, nothing secret is
/// shown or logged. (The route is a two-step one, like adding a check.)
#[tokio::test]
async fn a_database_checks_account_and_password_change_without_losing_its_history() {
    const ADDRESS: &str = "redis://192.0.2.9:6379/";
    let server = Server::new().await;
    let mut admin = server.signed_in_two_step("Sam", PASSWORD).await;
    let added = server
        .post(
            &mut admin,
            "/admin/uptime/checks/add",
            "name=Cache&kind=redis&host=192.0.2.9&port=&user=watch&password=old-pw&dbname=",
        )
        .await;
    assert_eq!(added.location(), "/admin/uptime?notice=check-added#checks");
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO monitors (address, name, up, since, seen_at) VALUES (?1, 'Cache', 1, 5, 5)",
                [ADDRESS],
            )?;
            db.execute(
                "INSERT INTO uptime_checks (address, at, up, ms) VALUES (?1, 5, 1, 12)",
                [ADDRESS],
            )?;
            db.execute(
                "INSERT INTO uptime_days (address, day, checks, ups, total_ms) VALUES (?1, 1, 3, 3, 30)",
                [ADDRESS],
            )
        })
        .await
        .unwrap();
    let id = count_in(&server, "SELECT id FROM port_checks WHERE name = 'Cache'").await;
    let sealed = |server: &Server| {
        let db = server.db.clone();
        async move {
            db.call(|db| {
                db.query_row(
                    // hex(NULL) is '' in SQLite, so a removed password is
                    // read as NULL here, not as empty text.
                    "SELECT login, CASE WHEN secret IS NULL THEN NULL ELSE hex(secret) END \
                     FROM port_checks WHERE name = 'Cache'",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, Option<String>>(0)?,
                            row.get::<_, Option<String>>(1)?,
                        ))
                    },
                )
            })
            .await
            .unwrap()
        }
    };
    let (_, first_secret) = sealed(&server).await;
    assert!(first_secret.is_some());

    // The check's own page: the account, a form that says an empty box keeps
    // the password, and no password anywhere.
    let page = server
        .get(
            &mut admin,
            BOTTLESHIP,
            "/admin/uptime/check?address=redis%3A%2F%2F192.0.2.9%3A6379%2F",
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    let main = &page.body[page.body.find("<main").unwrap()..];
    assert!(
        main.contains("action=\"/admin/uptime/checks/login\""),
        "{main}"
    );
    assert!(main.contains("value=\"watch\""), "{main}");
    assert!(
        main.contains("Leave empty to keep the saved password."),
        "{main}"
    );
    assert!(!main.contains("old-pw"));

    // A change of account alone keeps the sealed password as it is.
    let kept = server
        .post(
            &mut admin,
            "/admin/uptime/checks/login",
            &format!("id={id}&user=reader&password="),
        )
        .await;
    assert!(
        kept.location().ends_with("&notice=login-changed"),
        "{}",
        kept.location()
    );
    let (user, secret) = sealed(&server).await;
    assert_eq!((user.as_deref(), &secret), (Some("reader"), &first_secret));

    // A new password is sealed again; the old and the new are never logged.
    let new = server
        .post(
            &mut admin,
            "/admin/uptime/checks/login",
            &format!("id={id}&user=reader&password=n3w-pw"),
        )
        .await;
    assert!(new.location().ends_with("&notice=login-changed"));
    let (_, secret) = sealed(&server).await;
    assert!(secret.is_some() && secret != first_secret);
    let logged: Vec<(Option<String>, Option<String>)> = server
        .db
        .call(|db| {
            db.prepare(
                "SELECT before, after FROM activity WHERE subject = 'uptime check' ORDER BY id",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
        })
        .await
        .unwrap();
    assert!(logged.len() >= 3, "{logged:?}");
    for (before, after) in &logged {
        for words in [before, after].into_iter().flatten() {
            assert!(
                !words.contains("old-pw") && !words.contains("n3w-pw"),
                "{words}"
            );
        }
    }
    assert!(
        logged
            .iter()
            .any(|(_, after)| after.as_deref().is_some_and(|after| after
                .contains("account reader")
                && after.contains("a new password"))),
        "{logged:?}"
    );

    // The history, and the check itself, stayed.
    assert_eq!(count_in(&server, "SELECT count(*) FROM monitors").await, 1);
    assert_eq!(
        count_in(&server, "SELECT count(*) FROM uptime_checks").await,
        1
    );
    assert_eq!(
        count_in(&server, "SELECT count(*) FROM uptime_days").await,
        1
    );
    assert_eq!(
        count_in(&server, "SELECT id FROM port_checks WHERE name = 'Cache'").await,
        id
    );

    // Refused: no account (Redis may have none, but this one is an account
    // still named, so test a control character); nothing changes.
    let refused = server
        .post(
            &mut admin,
            "/admin/uptime/checks/login",
            &format!("id={id}&user=bad%0Aname&password="),
        )
        .await;
    assert!(
        refused.location().ends_with("&notice=login-refused"),
        "{}",
        refused.location()
    );
    assert_eq!(sealed(&server).await.0.as_deref(), Some("reader"));
    // An unknown check goes back to the list.
    let unknown = server
        .post(
            &mut admin,
            "/admin/uptime/checks/login",
            &format!("id={}&user=reader&password=", id + 50),
        )
        .await;
    assert_eq!(unknown.location(), "/admin/uptime");

    // Removing the password takes it away.
    server
        .post(
            &mut admin,
            "/admin/uptime/checks/login",
            &format!("id={id}&user=reader&password=&remove_password=on"),
        )
        .await;
    assert_eq!(sealed(&server).await.1, None);
}

/// #673: an app that has an icon shows it in the menu however it got it, and
/// an icon that couldn't be had is said, with another try.
#[tokio::test]
async fn an_apps_icon_is_looked_for_retried_and_shared_with_its_dashboard_app() {
    let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reachable = up.clone();
    let server = Server::with_fetch(std::sync::Arc::new(move |path: &str| {
        if !reachable.load(std::sync::atomic::Ordering::SeqCst) {
            return None;
        }
        if path.ends_with("/index.json") {
            let index = r#"[{"Name":"Sonarr","Reference":"sonarr","WebP":"Yes"}]"#;
            return Some(index.as_bytes().to_vec());
        }
        Some(b"RIFF\x1a\0\0\0WEBPVP8 pretend".to_vec())
    }))
    .await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;

    // Added while the library can't be reached.
    let added = server
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Sonarr&address=sonarr.example.com&upstream=localhost%3A1&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let page = server.get(&mut sam, BOTTLESHIP, added.location()).await;
    assert!(page.body.contains("looking for this app"), "{}", page.body);
    assert!(page.body.contains("Get its icon"), "{}", page.body);
    let id = added
        .location()
        .split("id=")
        .nth(1)
        .and_then(|rest| rest.split('&').next())
        .unwrap()
        .to_string();

    // A dashboard app at the same address gets an icon later: the menu has it.
    server
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO icons (source, slug, content_type, data, added_at)
                 VALUES ('selfhst', 'plex', 'image/webp', x'00', 1);
                 INSERT INTO board_apps (name, address, icon, created_at)
                 VALUES ('Sonarr', 'https://sonarr.example.com/', 'selfhst:plex', 1);
                 -- The menu gets an app's entry once Bottleship is online.
                 INSERT INTO sidebar_items (kind, target, position, shown, hub_site_id)
                 SELECT 'app', id, 1, 1, hub_site_id FROM apps;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let menu = server.get(&mut sam, BOTTLESHIP, "/admin/pages/menu").await;
    assert!(menu.body.contains("/icon/selfhst/plex"), "{}", menu.body);
    server
        .db
        .call(|db| {
            db.execute("DELETE FROM board_apps", [])?;
            Ok(())
        })
        .await
        .unwrap();

    // The library is back: another try gets the app's own.
    up.store(true, std::sync::atomic::Ordering::SeqCst);
    let tried = server
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/icon",
            &format!("id={id}"),
        )
        .await;
    let page = server.get(&mut sam, BOTTLESHIP, tried.location()).await;
    assert!(page.body.contains("Icon added."), "{}", page.body);
    assert!(!page.body.contains("Get its icon"), "{}", page.body);
    let menu = server.get(&mut sam, BOTTLESHIP, "/admin/pages/menu").await;
    assert!(menu.body.contains("/icon/selfhst/sonarr"), "{}", menu.body);

    // Adding one more: the page answers first and the icon follows.
    let added = server
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Sonarr&address=shows.example.com&upstream=localhost%3A2&access=signed_in",
        )
        .await;
    server.give_icons().await;
    let body = server
        .get(&mut sam, BOTTLESHIP, added.location())
        .await
        .body;
    assert!(!body.contains("Get its icon"), "{body}");
}

/// A pretend icon library with an icon by each of these names.
fn icon_library(names: &'static [&'static str]) -> std::sync::Arc<bottleship::icons::FakeFetch> {
    std::sync::Arc::new(move |path: &str| {
        if path.ends_with("/index.json") {
            let listed: Vec<String> = names
                .iter()
                .map(|name| format!(r#"{{"Name":"{name}","Reference":"{name}","WebP":"Yes"}}"#))
                .collect();
            return Some(format!("[{}]", listed.join(",")).into_bytes());
        }
        Some(b"RIFF\x1a\0\0\0WEBPVP8 pretend".to_vec())
    })
}

/// The icon the dashboard app of this name has.
async fn dashboard_app_icon(server: &Server, name: &'static str) -> Option<String> {
    server
        .db
        .call(move |db| {
            db.query_row(
                "SELECT icon FROM board_apps WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

/// The icon in the menu of the app at this address.
async fn menu_icon(server: &Server, address: &'static str) -> Option<String> {
    server
        .db
        .call(move |db| {
            db.query_row(
                "SELECT (SELECT s.icon FROM sidebar_items s
                          WHERE s.kind = 'app' AND s.target = a.id)
                   FROM apps a WHERE a.address = ?1",
                [address],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

/// The number of the one row `sql` finds.
async fn number(server: &Server, sql: &'static str) -> i64 {
    server
        .db
        .call(move |db| db.query_row(sql, [], |row| row.get(0)))
        .await
        .unwrap()
}

/// 0.0.7: every way an app comes in ends with the library's icon (#673).
#[tokio::test]
async fn every_way_an_app_comes_in_gets_its_icon() {
    let server = Server::with_fetch(icon_library(&["alpha", "bravo", "charlie", "delta"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;

    // The Apps list.
    let added = server
        .post(
            &mut sam,
            "/admin/board-apps",
            "app_name=alpha&app_address=http%3A%2F%2Falpha.lan",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    // Add a tile.
    let board = add_dashboard(&server, &mut sam, "Family").await;
    let added = add_tile(
        &server,
        &mut sam,
        &board,
        "kind=app&title=bravo&address=http%3A%2F%2Fbravo.lan&width=1&height=1&access=same",
    )
    .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    // The board's card editor.
    let added = server
        .post(
            &mut sam,
            "/admin/board/card",
            &format!("board={board}&kind=app&typed=1&add=1&card_app=new&card_title=charlie&card_address=http%3A%2F%2Fcharlie.lan%2F&o_openIn=newTab&o_descriptionDisplayMode=hidden&o_layout=column"),
        )
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    // Subdomains.
    let added = server
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=delta&address=delta.example.com&upstream=localhost%3A1&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);

    server.give_icons().await;
    for name in ["alpha", "bravo", "charlie"] {
        assert_eq!(
            dashboard_app_icon(&server, name).await,
            Some(format!("selfhst:{name}"))
        );
    }
    assert_eq!(
        menu_icon(&server, "delta.example.com").await.as_deref(),
        Some("selfhst:delta")
    );
}

/// An app renamed to something with an icon gets it, however it was renamed.
/// Saving its tile then keeps it, and "no icon" takes it away (0.0.7).
#[tokio::test]
async fn a_renamed_app_gets_an_icon_and_saving_its_tile_keeps_it() {
    let server = Server::with_fetch(icon_library(&["echo", "foxtrot", "golf", "hotel"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .post(
            &mut sam,
            "/admin/board-apps",
            "app_name=one&app_address=http%3A%2F%2Fone.lan",
        )
        .await;
    let board = add_dashboard(&server, &mut sam, "Family").await;
    add_tile(
        &server,
        &mut sam,
        &board,
        "kind=app&title=two&address=http%3A%2F%2Ftwo.lan&width=1&height=1&access=same",
    )
    .await;
    server
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=three&address=three.example.com&upstream=localhost%3A1&access=signed_in",
        )
        .await;
    server.give_icons().await;
    assert_eq!(dashboard_app_icon(&server, "one").await, None);
    assert_eq!(dashboard_app_icon(&server, "two").await, None);
    assert_eq!(menu_icon(&server, "three.example.com").await, None);

    // The Apps list.
    let app = number(&server, "SELECT id FROM board_apps WHERE name = 'one'").await;
    server
        .post(
            &mut sam,
            "/admin/board-apps",
            &format!("app_id={app}&app_name=echo&app_address=http%3A%2F%2Fone.lan"),
        )
        .await;
    // The tile's form.
    let tile = number(&server, "SELECT id FROM tiles WHERE title = 'two'").await;
    let save = |title: &str| {
        format!("id={tile}&title={title}&address=http%3A%2F%2Ftwo.lan&width=1&height=1&access=same")
    };
    server
        .post(&mut sam, "/admin/dashboard/tile", &save("foxtrot"))
        .await;
    // Subdomains.
    let app = number(&server, "SELECT id FROM apps").await;
    server
        .post(
            &mut sam,
            "/admin/pages/subdomains/app",
            &format!("id={app}&name=golf&address=three.example.com&upstream=localhost%3A1&access=signed_in"),
        )
        .await;
    server.give_icons().await;
    assert_eq!(
        dashboard_app_icon(&server, "echo").await.as_deref(),
        Some("selfhst:echo")
    );
    assert_eq!(
        dashboard_app_icon(&server, "foxtrot").await.as_deref(),
        Some("selfhst:foxtrot")
    );
    assert_eq!(
        menu_icon(&server, "three.example.com").await.as_deref(),
        Some("selfhst:golf")
    );

    // Saved again, and renamed again: the icon it has stays.
    for title in ["foxtrot", "hotel"] {
        let saved = server
            .post(&mut sam, "/admin/dashboard/tile", &save(title))
            .await;
        assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
        server.give_icons().await;
    }
    assert_eq!(
        dashboard_app_icon(&server, "hotel").await.as_deref(),
        Some("selfhst:foxtrot")
    );

    // "No icon" takes it away, and saving the tile doesn't bring it back.
    server
        .post(
            &mut sam,
            "/admin/dashboard/tile/icon/pick",
            &format!("id={tile}&icon="),
        )
        .await;
    assert_eq!(dashboard_app_icon(&server, "hotel").await, None);
    server
        .post(&mut sam, "/admin/dashboard/tile", &save("hotel"))
        .await;
    server.give_icons().await;
    assert_eq!(dashboard_app_icon(&server, "hotel").await, None);
}

/// An import with the icon boxes ticked brings the icons itself, and saving a
/// tile afterwards keeps them (0.0.7).
#[tokio::test]
async fn an_import_with_icons_ticked_brings_them() {
    let server = Server::with_fetch(icon_library(&["lima", "mike"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let services = b"- Media:\n    - Lima:\n        href: http://lima.lan\n    - Mike:\n        href: http://mike.lan\n";
    let read = server
        .upload(
            &mut sam,
            "/admin/dashboards/import",
            &[Part::File("services", "services.yaml", services)],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    let ticket = ticket_in(&read.body);
    server
        .post(
            &mut sam,
            "/admin/dashboards/import/confirm",
            &format!("ticket={ticket}&add=0&add=1&icon=0&icon=1&dashboard=new"),
        )
        .await;
    for (name, icon) in [("Lima", "selfhst:lima"), ("Mike", "selfhst:mike")] {
        assert_eq!(
            dashboard_app_icon(&server, name).await.as_deref(),
            Some(icon)
        );
    }
    let tile = number(&server, "SELECT id FROM tiles WHERE title = 'Lima'").await;
    let saved = server
        .post(
            &mut sam,
            "/admin/dashboard/tile",
            &format!(
                "id={tile}&title=Lima&address=http%3A%2F%2Flima.lan&width=1&height=1&access=same"
            ),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    server.give_icons().await;
    assert_eq!(
        dashboard_app_icon(&server, "Lima").await.as_deref(),
        Some("selfhst:lima")
    );
}

/// A Homarr app with an item gets its icon from the import; one that sits only
/// in a widget gets it behind the page (0.0.7).
#[tokio::test]
async fn homarr_apps_get_icons_also_those_only_in_a_widget() {
    let _turn = HOMARR_IMPORTS.lock().await;
    let server = Server::with_fetch(icon_library(&["jellyfin", "kilo"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let bytes = homarr_database(
        r#"INSERT INTO app VALUES ('a3', 'Kilo', NULL, 'x', 'https://kilo.example', NULL);
           INSERT INTO item (id, board_id, kind, options) VALUES
               ('i7', 'b1', 'bookmarks', '{"json": {"items": ["a3"]}}');
           INSERT INTO item_layout VALUES
               ('i7', 's2', 'l2', 0, 5, 1, 1), ('i7', 's2', 'l1', 0, 5, 1, 1);"#,
    );
    let page = upload_homarr(&server, &mut sam, &bytes).await;
    let done = server
        .post(
            &mut sam,
            "/admin/dashboards/import/homarr",
            &format!("ticket={}&board=0", ticket(&page.body)),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(
        dashboard_app_icon(&server, "Jellyfin").await.as_deref(),
        Some("selfhst:jellyfin")
    );
    assert_eq!(dashboard_app_icon(&server, "Kilo").await, None);
    server.give_icons().await;
    assert_eq!(
        dashboard_app_icon(&server, "Kilo").await.as_deref(),
        Some("selfhst:kilo")
    );
}

/// An app that is here already keeps the icon chosen for it when a Homarr
/// import puts it on another board (0.0.7).
#[tokio::test]
async fn a_homarr_import_keeps_a_chosen_icon() {
    let _turn = HOMARR_IMPORTS.lock().await;
    let server = Server::with_fetch(icon_library(&["jellyfin"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO board_apps (name, address, icon, created_at)
                 VALUES ('Jellyfin', 'https://jf.example', 'ui:bell', 1)",
                [],
            )
        })
        .await
        .unwrap();
    let page = upload_homarr(&server, &mut sam, &homarr_database("")).await;
    let done = server
        .post(
            &mut sam,
            "/admin/dashboards/import/homarr",
            &format!("ticket={}&board=0", ticket(&page.body)),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    // The same app, with its own icon, and no other one on the new tile.
    assert_eq!(
        dashboard_app_icon(&server, "Jellyfin").await.as_deref(),
        Some("ui:bell")
    );
    assert_eq!(number(&server, "SELECT COUNT(*) FROM board_apps").await, 1);
    assert_eq!(
        number(&server, "SELECT COUNT(*) FROM tiles WHERE icon IS NOT NULL").await,
        0
    );
}

/// The Uptime Kuma import brings its apps' icons (0.0.7).
#[tokio::test]
async fn an_uptime_kuma_import_brings_icons() {
    let _turn = KUMA_IMPORTS.lock().await;
    let server = Server::with_fetch(icon_library(&["jellyfin", "radarr"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let page = upload_kuma(
        &server,
        &mut sam,
        "backup.json",
        &kuma_file("kuma1-backup.json"),
    )
    .await;
    let done = server
        .post(
            &mut sam,
            "/admin/uptime/import/confirm",
            &format!("ticket={}", ticket(&page.body)),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    for (name, icon) in [
        ("Jellyfin", "selfhst:jellyfin"),
        ("Radarr", "selfhst:radarr"),
    ] {
        assert_eq!(
            dashboard_app_icon(&server, name).await.as_deref(),
            Some(icon)
        );
    }
}

/// With "Download app icons" off nothing is asked, then or later (0.0.7).
#[tokio::test]
async fn with_icon_downloads_off_a_new_app_is_not_looked_up() {
    let server = Server::with_fetch(icon_library(&["india"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let downloads = |word: &'static str| {
        let db = server.db.clone();
        async move {
            db.call(move |db| {
                db.execute(
                    "INSERT OR REPLACE INTO settings (key, value) VALUES ('icon_downloads', ?1)",
                    [word],
                )
            })
            .await
            .unwrap();
        }
    };
    downloads("off").await;
    server
        .post(
            &mut sam,
            "/admin/board-apps",
            "app_name=india&app_address=http%3A%2F%2Findia.lan",
        )
        .await;
    server.give_icons().await;
    downloads("on").await;
    server.give_icons().await;
    assert_eq!(dashboard_app_icon(&server, "india").await, None);
}

/// Forgets the apps waiting for an icon, as a restart does.
async fn forget_wanted(server: &Server) {
    server
        .db
        .call(|db| db.execute("DELETE FROM icons_wanted", []))
        .await
        .unwrap();
}

/// Waits for what `keep_giving` does behind the pages.
async fn wait_until(mut done: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !done().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

/// An app added before icons were looked for, or whose search a restart cut
/// short, gets its icon after the start (#673).
#[tokio::test]
async fn an_app_from_before_gets_its_icon_after_the_start() {
    let server = Server::with_fetch(icon_library(&["qbittorrent", "tracearr", "cliparr"])).await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO board_apps (name, address, created_at) VALUES
                     ('qBittorrent', 'http://one.lan', 1), ('Tracearr', 'http://two.lan', 1);
                 INSERT INTO apps (name, address, upstream, created_at)
                     VALUES ('Cliparr', 'clips.example.com', 'localhost:1', 1);",
            )
        })
        .await
        .unwrap();
    forget_wanted(&server).await;
    server.give_icons().await;
    assert_eq!(dashboard_app_icon(&server, "qBittorrent").await, None);

    let icons = server.icons.clone();
    let running =
        tokio::spawn(icons.keep_giving_every(Duration::from_millis(50), Duration::from_secs(3600)));
    wait_until(async || {
        dashboard_app_icon(&server, "qBittorrent").await.is_some()
            && dashboard_app_icon(&server, "Tracearr").await.is_some()
            && menu_icon(&server, "clips.example.com").await.is_some()
    })
    .await;
    running.abort();
}

/// A search that failed is tried again with the next day's round (#673).
#[tokio::test]
async fn a_failed_icon_search_is_tried_again_the_next_day() {
    let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (reachable, count) = (up.clone(), asked.clone());
    let library = icon_library(&["kilo"]);
    let server = Server::with_fetch(std::sync::Arc::new(move |path: &str| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if !reachable.load(std::sync::atomic::Ordering::SeqCst) {
            return None;
        }
        library(path)
    }))
    .await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO board_apps (name, address, created_at)
                 VALUES ('kilo', 'http://kilo.lan', 1)",
                [],
            )
        })
        .await
        .unwrap();
    server.give_icons().await;
    assert_eq!(dashboard_app_icon(&server, "kilo").await, None);
    let failed = asked.load(std::sync::atomic::Ordering::SeqCst);

    // A "day" short enough to wait for.
    let icons = server.icons.clone();
    let running = tokio::spawn(
        icons.keep_giving_every(Duration::from_millis(10), Duration::from_millis(100)),
    );
    wait_until(async || asked.load(std::sync::atomic::Ordering::SeqCst) > failed).await;
    assert_eq!(dashboard_app_icon(&server, "kilo").await, None);
    up.store(true, std::sync::atomic::Ordering::SeqCst);
    wait_until(async || dashboard_app_icon(&server, "kilo").await.is_some()).await;
    running.abort();
}

/// An app someone chose the letter for, on its tile or in the menu, keeps it
/// through every round and a rename, on the dashboard and on its subdomain.
#[tokio::test]
async fn a_chosen_letter_stays() {
    let server = Server::with_fetch(icon_library(&["lima", "mike", "november"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let board = add_dashboard(&server, &mut sam, "Family").await;
    add_tile(
        &server,
        &mut sam,
        &board,
        "kind=app&title=lima&address=https%3A%2F%2Flima.example.com&width=1&height=1&access=same",
    )
    .await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO apps (name, address, upstream, created_at) VALUES
                     ('lima', 'lima.example.com', 'localhost:1', 1),
                     ('mike', 'mike.example.com', 'localhost:2', 1);
                 INSERT INTO board_apps (name, address, created_at)
                     VALUES ('mike', 'https://mike.example.com/', 1);
                 INSERT INTO sidebar_items (kind, target, position, shown, hub_site_id)
                 SELECT 'app', id, 1, 1, hub_site_id FROM apps WHERE name = 'mike';",
            )
        })
        .await
        .unwrap();
    let tile = number(&server, "SELECT id FROM tiles WHERE title = 'lima'").await;
    let row = number(&server, "SELECT id FROM sidebar_items WHERE kind = 'app'").await;
    for (form, id) in [
        ("/admin/dashboard/tile/icon/pick", tile),
        ("/admin/pages/menu/icon/pick", row),
    ] {
        let chosen = server.post(&mut sam, form, &format!("id={id}&icon=")).await;
        assert_eq!(chosen.status, StatusCode::SEE_OTHER, "{}", chosen.body);
    }
    // Renaming puts it on the list too.
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE board_apps SET name = 'november' WHERE name = 'mike'",
                [],
            )
        })
        .await
        .unwrap();
    server.icons.want_missing().await.unwrap();
    server.give_icons().await;
    for name in ["lima", "november"] {
        assert_eq!(dashboard_app_icon(&server, name).await, None);
    }
    for address in ["lima.example.com", "mike.example.com"] {
        assert_eq!(menu_icon(&server, address).await, None);
    }
}

/// With "Download app icons" off a round asks nothing; switching them on again
/// looks for every app without one.
#[tokio::test]
async fn switching_icon_downloads_on_looks_for_the_apps_without_one() {
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    let library = icon_library(&["oscar"]);
    let server = Server::with_fetch(std::sync::Arc::new(move |path: &str| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        library(path)
    }))
    .await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    server.post(&mut sam, "/admin/settings/icons", "").await;
    server
        .post(
            &mut sam,
            "/admin/board-apps",
            "app_name=oscar&app_address=http%3A%2F%2Foscar.lan",
        )
        .await;
    server.give_icons().await;
    server.icons.want_missing().await.unwrap();
    server.give_icons().await;
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);

    server
        .post(&mut sam, "/admin/settings/icons", "icon_downloads=on")
        .await;
    server.give_icons().await;
    assert_eq!(
        dashboard_app_icon(&server, "oscar").await.as_deref(),
        Some("selfhst:oscar")
    );
}

/// An icon left unticked in an import stays off.
#[tokio::test]
async fn an_imports_unticked_icon_stays_off() {
    let server = Server::with_fetch(icon_library(&["lima", "mike"])).await;
    let mut sam = server.signed_in_two_step("Sam", PASSWORD).await;
    let services = b"- Media:\n    - Lima:\n        href: http://lima.lan\n    - Mike:\n        href: http://mike.lan\n";
    let read = server
        .upload(
            &mut sam,
            "/admin/dashboards/import",
            &[Part::File("services", "services.yaml", services)],
        )
        .await;
    let ticket = ticket_in(&read.body);
    server
        .post(
            &mut sam,
            "/admin/dashboards/import/confirm",
            &format!("ticket={ticket}&add=0&add=1&icon=0&dashboard=new"),
        )
        .await;
    server.icons.want_missing().await.unwrap();
    server.give_icons().await;
    assert_eq!(
        dashboard_app_icon(&server, "Lima").await.as_deref(),
        Some("selfhst:lima")
    );
    assert_eq!(dashboard_app_icon(&server, "Mike").await, None);
}
