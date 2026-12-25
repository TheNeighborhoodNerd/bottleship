//! Roadmap step 27b, collections and the Goals plugin, from a browser's side.
//!
//! "Done when": a goals page works with no file edited: the admin types
//! each month's donations into a table, and a public page shows a progress
//! bar that updates at once. The same numbers reach a hosted website through
//! placeholders and a site's own scripts through a public JSON address; a
//! members-only collection never shows to visitors.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, SecretKey};
use bottleship::capabilities::{Capability, Grant, Holder};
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
    events: bottleship::events::Events,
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
        let events = bottleship::events::Events::new(db.clone());
        tokio::spawn(bottleship::api::keep_sending(
            events.clone(),
            db.clone(),
            auth.git_sealer(),
        ));
        let app = router(AppState {
            traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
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
            events: events.clone(),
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
            events,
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

fn address() -> std::net::IpAddr {
    "192.168.1.20".parse().unwrap()
}

impl Server {
    /// Switches the Goals plugin (installed at start, switched off) on.
    async fn goals_on(&self, admin: &Browser) {
        let sam = self.sam(admin).await;
        self.auth
            .install_plugin_files(goals_files(), now())
            .await
            .unwrap();
        assert!(
            self.auth
                .set_plugin_enabled(&sam, "goals", true, address(), now())
                .await
                .unwrap()
        );
    }

    /// Makes "Donations" from the Goals plugin's shape; gives its admin page.
    async fn donations(&self, admin: &mut Browser, access: &str) -> String {
        let made = self
            .post(
                admin,
                "/admin/collections",
                "name=Donations&shape=goals%2Fgoal",
            )
            .await;
        assert!(
            made.location().starts_with("/admin/collection?id="),
            "{}",
            made.body
        );
        let id = made.location()["/admin/collection?id=".len()..]
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let saved = self
            .post(
                admin,
                "/admin/collection/save",
                &format!("id={id}&name=Donations&currency=%24&access={access}&editors=admins"),
            )
            .await;
        assert_eq!(
            saved.location(),
            format!("/admin/collection?id={id}&notice=saved"),
            "{}",
            saved.body
        );
        id
    }

    async fn add_row(&self, browser: &mut Browser, form: &str) -> Answer {
        self.post(
            browser,
            "/collection/row/add",
            &format!("c=donations&{form}"),
        )
        .await
    }

    /// A page "Our goal" at /p/goal, open to everyone, showing the collection.
    async fn goal_page(&self, admin: &Browser) {
        let sam = self.sam(admin).await;
        let form = bottleship::content::PageForm {
            title: "Our goal".into(),
            slug: "goal".into(),
            body: "Help us reach it:\n\n{{block donations}}\n\nThank you!".into(),
            layout: bottleship::content::Layout::Plain,
            draft: false,
            access: bottleship::access::Access::Everyone,
            description: String::new(),
        };
        bottleship::content::Pages::new(self.db.clone())
            .create(&sam, form, true, address(), now())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn the_goals_page_works_with_no_file_edited() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    let list = server.get(&mut admin, "/admin/collections").await;
    assert!(list.body.contains("value=\"goals/goal\""), "{}", list.body);
    server.donations(&mut admin, "everyone").await;
    let settings = server.get(&mut admin, "/admin/collections").await;
    assert!(settings.body.contains("Donations"));

    // Each month's donations, typed into the table.
    let added = server
        .add_row(
            &mut admin,
            "f-name=April&f-goal=300&f-raised=50&f-note=Thanks%2C+all",
        )
        .await;
    assert_eq!(
        added.location(),
        "/collection?c=donations&notice=added",
        "{}",
        added.body
    );
    let added = server
        .add_row(&mut admin, "f-name=May&f-goal=300&f-raised=120.50&first=1")
        .await;
    assert_eq!(added.location(), "/collection?c=donations&notice=added");
    let rows = server.get(&mut admin, "/collection?c=donations").await;
    assert!(rows.body.contains("$120.50"), "{}", rows.body);

    // A public page shows a progress bar for each, newest first.
    server.goal_page(&admin).await;
    let mut visitor = Browser::default();
    let page = server.get(&mut visitor, "/p/goal").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains("bs-block-progress bs-plugin-goals"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("<progress class=\"bs-progress\" value=\"40\" max=\"100\""),
        "{}",
        page.body
    );
    assert!(page.body.contains("$120.50 of $300.00 (40%)"));
    assert!(page.body.contains("$50.00 of $300.00 (16%)"));
    assert!(page.body.find("May").unwrap() < page.body.find("April").unwrap());
    assert!(page.body.contains("Thanks, all"));
    // The Goals plugin's own stylesheet is on the page.
    assert!(page.body.contains("/static/plugins/goals.css"));

    // The same numbers for a site's own scripts.
    let data = server.get(&mut visitor, "/data/donations.json").await;
    assert_eq!(data.header("access-control-allow-origin"), "*");
    let json: serde_json::Value = serde_json::from_str(&data.body).unwrap();
    assert_eq!(json["rows"][0]["raised"], "120.50");
    assert_eq!(json["rows"][1]["name"], "April");

    // The same rows as cards, a chart, and a calendar (this table has no date).
    for (view, wanted) in [
        ("cards", "class=\"cards\""),
        ("chart", "Add a choice, yes/no or date field"),
        ("calendar", "Add a date field"),
    ] {
        let shown = server
            .get(&mut admin, &format!("/collection?c=donations&view={view}"))
            .await;
        assert_eq!(shown.status, StatusCode::OK);
        assert!(shown.body.contains(wanted), "{view}: {}", shown.body);
    }

    // A change shows at once.
    let rows = server.get(&mut admin, "/collection?c=donations").await;
    let row = rows
        .body
        .split("/collection/row?c=donations&amp;row=")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    let saved = server
        .post(
            &mut admin,
            "/collection/row/save",
            &format!("c=donations&row={row}&f-name=May&f-goal=300&f-raised=150"),
        )
        .await;
    assert_eq!(saved.location(), "/collection?c=donations&notice=saved");
    let page = server.get(&mut visitor, "/p/goal").await;
    assert!(
        page.body.contains("$150.00 of $300.00 (50%)"),
        "{}",
        page.body
    );
    let data = server.get(&mut visitor, "/data/donations.json").await;
    assert!(data.body.contains("\"150.00\""));
}

#[tokio::test]
async fn a_members_only_collection_never_shows_to_visitors() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    server.donations(&mut admin, "signed_in").await;
    server
        .add_row(&mut admin, "f-name=May&f-goal=300&f-raised=120")
        .await;
    server.goal_page(&admin).await;

    let mut visitor = Browser::default();
    let page = server.get(&mut visitor, "/p/goal").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("bs-block"), "{}", page.body);
    assert!(!page.body.contains("$120.00"));
    let data = server.get(&mut visitor, "/data/donations.json").await;
    assert_eq!(data.status, StatusCode::NOT_FOUND);
    let missing = server.get(&mut visitor, "/data/nothing.json").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(data.body, missing.body);

    let mut robin = server.member(&mut admin, "robin").await;
    let page = server.get(&mut robin, "/p/goal").await;
    assert!(page.body.contains("$120.00 of $300.00"), "{}", page.body);
    // Members still don't get the JSON: it is for collections open to everyone.
    let data = server.get(&mut robin, "/data/donations.json").await;
    assert_eq!(data.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn editors_change_rows_only_and_others_get_nothing() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    let id = server.donations(&mut admin, "everyone").await;
    let mut robin = server.member(&mut admin, "robin").await;
    let mut kim = server.member(&mut admin, "kim").await;
    let mut visitor = Browser::default();

    // Before anyone is named, members can't reach the rows.
    let refused = server.get(&mut robin, "/collection?c=donations").await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
    let refused = server.add_row(&mut robin, "f-name=X&f-goal=1").await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);

    // A group "Treasurers" with Robin in it may change rows.
    let sam = server.sam(&admin).await;
    let robin_id: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM accounts WHERE username = 'robin'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO groups (name, name_key, created_at) VALUES ('Treasurers', 'treasurers', 1)",
                [],
            )?;
            let group = db.last_insert_rowid();
            db.execute(
                "INSERT INTO group_members (group_id, account_id) VALUES (?1, ?2)",
                (group, robin_id),
            )?;
            Ok(group)
        })
        .await
        .unwrap();
    let group: i64 = server
        .db
        .call(|db| {
            db.query_row("SELECT id FROM groups WHERE name = 'Treasurers'", [], |r| {
                r.get(0)
            })
        })
        .await
        .unwrap();
    let _ = sam;
    let saved = server
        .post(
            &mut admin,
            "/admin/collection/save",
            &format!("id={id}&name=Donations&currency=%24&access=everyone&editors=groups&edit_group={group}"),
        )
        .await;
    assert_eq!(
        saved.location(),
        format!("/admin/collection?id={id}&notice=saved")
    );

    let added = server
        .add_row(&mut robin, "f-name=May&f-goal=300&f-raised=10")
        .await;
    assert_eq!(
        added.location(),
        "/collection?c=donations&notice=added",
        "{}",
        added.body
    );
    let rows = server.get(&mut robin, "/collection?c=donations").await;
    assert!(rows.body.contains("$10.00"));
    assert!(!rows.body.contains("/admin/collection?id="));
    // Robin can't change settings, fields, or delete it.
    for (path, form) in [
        (
            "/admin/collection/save",
            format!("id={id}&name=Mine&currency=%24&access=everyone&editors=signed_in"),
        ),
        (
            "/admin/collection/field/add",
            format!("id={id}&label=Extra&kind=text"),
        ),
        ("/admin/collection/delete", format!("id={id}")),
    ] {
        let sent = server.post(&mut robin, path, &form).await;
        assert_eq!(sent.status, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(
        server
            .get(&mut robin, &format!("/admin/collection?id={id}"))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // Kim, not in the group, and a visitor get nothing.
    assert_eq!(
        server.get(&mut kim, "/collection?c=donations").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server.add_row(&mut kim, "f-name=X").await.status,
        StatusCode::NOT_FOUND
    );
    let visitor_tries = server.get(&mut visitor, "/collection?c=donations").await;
    assert_ne!(visitor_tries.status, StatusCode::OK);
    // Bad values are refused with plain words.
    let bad = server.add_row(&mut robin, "f-name=X&f-goal=-5").await;
    assert_eq!(bad.status, StatusCode::OK);
    assert!(bad.body.contains("Enter an amount"), "{}", bad.body);
    // The activity log names the change but not the values.
    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(
        log.body.contains("Changed a table&#39;s rows")
            || log.body.contains("Changed a table's rows"),
        "{}",
        log.body
    );
}

#[tokio::test]
async fn versions_are_kept_and_put_back_and_the_block_needs_its_plugin() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    let id = server.donations(&mut admin, "everyone").await;
    server
        .add_row(&mut admin, "f-name=May&f-goal=300&f-raised=1")
        .await;
    let collections = bottleship::collections::Collections::new(server.db.clone());
    let collection = collections.by_slug("donations").await.unwrap().unwrap();
    let row = collections.rows(collection.id).await.unwrap()[0].id;
    for raised in 2..=25 {
        let saved = server
            .post(
                &mut admin,
                "/collection/row/save",
                &format!(
                    "c=donations&row={}&f-name=May&f-goal=300&f-raised={raised}",
                    row.get()
                ),
            )
            .await;
        assert_eq!(
            saved.status,
            StatusCode::SEE_OTHER,
            "{raised}: {}",
            saved.body
        );
        assert!(
            saved.headers.contains_key("location"),
            "{raised}: {:?}",
            saved.headers
        );
        assert_eq!(saved.location(), "/collection?c=donations&notice=saved");
    }
    let versions = collections
        .versions(&collection, row)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(versions.len(), 20);
    assert_eq!(versions[0].values["raised"], 2500);
    let oldest = versions.last().unwrap();
    assert_eq!(oldest.values["raised"], 600);
    let restored = server
        .post(
            &mut admin,
            "/collection/row/restore",
            &format!("c=donations&row={}&version={}", row.get(), oldest.id),
        )
        .await;
    assert_eq!(restored.status, StatusCode::SEE_OTHER, "{}", restored.body);
    assert_eq!(
        restored.location(),
        "/collection?c=donations&notice=restored"
    );
    let rows = collections.rows(collection.id).await.unwrap();
    assert_eq!(rows[0].values["raised"], 600);

    // A value put back is checked again against the field as it is now
    // (2026-11-17 review): text kept from a field that is now a link.
    server
        .post(
            &mut admin,
            "/admin/collection/field/add",
            &format!("id={id}&label=Site&kind=text"),
        )
        .await;
    let collection = collections.by_slug("donations").await.unwrap().unwrap();
    let changer = bottleship::collections::Changer {
        account: server.sam(&admin).await.account_id(),
        from: address(),
        via: None,
    };
    collections
        .update_row(
            changer,
            &collection,
            row,
            vec![
                ("name".into(), "May".into()),
                ("goal".into(), "300".into()),
                ("site".into(), "javascript:alert(1)".into()),
            ],
            now(),
        )
        .await
        .unwrap()
        .unwrap();
    let bad = collections
        .versions(&collection, row)
        .await
        .unwrap()
        .unwrap()[0]
        .id;
    server
        .post(
            &mut admin,
            "/admin/collection/field/remove",
            &format!("id={id}&key=site"),
        )
        .await;
    server
        .post(
            &mut admin,
            "/admin/collection/field/add",
            &format!("id={id}&label=Site&kind=link"),
        )
        .await;
    let collection = collections.by_slug("donations").await.unwrap().unwrap();
    assert!(
        collections
            .restore(changer, &collection, row, bad, now())
            .await
            .unwrap()
    );
    let rows = collections.rows(collection.id).await.unwrap();
    assert_eq!(rows[0].values.get("site"), None, "{:?}", rows[0].values);
    assert_eq!(rows[0].values["name"], "May");

    // The progress bar's fields can't be removed; others can.
    let refused = server
        .post(
            &mut admin,
            "/admin/collection/field/remove",
            &format!("id={id}&key=raised"),
        )
        .await;
    assert!(
        refused.body.contains("can't be removed"),
        "{}",
        refused.body
    );
    let added = server
        .post(
            &mut admin,
            "/admin/collection/field/add",
            &format!("id={id}&label=Month+given&kind=date"),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let removed = server
        .post(
            &mut admin,
            "/admin/collection/field/remove",
            &format!("id={id}&key=month-given"),
        )
        .await;
    assert_eq!(removed.status, StatusCode::SEE_OTHER, "{}", removed.body);
    assert_eq!(
        removed.location(),
        format!("/admin/collection?id={id}&notice=saved#fields")
    );

    // Its plugin switched off: the table is kept, the page shows nothing.
    server.goal_page(&admin).await;
    let sam = server.sam(&admin).await;
    server
        .auth
        .set_plugin_enabled(&sam, "goals", false, address(), now())
        .await
        .unwrap();
    let mut visitor = Browser::default();
    let page = server.get(&mut visitor, "/p/goal").await;
    assert!(!page.body.contains("bs-block"));
    assert_eq!(collections.rows(collection.id).await.unwrap().len(), 1);
    // A plain collection needs no plugin: a list of its fields.
    let plain = collections
        .create(&sam, "Opening hours", None, address(), now())
        .await
        .unwrap()
        .unwrap();
    collections
        .add_field(
            &sam,
            plain,
            "Day",
            bottleship::collections::FieldKind::Text,
            address(),
            now(),
        )
        .await
        .unwrap()
        .unwrap();
    let hours = collections.get(plain).await.unwrap().unwrap();
    let changer = bottleship::collections::Changer {
        account: sam.account_id(),
        from: address(),
        via: None,
    };
    collections
        .add_row(
            changer,
            &hours,
            vec![("day".into(), "Mondays 9 to 5".into())],
            false,
            now(),
        )
        .await
        .unwrap()
        .unwrap();
    collections
        .update_settings(
            &sam,
            plain,
            bottleship::collections::Settings {
                name: "Opening hours".into(),
                currency: "$".into(),
                access: bottleship::access::Access::Everyone,
                editors: bottleship::access::Access::Admins,
            },
            address(),
            now(),
        )
        .await
        .unwrap()
        .unwrap();
    let form = bottleship::content::PageForm {
        title: "Hours".into(),
        slug: "hours".into(),
        body: "{{block opening-hours}}".into(),
        layout: bottleship::content::Layout::Plain,
        draft: false,
        access: bottleship::access::Access::Everyone,
        description: String::new(),
    };
    bottleship::content::Pages::new(server.db.clone())
        .create(&sam, form, true, address(), now())
        .await
        .unwrap();
    let page = server.get(&mut visitor, "/p/hours").await;
    assert!(page.body.contains("bs-block-list"), "{}", page.body);
    assert!(page.body.contains("Mondays 9 to 5"));
}

#[tokio::test]
async fn a_hosted_page_fills_placeholders_for_who_may_see_them() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    server.donations(&mut admin, "everyone").await;
    server
        .add_row(
            &mut admin,
            "f-name=%3Cb%3EMay%3C%2Fb%3E&f-goal=300&f-raised=120",
        )
        .await;
    let html = b"<html><body><p>{{bs:donations.raised}} of {{bs:donations.goal}} \
        ({{bs:donations.percent}}%) {{bs:donations.name}} [{{bs:secret.raised}}] {{ vue }}</p></body></html>";
    let added = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.bottleship.lan"),
                Part::File("site_file", "index.html", html),
            ],
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let id = added
        .location()
        .trim_start_matches("/admin/pages/subdomains/website?id=")
        .split('&')
        .next()
        .unwrap()
        .to_string();
    server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/access",
            &format!("id={id}&access=everyone"),
        )
        .await;
    let mut visitor = Browser::default();
    let page = server
        .get_at(&mut visitor, "blog.bottleship.lan", "/")
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body
            .contains("$120.00 of $300.00 (40%) &lt;b&gt;May&lt;/b&gt; [] {{ vue }}"),
        "{}",
        page.body
    );
    assert_eq!(page.header("cache-control"), "no-store");
    assert!(page.header("accept-ranges").is_empty());

    // Members only now: the public site's placeholders go empty.
    let settings_id: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM collections WHERE slug = 'donations'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    server
        .post(
            &mut admin,
            "/admin/collection/save",
            &format!(
                "id={settings_id}&name=Donations&currency=%24&access=signed_in&editors=admins"
            ),
        )
        .await;
    let page = server
        .get_at(&mut visitor, "blog.bottleship.lan", "/")
        .await;
    assert!(
        page.body.contains("<p> of  (%)  [] {{ vue }}</p>"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn a_table_shows_as_cards_a_chart_or_a_calendar_on_a_page_and_in_an_own_html_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    server.donations(&mut admin, "everyone").await;
    server
        .add_row(
            &mut admin,
            "f-name=%3Cb%3EMay%3C%2Fb%3E&f-goal=300&f-raised=120",
        )
        .await;
    server
        .add_row(&mut admin, "f-name=June&f-goal=300&f-raised=80")
        .await;
    // An own HTML site: a chart, a total, a table that doesn't exist, a tag
    // in a comment and one in a script. Everything else is untouched.
    let html = b"<!DOCTYPE html>\n<html><body>\n<h1>Hi &amp; bye</h1>\n\
        <bottleship-block table=\"donations\" view=\"chart\" chart=\"bar\" label=\"name\" value=\"raised\"></bottleship-block>\n\
        <bottleship-block table=\"donations\" view=\"chart\" chart=\"total\" value=\"raised\"></bottleship-block>\n\
        <bottleship-block table=\"nothing\" view=\"list\"></bottleship-block>\n\
        <!-- <bottleship-block table=\"donations\"> --><script>var t = '<bottleship-block table=\"donations\">';</script>\n\
        <p>end</p></body></html>\n";
    let added = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.bottleship.lan"),
                Part::File("site_file", "index.html", html),
            ],
        )
        .await;
    let id = added
        .location()
        .trim_start_matches("/admin/pages/subdomains/website?id=")
        .split('&')
        .next()
        .unwrap()
        .to_string();
    server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/access",
            &format!("id={id}&access=everyone"),
        )
        .await;
    let mut visitor = Browser::default();
    let page = server
        .get_at(&mut visitor, "blog.bottleship.lan", "/")
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body
            .starts_with("<!DOCTYPE html>\n<html><body>\n<h1>Hi &amp; bye</h1>\n<style>"),
        "{}",
        page.body
    );
    // One chart (the total is words); the names inside it have boxes of their own.
    assert_eq!(
        page.body.matches("<svg class=\"bs-embed-chart\"").count(),
        1,
        "{}",
        page.body
    );
    assert!(
        page.body.contains("&lt;b&gt;May&lt;/b&gt;"),
        "{}",
        page.body
    );
    assert!(page.body.contains("$200.00"), "the total: {}", page.body);
    assert!(page.body.contains("<div class=\"bs-embed\"></div>"));
    assert!(
        page.body
            .contains("<!-- <bottleship-block table=\"donations\"> -->")
    );
    assert!(page.body.ends_with("<p>end</p></body></html>\n"));
    assert_eq!(page.header("cache-control"), "no-store");

    // Members only: the tags draw nothing, for a visitor and for the admin's own tab.
    let settings_id: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM collections WHERE slug = 'donations'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    server
        .post(
            &mut admin,
            "/admin/collection/save",
            &format!(
                "id={settings_id}&name=Donations&currency=%24&access=signed_in&editors=admins"
            ),
        )
        .await;
    for browser in [&mut visitor, &mut admin] {
        let page = server.get_at(browser, "blog.bottleship.lan", "/").await;
        assert!(!page.body.contains("<svg"), "{}", page.body);
        assert!(!page.body.contains("May"), "{}", page.body);
    }

    // A simple page: cards for who may see them; a calendar with no date field says why, to admins only.
    server
        .post(
            &mut admin,
            "/admin/collection/save",
            &format!("id={settings_id}&name=Donations&currency=%24&access=everyone&editors=admins"),
        )
        .await;
    let sam = server.sam(&admin).await;
    let form = bottleship::content::PageForm {
        title: "Views".into(),
        slug: "views".into(),
        body: "{{block donations cards}}\n\n{{block donations calendar}}\n\n{{block donations chart bar label=nothing}}".into(),
        layout: bottleship::content::Layout::Plain,
        draft: false,
        access: bottleship::access::Access::Everyone,
        description: String::new(),
    };
    bottleship::content::Pages::new(server.db.clone())
        .create(&sam, form, true, address(), now())
        .await
        .unwrap();
    let mut stranger = Browser::default();
    let page = server.get(&mut stranger, "/p/views").await;
    assert!(page.body.contains("bs-embed-cards"), "{}", page.body);
    assert!(
        page.body.contains("&lt;b&gt;May&lt;/b&gt;"),
        "{}",
        page.body
    );
    assert!(
        !page.body.contains("Only admins see this note"),
        "{}",
        page.body
    );
    let page = server.get(&mut admin, "/p/views").await;
    assert!(
        page.body.contains("Only admins see this note"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn ready_made_tables_work_and_start_for_admins_only() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let list = server.get(&mut admin, "/admin/collections").await;
    for word in ["Events: a name", "Goals: a goal", "Opening hours: a day"] {
        assert!(list.body.contains(word), "{}", list.body);
    }
    for _ in 0..2 {
        let made = server
            .post(&mut admin, "/admin/collections/ready", "ready=events")
            .await;
        assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    }
    server
        .post(&mut admin, "/admin/collections/ready", "ready=goals")
        .await;
    server
        .post(
            &mut admin,
            "/admin/collections/ready",
            "ready=opening-hours",
        )
        .await;
    let names: Vec<(String, String)> = server
        .db
        .read(|db| {
            db.prepare("SELECT name, slug FROM collections ORDER BY id")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .await
        .unwrap();
    let names: Vec<&str> = names.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Events", "Events 2", "Goals", "Opening hours"]);
    // Admins only to start: a visitor and a member get nothing.
    let mut visitor = Browser::default();
    let data = server.get(&mut visitor, "/data/events.json").await;
    assert_eq!(data.status, StatusCode::NOT_FOUND);
    // The events table has a date, so a calendar line is offered on its page.
    let page = server.get(&mut admin, "/collection?c=events").await;
    assert!(
        page.body.contains("{{block events calendar}}"),
        "{}",
        page.body
    );
    assert!(
        page.body.contains(
            "&lt;bottleship-block table=&quot;events&quot; view=&quot;calendar&quot;&gt;"
        ),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn a_dates_time_has_its_own_box_and_survives_an_edit() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .post(&mut admin, "/admin/collections/ready", "ready=events")
        .await;
    let added = server
        .post(
            &mut admin,
            "/collection/row/add",
            "c=events&f-name=Walk&f-starts=2026-12-28&t-starts=18%3A30",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let row: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM collection_rows", [], |r| r.get(0)))
        .await
        .unwrap();
    // The edit form splits the two, so saving it keeps both.
    let edit = server
        .get(&mut admin, &format!("/collection/row?c=events&row={row}"))
        .await;
    for value in ["value=\"2026-12-28\"", "value=\"18:30\""] {
        assert!(edit.body.contains(value), "{}", edit.body);
    }
    let list = server.get(&mut admin, "/collection?c=events").await;
    assert!(list.body.contains("2026-12-28 18:30"), "{}", list.body);
    // A time with no day is refused.
    let refused = server
        .post(
            &mut admin,
            "/collection/row/add",
            "c=events&f-name=Later&f-starts=&t-starts=10%3A00",
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
}

/// The library's Goals plugin's files (step 32: no longer built in).
fn goals_files() -> Vec<(String, Vec<u8>)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/library/goals/");
    ["plugin.json", "collections/goal.json", "style.css"]
        .iter()
        .map(|path| {
            (
                (*path).to_string(),
                std::fs::read(format!("{root}{path}")).unwrap(),
            )
        })
        .collect()
}

// ----- Bottleship's API (step 35) -------------------------------------------

/// Makes a program's token holding `grants`; gives its number and text.
async fn program_token(
    server: &Server,
    name: &str,
    grants: &[(Capability, &str)],
) -> (i64, String) {
    let name = name.to_string();
    let grants: Vec<Grant> = grants.iter().map(|(c, t)| Grant::new(*c, t)).collect();
    server
        .db
        .call(move |db| {
            let (id, token) = bottleship::tokens::make(
                db,
                &name,
                bottleship::tokens::Power::Program,
                None,
                1,
                None,
                now(),
            )?
            .unwrap();
            bottleship::capabilities::set_grants(db, &Holder::Token(id), &grants, now())?;
            Ok((id, token))
        })
        .await
        .unwrap()
}

async fn api(
    server: &Server,
    method: Method,
    path: &str,
    token: Option<&str>,
    body: &str,
) -> Answer {
    let bearer = token.map(|token| format!("Bearer {token}"));
    let mut headers: Vec<(&str, &str)> = vec![("content-type", "application/json")];
    if let Some(bearer) = &bearer {
        headers.push(("authorization", bearer));
    }
    server
        .send(
            &mut Browser::default(),
            method,
            BOTTLESHIP,
            path,
            &headers,
            body.as_bytes().to_vec(),
        )
        .await
}

#[tokio::test]
async fn a_program_uses_only_the_capabilities_its_token_holds() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    server.donations(&mut admin, "everyone").await;
    let (_, writer) = program_token(
        &server,
        "Tablet",
        &[
            (Capability::ReadCollection, "donations"),
            (Capability::WriteCollection, "donations"),
        ],
    )
    .await;
    let (reader_id, reader) = program_token(
        &server,
        "Screen",
        &[(Capability::ReadCollection, "donations")],
    )
    .await;

    let me = api(&server, Method::GET, "/api/v1/me", Some(&writer), "").await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    assert!(
        me.body.contains("\"name\":\"Tablet\"") && me.body.contains("write_collection"),
        "{}",
        me.body
    );

    // Add, read, change, delete a row.
    let path = "/api/v1/collections/donations/rows";
    let added = api(
        &server,
        Method::POST,
        path,
        Some(&writer),
        r#"{"values":{"name":"May","goal":"100","raised":"40"}}"#,
    )
    .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    let id: i64 = added
        .body
        .trim_start_matches("{\"id\":")
        .trim_end_matches('}')
        .parse()
        .unwrap();
    let read = api(&server, Method::GET, path, Some(&reader), "").await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(read.body.contains("\"May\""), "{}", read.body);
    // The page shows the row too.
    let page = server.get(&mut admin, "/admin/collections").await;
    assert_eq!(page.status, StatusCode::OK);
    let changed = api(
        &server,
        Method::PUT,
        &format!("{path}/{id}"),
        Some(&writer),
        r#"{"values":{"name":"May","goal":"100","raised":"60"}}"#,
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    let bad = api(
        &server,
        Method::POST,
        path,
        Some(&writer),
        r#"{"values":{"name":"June","goal":"lots"}}"#,
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let garbled = api(&server, Method::POST, path, Some(&writer), "not json").await;
    assert_eq!(garbled.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Only what it holds: the reader can't write; nobody sees other things.
    let refused = api(
        &server,
        Method::POST,
        path,
        Some(&reader),
        r#"{"values":{"name":"X"}}"#,
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let elsewhere = api(
        &server,
        Method::GET,
        "/api/v1/collections/secret/rows",
        Some(&writer),
        "",
    )
    .await;
    assert_eq!(elsewhere.status, StatusCode::FORBIDDEN);
    let app = api(
        &server,
        Method::GET,
        "/api/v1/connections/1/read",
        Some(&writer),
        "",
    )
    .await;
    assert_eq!(app.status, StatusCode::FORBIDDEN);
    let none = api(&server, Method::GET, path, None, "").await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    // A site upload token is no program token, and a cookie counts for nothing.
    let by_cookie = server.get(&mut admin, path).await;
    assert_eq!(by_cookie.status, StatusCode::UNAUTHORIZED);

    let deleted = api(
        &server,
        Method::DELETE,
        &format!("{path}/{id}"),
        Some(&writer),
        "",
    )
    .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.body);
    let after = api(&server, Method::GET, path, Some(&reader), "").await;
    assert!(!after.body.contains("\"May\""), "{}", after.body);

    // Revoked: refused.
    server
        .db
        .call(move |db| bottleship::tokens::revoke(db, reader_id, now()))
        .await
        .unwrap();
    let revoked = api(&server, Method::GET, path, Some(&reader), "").await;
    assert_eq!(revoked.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn programs_are_sent_the_events_they_may_hear_signed() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = Server::new().await;
    // Events from setting up (Sam joining) go out before the programs exist.
    server.events.deliver().await.unwrap();
    // A pretend program, keeping what it is sent.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (heard_tx, mut heard) = tokio::sync::mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let heard_tx = heard_tx.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 8192];
                let n = tcp.read(&mut buffer).await.unwrap_or(0);
                let _ = heard_tx.send(String::from_utf8_lossy(&buffer[..n]).to_string());
                let _ = tcp
                    .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .await;
            });
        }
    });
    let url = format!("http://127.0.0.1:{port}/bottleship/events");
    let (id, _) = program_token(&server, "Tablet", &[(Capability::HearEvents, "app_down")]).await;
    let (other, _) = program_token(
        &server,
        "Doorbell",
        &[(Capability::HearEvents, "member_joined")],
    )
    .await;
    let sealer = server.auth.git_sealer();
    for token in [id, other] {
        let sealed = sealer
            .seal(token, bottleship::tokens::EVENTS_SECRET, "s3cret")
            .unwrap();
        let url = url.clone();
        server
            .db
            .call(move |db| bottleship::tokens::set_events(db, token, &url, &sealed))
            .await
            .unwrap();
    }
    server
        .db
        .call(|db| {
            bottleship::events::record(db, bottleship::events::EventKind::AppDown, "Sonarr", now())
        })
        .await
        .unwrap();
    server.events.deliver().await.unwrap();
    // The sender looks up who hears an event a moment after it is delivered,
    // so Sam joining can still reach the doorbell: that one is passed over.
    let late = |got: &str| got.contains("\"event\":\"member_joined\"") && got.contains("\"Sam\"");
    let got = loop {
        let got = tokio::time::timeout(std::time::Duration::from_secs(5), heard.recv())
            .await
            .unwrap()
            .unwrap();
        if !late(&got) {
            break got;
        }
    };
    assert!(got.starts_with("POST /bottleship/events "), "{got}");
    let body = got.split("\r\n\r\n").nth(1).unwrap();
    assert!(
        body.contains("\"event\":\"app_down\"") && body.contains("Sonarr"),
        "{body}"
    );
    let signed = bottleship::api::signature("s3cret", body).unwrap();
    assert!(
        got.to_lowercase()
            .contains(&format!("x-bottleship-signature: {signed}")),
        "{got}"
    );
    // The doorbell hears only people joining: nothing more arrives.
    while let Ok(more) =
        tokio::time::timeout(std::time::Duration::from_millis(500), heard.recv()).await
    {
        assert!(more.as_deref().is_some_and(late), "{more:?}");
    }
}

#[tokio::test]
async fn a_collection_made_again_with_the_same_name_doesnt_inherit_grants() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    server.donations(&mut admin, "everyone").await;
    let (_, token) = program_token(
        &server,
        "Tablet",
        &[(Capability::ReadCollection, "donations")],
    )
    .await;
    let path = "/api/v1/collections/donations/rows";
    assert_eq!(
        api(&server, Method::GET, path, Some(&token), "")
            .await
            .status,
        StatusCode::OK
    );
    server
        .db
        .call(|db| db.execute("DELETE FROM collections WHERE slug = 'donations'", []))
        .await
        .unwrap();
    server.donations(&mut admin, "admins").await;
    let again = api(&server, Method::GET, path, Some(&token), "").await;
    assert_eq!(again.status, StatusCode::FORBIDDEN, "{}", again.body);
    let me = api(&server, Method::GET, "/api/v1/me", Some(&token), "").await;
    assert!(!me.body.contains("donations"), "{}", me.body);
}

#[tokio::test]
async fn wrong_api_tokens_block_and_can_be_unblocked() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let (_, good_token) = program_token(&server, "Tablet", &[]).await;
    let wrong = "bst_0000000000000000000000000000000000000000000";

    for _ in 0..10 {
        let answer = api(&server, Method::GET, "/api/v1/me", Some(wrong), "").await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    }
    let stopped = api(&server, Method::GET, "/api/v1/me", Some(wrong), "").await;
    assert_eq!(stopped.status, StatusCode::TOO_MANY_REQUESTS);

    // A good program token from the same IP still succeeds.
    let ok = api(&server, Method::GET, "/api/v1/me", Some(&good_token), "").await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);

    // The blocked IP appears on /admin/activity and can be unblocked via UI.
    let log = server.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("192.168.1.20"), "{}", log.body);
    let lifted = server
        .post(
            &mut admin,
            "/admin/activity/unblock",
            "address=192.168.1.20",
        )
        .await;
    assert_eq!(lifted.location(), "/admin/activity?notice=unblocked");
    let after = api(&server, Method::GET, "/api/v1/me", Some(wrong), "").await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_table_can_have_choice_long_text_and_required_fields() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let made = server
        .post(&mut admin, "/admin/collections", "name=Sign-ups")
        .await;
    assert!(
        made.location().starts_with("/admin/collection?id="),
        "{}",
        made.body
    );
    let id = made.location()["/admin/collection?id=".len()..]
        .split('&')
        .next()
        .unwrap()
        .to_string();
    let add = |form: &str| format!("id={id}&{form}");

    // A choice needs 2 to 30 different choices; a duplicate is refused.
    let refused = server
        .post(
            &mut admin,
            "/admin/collection/field/add",
            &add("label=Shift&kind=choice&options=Morning"),
        )
        .await;
    assert!(
        refused.body.contains("Write 2 to 30 choices"),
        "{}",
        refused.body
    );
    let refused = server
        .post(
            &mut admin,
            "/admin/collection/field/add",
            &add("label=Shift&kind=choice&options=Morning%0D%0Amorning"),
        )
        .await;
    assert!(refused.body.contains("Write 2 to 30 choices"));
    for form in [
        "label=Name&kind=text&required=1",
        "label=Shift&kind=choice&options=Morning%0D%0AEvening",
        "label=Notes&kind=long_text",
    ] {
        let done = server
            .post(&mut admin, "/admin/collection/field/add", &add(form))
            .await;
        assert!(done.location().contains("saved"), "{form}: {}", done.body);
    }
    let settings = server
        .get(&mut admin, &format!("/admin/collection?id={id}"))
        .await;
    assert!(settings.body.contains("Choice from a list") && settings.body.contains("Long text"));

    let slug = "sign-ups";
    let rows = server
        .get(&mut admin, &format!("/collection?c={slug}"))
        .await;
    assert_eq!(rows.status, StatusCode::OK, "{}", rows.body);
    // The form offers the choices as a list and long text as a big box.
    assert!(
        rows.body.contains("<option value=\"Morning\""),
        "{}",
        rows.body
    );
    assert!(rows.body.contains("rows=\"8\""));

    let row = |form: &str| format!("c={slug}&{form}");
    let ok = server
        .post(
            &mut admin,
            "/collection/row/add",
            &row("f-name=Sam&f-shift=Morning&f-notes=line+one%0D%0Aline+two"),
        )
        .await;
    assert_eq!(
        ok.location(),
        format!("/collection?c={slug}&notice=added"),
        "{}",
        ok.body
    );
    // A required field left empty, and a choice that isn't offered, are refused.
    let missing = server
        .post(
            &mut admin,
            "/collection/row/add",
            &row("f-name=&f-shift=Morning"),
        )
        .await;
    assert!(
        missing.body.contains("This one has to be filled in."),
        "{}",
        missing.body
    );
    let wrong = server
        .post(
            &mut admin,
            "/collection/row/add",
            &row("f-name=Alex&f-shift=Night"),
        )
        .await;
    assert!(
        wrong.body.contains("Pick one of the choices."),
        "{}",
        wrong.body
    );
    // An empty choice is fine when the field isn't required.
    let empty = server
        .post(
            &mut admin,
            "/collection/row/add",
            &row("f-name=Alex&f-shift="),
        )
        .await;
    assert_eq!(
        empty.location(),
        format!("/collection?c={slug}&notice=added")
    );

    let rows = server
        .get(&mut admin, &format!("/collection?c={slug}"))
        .await;
    assert!(
        rows.body.contains("Sam") && rows.body.contains("Morning") && rows.body.contains("Alex")
    );
    assert!(!rows.body.contains("Night"));
}

#[tokio::test]
async fn a_tables_rows_can_be_searched_sorted_and_filtered_and_keep_their_order_otherwise() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let made = server
        .post(&mut admin, "/admin/collections", "name=Sign-ups")
        .await;
    let id = made.location()["/admin/collection?id=".len()..]
        .split('&')
        .next()
        .unwrap()
        .to_string();
    for form in [
        "label=Name&kind=text",
        "label=Shift&kind=choice&options=Morning%0D%0AEvening",
        "label=Paid&kind=money",
    ] {
        server
            .post(
                &mut admin,
                "/admin/collection/field/add",
                &format!("id={id}&{form}"),
            )
            .await;
    }
    for form in [
        "f-name=Sam&f-shift=Morning&f-paid=10",
        "f-name=Robin&f-shift=Evening&f-paid=2.50",
        "f-name=Alex&f-shift=Morning&f-paid=999",
    ] {
        server
            .post(
                &mut admin,
                "/collection/row/add",
                &format!("c=sign-ups&{form}"),
            )
            .await;
    }
    let order = |body: &str| -> Vec<usize> {
        ["Sam", "Robin", "Alex"]
            .iter()
            .map(|name| body.find(&format!("<td>{name}</td>")).unwrap_or(usize::MAX))
            .collect()
    };
    // As it was: in the order they were added, with Move buttons.
    let plain = server.get(&mut admin, "/collection?c=sign-ups").await;
    let o = order(&plain.body);
    assert!(o[0] < o[1] && o[1] < o[2], "{o:?}");
    assert!(
        plain.body.contains("Showing 3 of 3 rows.") && plain.body.contains("name=\"direction\"")
    );
    // Sorted by the money amount, by size (not as words): 2.50, 10, 999.
    let by_paid = server
        .get(&mut admin, "/collection?c=sign-ups&sort=paid&dir=up")
        .await;
    let o = order(&by_paid.body);
    assert!(o[1] < o[0] && o[0] < o[2], "{o:?}");
    assert!(by_paid.body.contains("aria-sort=\"ascending\""));
    assert!(
        !by_paid.body.contains("name=\"direction\""),
        "no Move buttons while the view is changed"
    );
    // Search and filter.
    let found = server
        .get(&mut admin, "/collection?c=sign-ups&q=ROBIN")
        .await;
    assert!(found.body.contains("<td>Robin</td>") && !found.body.contains("<td>Sam</td>"));
    assert!(found.body.contains("Showing 1 of 3 rows."));
    let morning = server
        .get(&mut admin, "/collection?c=sign-ups&only=shift%3DMorning")
        .await;
    assert!(morning.body.contains("<td>Sam</td>") && morning.body.contains("<td>Alex</td>"));
    assert!(!morning.body.contains("<td>Robin</td>"));
    assert!(
        morning
            .body
            .contains("<option value=\"shift=Morning\" selected>"),
        "{}",
        morning.body
    );
    let none = server.get(&mut admin, "/collection?c=sign-ups&q=zzz").await;
    assert!(none.body.contains("No row matches."));
    // Made-up fields and text are harmless.
    let odd = server
        .get(
            &mut admin,
            "/collection?c=sign-ups&sort=password&only=name%3Dx&q=%3Cscript%3E",
        )
        .await;
    assert_eq!(odd.status, StatusCode::OK);
    assert!(
        odd.body.contains("value=\"&lt;script&gt;\"") && !odd.body.contains("value=\"<script>")
    );
}

#[tokio::test]
async fn a_table_goes_out_and_comes_in_as_a_spreadsheet_all_or_nothing() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let made = server
        .post(&mut admin, "/admin/collections", "name=Sign-ups")
        .await;
    let id = made.location()["/admin/collection?id=".len()..]
        .split('&')
        .next()
        .unwrap()
        .to_string();
    for form in [
        "label=Name&kind=text&required=1",
        "label=Shift&kind=choice&options=Morning%0D%0AEvening",
        "label=Paid&kind=money",
    ] {
        server
            .post(
                &mut admin,
                "/admin/collection/field/add",
                &format!("id={id}&{form}"),
            )
            .await;
    }
    // Good file: headings in another order, an extra column, a formula-looking name.
    let good = b"paid,Name,Colour,Shift\r\n12.50,\"Smith, J\",red,Morning\r\n,=1+1,blue,\r\n";
    let id2 = id.clone();
    let answer = server
        .upload(
            &mut admin,
            "/admin/collection/import",
            &[Part::Text("id", &id2), Part::File("file", "rows.csv", good)],
        )
        .await;
    assert_eq!(
        answer.location(),
        format!("/admin/collection?id={id}&notice=imported&n=2#sheet-heading"),
        "{}",
        answer.body
    );
    let settings = server
        .get(
            &mut admin,
            &format!("/admin/collection?id={id}&notice=imported&n=2"),
        )
        .await;
    assert!(settings.body.contains("Added 2 rows."));
    // Out again: our own file reads back, and the formula is guarded on the way out.
    let out = server
        .get(&mut admin, "/collection/export?c=sign-ups")
        .await;
    assert_eq!(out.status, StatusCode::OK);
    assert!(out.body.starts_with("Name,Shift,Paid\r\n"), "{}", out.body);
    assert!(out.body.contains("\"Smith, J\",Morning,12.50\r\n"));
    assert!(
        out.body.contains("'=1+1"),
        "a formula goes out guarded: {}",
        out.body
    );
    assert_eq!(out.header("content-type"), "text/csv; charset=utf-8");
    assert!(out.header("content-disposition").contains("sign-ups.csv"));
    // All or nothing: a bad choice on line 3 adds none (not even line 2).
    let bad = b"Name,Shift\r\nAlex,Morning\r\nRobin,Night\r\n";
    let answer = server
        .upload(
            &mut admin,
            "/admin/collection/import",
            &[Part::Text("id", &id), Part::File("file", "rows.csv", bad)],
        )
        .await;
    assert!(
        answer
            .location()
            .contains("notice=import_row&line=3&field=shift&why=choice"),
        "{}",
        answer.location()
    );
    let shown = server.get(&mut admin, answer.location()).await;
    assert!(
        shown.body.contains("Line 3 of the file was refused:")
            && shown.body.contains("Pick one of the choices.")
    );
    assert!(shown.body.contains("Nothing was added."));
    let rows = server.get(&mut admin, "/collection?c=sign-ups").await;
    assert!(rows.body.contains("Showing 2 of 2 rows."), "{}", rows.body);
    // A required field left empty, a file that isn't text, no known heading, no file.
    for (file, want) in [
        (&b"Name\r\n\r\n"[..], "import_empty"),
        (&b"Name,Shift\r\n,Morning\r\n"[..], "why=required"),
        (&[0xff, 0xfe, 0x00][..], "import_not_text"),
        (&b"Colour\r\nred\r\n"[..], "import_no_column"),
        (&b"Name\r\n\"open\r\n"[..], "import_bad_quote"),
    ] {
        let answer = server
            .upload(
                &mut admin,
                "/admin/collection/import",
                &[Part::Text("id", &id), Part::File("file", "x.csv", file)],
            )
            .await;
        assert!(
            answer.location().contains(want),
            "{want}: {}",
            answer.location()
        );
    }
    let nofile = server
        .upload(
            &mut admin,
            "/admin/collection/import",
            &[Part::Text("id", &id)],
        )
        .await;
    assert!(nofile.location().contains("import_nofile"));
    // Only admins import; a signed-out visitor can't download.
    let visitor = server
        .get(&mut Browser::default(), "/collection/export?c=sign-ups")
        .await;
    assert_ne!(visitor.status, StatusCode::OK);
}

#[tokio::test]
async fn a_donation_site_notice_adds_a_row_and_keeps_only_the_listed_parts() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    let id = server.donations(&mut admin, "everyone").await;
    // Off until turned on: nothing outside can add a row.
    let mut site = Browser::default();
    let notice = |secret: &str| format!("/notice/{secret}");
    let nobody = "0".repeat(64);
    let refused = server
        .send(
            &mut site,
            Method::POST,
            BOTTLESHIP,
            &notice(&nobody),
            &[],
            b"{}".to_vec(),
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);

    // A mapping that names no field of the table is refused.
    let bad = server
        .post(
            &mut admin,
            "/admin/collection/notice",
            &format!("id={id}&do=on&mapping=nothing%3Dx&token=kofi-token"),
        )
        .await;
    assert!(
        bad.body.contains("Each line must be a field"),
        "{}",
        bad.body
    );
    // Turned on: the secret address is shown once.
    let on = server
        .post(
            &mut admin,
            "/admin/collection/notice",
            &format!("id={id}&do=on&mapping=name%3Dtype%0Araised%3Damount&token=kofi-token"),
        )
        .await;
    let secret: String = on
        .body
        .split("/notice/")
        .nth(1)
        .unwrap_or_default()
        .chars()
        .take(64)
        .collect();
    assert_eq!(secret.len(), 64, "{}", on.body);

    let sent = |token: &str| {
        serde_json::json!({
            "verification_token": token, "type": "Donation", "amount": "12.50",
            "from_name": "Jo Donor", "email": "jo@example.com", "message": "Keep it up"
        })
        .to_string()
        .into_bytes()
    };
    // A wrong token is refused and adds nothing.
    let wrong = server
        .send(
            &mut site,
            Method::POST,
            BOTTLESHIP,
            &notice(&secret),
            &[],
            sent("nope"),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    // The right one adds a row.
    let right = server
        .send(
            &mut site,
            Method::POST,
            BOTTLESHIP,
            &notice(&secret),
            &[],
            sent("kofi-token"),
        )
        .await;
    assert_eq!(right.status, StatusCode::OK, "{}", right.body);
    let rows = server.get(&mut admin, "/collection?c=donations").await;
    assert!(
        rows.body.contains("Donation") && rows.body.contains("12.50"),
        "{}",
        rows.body
    );
    // Nothing off the list was kept, in the table or anywhere else.
    for kept in ["Jo Donor", "jo@example.com", "Keep it up"] {
        assert!(!rows.body.contains(kept), "{kept}");
    }
    let stored: String = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT group_concat(fields) FROM collection_rows",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert!(
        !stored.contains("Jo Donor") && !stored.contains("jo@example.com"),
        "{stored}"
    );
    // Turned off, the address no longer works.
    server
        .post(
            &mut admin,
            "/admin/collection/notice",
            &format!("id={id}&do=off"),
        )
        .await;
    let off = server
        .send(
            &mut site,
            Method::POST,
            BOTTLESHIP,
            &notice(&secret),
            &[],
            sent("kofi-token"),
        )
        .await;
    assert_eq!(off.status, StatusCode::NOT_FOUND);
    // Turning it on and off each left a line in the activity log (and the
    // refused try before did not).
    let lines: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity
                  WHERE event = 'collection_changed' AND after LIKE 'incoming notices%'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(lines, 2);
}

#[tokio::test]
async fn a_table_view_or_tag_shows_nothing_while_its_plugin_is_off() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server.goals_on(&admin).await;
    server.donations(&mut admin, "everyone").await;
    server
        .add_row(&mut admin, "f-name=Maymonth&f-goal=300&f-raised=120")
        .await;
    let sam = server.sam(&admin).await;
    let form = bottleship::content::PageForm {
        title: "Views".into(),
        slug: "views".into(),
        body: "{{block donations cards}}".into(),
        layout: bottleship::content::Layout::Plain,
        draft: false,
        access: bottleship::access::Access::Everyone,
        description: String::new(),
    };
    bottleship::content::Pages::new(server.db.clone())
        .create(&sam, form, true, address(), now())
        .await
        .unwrap();
    let html = b"<!DOCTYPE html><html><body><bottleship-block table=\"donations\" view=\"cards\"></bottleship-block><p>[{{bs:donations.name}}]</p></body></html>";
    let added = server
        .upload(
            &mut admin,
            "/admin/pages/subdomains/website/add",
            &[
                Part::Text("address", "blog.bottleship.lan"),
                Part::File("site_file", "index.html", html),
            ],
        )
        .await;
    let id = added
        .location()
        .trim_start_matches("/admin/pages/subdomains/website?id=")
        .split('&')
        .next()
        .unwrap()
        .to_string();
    server
        .post(
            &mut admin,
            "/admin/pages/subdomains/website/access",
            &format!("id={id}&access=everyone"),
        )
        .await;
    let mut visitor = Browser::default();
    // On: both show the row, and so do a placeholder and the table's JSON.
    assert!(
        server
            .get(&mut visitor, "/p/views")
            .await
            .body
            .contains("Maymonth")
    );
    let site = server
        .get_at(&mut visitor, "blog.bottleship.lan", "/")
        .await;
    assert!(site.body.contains("[Maymonth]"), "{}", site.body);
    let json = server.get(&mut visitor, "/data/donations.json").await;
    assert_eq!(json.status, StatusCode::OK, "{}", json.body);
    assert!(json.body.contains("Maymonth"), "{}", json.body);
    assert!(
        server
            .get_at(&mut visitor, "blog.bottleship.lan", "/")
            .await
            .body
            .contains("Maymonth")
    );
    // Off: the table is kept, but neither the line nor the tag shows it.
    server
        .auth
        .set_plugin_enabled(&sam, "goals", false, address(), now())
        .await
        .unwrap();
    let page = server.get(&mut visitor, "/p/views").await;
    assert!(!page.body.contains("Maymonth"), "{}", page.body);
    let site = server
        .get_at(&mut visitor, "blog.bottleship.lan", "/")
        .await;
    assert!(!site.body.contains("Maymonth"), "{}", site.body);
    // The placeholder is empty, and the table's JSON address says "not found".
    assert!(site.body.contains("<p>[]</p>"), "{}", site.body);
    let json = server.get(&mut visitor, "/data/donations.json").await;
    assert_eq!(json.status, StatusCode::NOT_FOUND, "{}", json.body);
}
