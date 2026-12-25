//! `{{status <name>}}` on a page (#323): one status check drawn into a
//! page's text, for whoever may open the page.
//!
//! The owner's hard rules, tested here: members never get admin data; uptime
//! reaches people only by an admin's paste; plugins can never place or show
//! uptime.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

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
const ORCHARD: &str = "orchard.example";
const PASSWORD: &str = "correct horse battery";
const ADDRESS: &str = "192.168.1.20:50000";
const BOUNDARY: &str = "----bottleship-test-boundary";
/// A website check's address: it must never reach a page.
const SECRET_ADDRESS: &str = "https://site.example.org/private-path-4821";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn location(&self) -> &str {
        self.headers
            .get("location")
            .map(|value| value.to_str().unwrap())
            .unwrap_or("")
    }
}

#[derive(Default)]
struct Browser {
    cookies: std::collections::HashMap<String, String>,
}

struct Server {
    app: Router,
    auth: Auth,
    db: bottleship::db::Db,
    caddy: bottleship::caddy::Caddy,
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

/// A plain (unpacked) zip, written here so the test doesn't trust
/// Bottleship's own reader to check Bottleship's own reader.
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

impl Server {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(folder.path().to_path_buf());
        let db = bottleship::db::open(&config).await.unwrap();
        db.call(|db| bottleship::features::Features::ALL.write(db))
            .await
            .unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let caddy = bottleship::caddy::Caddy::new(db.clone(), Default::default());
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
            proxy_key: Mutex::new(None),
            _folder: folder,
        }
    }

    /// Bottleship online at example.com, so requests arrive through Caddy
    /// and each site answers at its own domain.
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
        }
    }

    async fn get(&self, browser: &mut Browser, path: &str) -> Answer {
        self.get_at(browser, BOTTLESHIP, path).await
    }

    async fn get_at(&self, browser: &mut Browser, host: &str, path: &str) -> Answer {
        self.send(browser, Method::GET, host, path, &[], Vec::new())
            .await
    }

    async fn post(&self, browser: &mut Browser, path: &str, form: &str) -> Answer {
        let host = if self.proxy_key.lock().unwrap().is_some() {
            ONLINE
        } else {
            BOTTLESHIP
        };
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

    /// A Co-Admin, Pat, signed in with a password only. Turning two-factor
    /// on signs out an account's other browsers (#390), so the password-only
    /// admin beside a two-step Sam is another person.
    async fn pat_password_only(&self) -> Browser {
        let from = "192.168.1.20".parse().unwrap();
        let at = bottleship::web::now();
        let LoginOutcome::LoggedIn(done) = self
            .auth
            .start_login("Sam", PASSWORD, from, at)
            .await
            .unwrap()
        else {
            panic!("expected to be signed in");
        };
        let bottleship::auth::Session::Admin(admin) = &done.session else {
            panic!("expected an admin");
        };
        self.auth
            .create_account(
                admin,
                "Pat",
                "a starting password",
                bottleship::auth::Role::Admin,
                at,
            )
            .await
            .unwrap();
        let mut pat = self.signed_in("Pat", "a starting password").await;
        let chosen = self
            .post(
                &mut pat,
                "/account/password",
                &format!(
                    "current_password=a+starting+password&new_password={0}&new_password_again={0}",
                    PASSWORD.replace(' ', "+")
                ),
            )
            .await;
        assert_eq!(chosen.status, StatusCode::SEE_OTHER, "{}", chosen.body);
        pat
    }

    /// Sam, with two-factor set up and signed in with a code.
    async fn sam_two_step(&self) -> Browser {
        let from = "192.168.1.20".parse().unwrap();
        let at = bottleship::web::now();
        let LoginOutcome::LoggedIn(done) = self
            .auth
            .start_login("Sam", PASSWORD, from, at)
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
                &format!("username=Sam&password={}", PASSWORD.replace(' ', "+")),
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

    async fn make_group(&self, admin: &mut Browser, name: &str) -> i64 {
        self.post(admin, "/admin/users/groups", &format!("name={name}"))
            .await;
        let page = self.get(admin, "/admin/users/new").await;
        let marker = "value=\"";
        let at = page.body.find(&format!(">{name}<")).unwrap();
        let before = &page.body[..at];
        let start = before.rfind(marker).unwrap() + marker.len();
        before[start..start + before[start..].find('"').unwrap()]
            .parse()
            .unwrap()
    }

    /// A member with their own password, signed in.
    async fn member(&self, admin: &mut Browser, name: &str, group: Option<i64>) -> Browser {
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
        let mut browser = self.signed_in(name, "a starting password").await;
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

    /// A check, written straight to the database. `up` 1, 0 or none yet;
    /// `seen_ago` is how long ago a round last found it.
    async fn monitor(&self, name: &str, address: &str, up: Option<i64>, skip: bool, seen_ago: i64) {
        let (name, address) = (name.to_string(), address.to_string());
        let at = now();
        self.db
            .call(move |db| {
                db.execute(
                    "INSERT INTO monitors (address, name, up, since, misses, checked_at, last_ms, skip, on_status, seen_at)
                     VALUES (?1, ?2, ?3, ?4, 0, ?4, 12, ?5, 0, ?6)",
                    (&address, &name, up, at - 600, i64::from(skip), at - seen_ago),
                )?;
                // 198 of 200 checks answered: 99.00% over the month.
                db.execute(
                    "INSERT INTO uptime_days (address, day, checks, ups, total_ms)
                     VALUES (?1, ?2, 200, 198, 2400)",
                    (&address, at.div_euclid(86_400)),
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A page written straight to the database; gives its number.
    async fn page(&self, slug: &str, body: &str, visibility: &str, site: i64) -> i64 {
        let (slug, body, visibility) = (slug.to_string(), body.to_string(), visibility.to_string());
        self.db
            .call(move |db| {
                db.execute(
                    "INSERT INTO pages (title, slug, body, position, visibility, created_at, updated_at, hub_site_id)
                     VALUES ('Status board', ?1, ?2, 9, ?3, 0, 0, ?4)",
                    (&slug, &body, &visibility, site),
                )?;
                Ok(db.last_insert_rowid())
            })
            .await
            .unwrap()
    }

    async fn body_of(&self, page: i64) -> String {
        self.db
            .read(move |db| {
                db.query_row("SELECT body FROM pages WHERE id = ?1", [page], |r| r.get(0))
            })
            .await
            .unwrap()
    }

    /// The page's editing form posted with `body`, open to everyone.
    async fn save_body(&self, admin: &mut Browser, id: i64, slug: &str, body: &str) -> Answer {
        self.save_with(admin, id, slug, body, "everyone", false)
            .await
    }

    async fn save_with(
        &self,
        admin: &mut Browser,
        id: i64,
        slug: &str,
        body: &str,
        access: &str,
        draft: bool,
    ) -> Answer {
        let id = id.to_string();
        let mut parts = vec![
            Part::Text("id", &id),
            Part::Text("title", "Status board"),
            Part::Text("slug", slug),
            Part::Text("layout", "plain"),
            Part::Text("body", body),
            Part::Text("access", access),
            Part::Text("description", ""),
        ];
        if draft {
            parts.push(Part::Text("draft", "1"));
        }
        parts.push(Part::File("picture", "", b""));
        self.upload(admin, "/admin/page", &parts).await
    }

    async fn reach(&self, page: i64) -> (String, bool) {
        self.db
            .read(move |db| {
                db.query_row(
                    "SELECT visibility, draft FROM pages WHERE id = ?1",
                    [page],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
            })
            .await
            .unwrap()
    }

    async fn log(&self) -> Vec<(String, String, String)> {
        self.db
            .read(|db| {
                db.prepare(
                    "SELECT subject, COALESCE(before, ''), COALESCE(after, '')
                     FROM activity WHERE subject IN ('status page') ORDER BY id",
                )?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<_, _>>()
            })
            .await
            .unwrap()
    }
}

const UP: &str = "status-up\">Up</span>";

#[tokio::test]
async fn a_public_page_shows_the_check_and_never_its_address_even_with_the_status_page_off() {
    let server = Server::new().await;
    // A website check is named by its domain; its address stays hidden.
    server
        .monitor("site.example.org", SECRET_ADDRESS, Some(1), false, 30)
        .await;
    server
        .page(
            "board",
            "Welcome.\n{{status site.example.org}}",
            "everyone",
            1,
        )
        .await;
    let mut visitor = Browser::default();
    let seen = server.get(&mut visitor, "/p/board").await;
    assert_eq!(seen.status, StatusCode::OK, "{}", seen.body);
    assert!(seen.body.contains("site.example.org"), "{}", seen.body);
    assert!(seen.body.contains(UP), "{}", seen.body);
    assert!(seen.body.contains("99.00%"), "{}", seen.body);
    assert!(seen.body.contains("uptime-strip"), "{}", seen.body);
    assert!(!seen.body.contains("private-path"), "{}", seen.body);
    assert!(!seen.body.contains("https://site.example.org"));
    assert!(!seen.body.contains("{{status"), "{}", seen.body);
    // The /status page is off and the check isn't listed there: the snippet
    // doesn't depend on either.
    let status = server.get(&mut visitor, "/status").await;
    assert_eq!(status.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_check_not_up_or_not_checked_yet_says_so_in_words() {
    let server = Server::new().await;
    server
        .monitor("Down one", "http://192.168.104.1/", Some(0), false, 30)
        .await;
    server
        .monitor("New one", "http://192.168.104.2/", None, false, 30)
        .await;
    server
        .page(
            "board",
            "{{status Down one}}\n{{status New one}}",
            "everyone",
            1,
        )
        .await;
    let mut visitor = Browser::default();
    let seen = server.get(&mut visitor, "/p/board").await;
    assert!(
        seen.body.contains("status-down\">Down</span>"),
        "{}",
        seen.body
    );
    assert!(
        seen.body
            .contains("title=\"Not checked yet\"><span aria-hidden=\"true\">?</span>"),
        "{}",
        seen.body
    );
}

#[tokio::test]
async fn the_pages_own_access_rule_decides_who_sees_the_check() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .monitor("Web server", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    let group = server.make_group(&mut admin, "Crew").await;
    let robin = server.member(&mut admin, "robin", Some(group)).await;
    let kim = server.member(&mut admin, "kim", None).await;
    let (mut robin, mut kim) = (robin, kim);
    let mut visitor = Browser::default();

    server
        .page("members", "{{status Web server}}", "signed_in", 1)
        .await;
    let grouped = server
        .page("crew", "{{status Web server}}", "groups", 1)
        .await;
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO page_groups (page_id, group_id) VALUES (?1, ?2)",
                (grouped, group),
            )
        })
        .await
        .unwrap();

    // Signed-in pages: a visitor is sent to sign in and sees nothing.
    let seen = server.get(&mut visitor, "/p/members").await;
    assert!(!seen.body.contains("Web server"), "{}", seen.body);
    assert_eq!(seen.location(), "/login?next=/p/members", "{}", seen.body);
    let seen = server.get(&mut robin, "/p/members").await;
    assert!(seen.body.contains("Web server"), "{}", seen.body);
    assert!(seen.body.contains(UP));

    // Group pages: only the group.
    let seen = server.get(&mut robin, "/p/crew").await;
    assert!(seen.body.contains("Web server"), "{}", seen.body);
    for browser in [&mut kim, &mut visitor] {
        let seen = server.get(browser, "/p/crew").await;
        assert!(!seen.body.contains("Web server"), "{}", seen.body);
        assert!(!seen.body.contains("status-light"), "{}", seen.body);
    }
}

#[tokio::test]
async fn names_match_with_case_ignored_two_snippets_draw_two_and_unknown_names_help_only_admins() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .monitor("Web Server", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    server
        .monitor("Ärger Dienst", "http://192.168.104.2/", Some(0), false, 30)
        .await;
    server
        .page(
            "board",
            "{{status  web SERVER }}\n\n{{status ärger dienst}}\n\n{{status Nowhere}}",
            "everyone",
            1,
        )
        .await;
    let mut visitor = Browser::default();
    let mut member = server.member(&mut admin, "robin", None).await;
    for browser in [&mut visitor, &mut member] {
        let seen = server.get(browser, "/p/board").await;
        assert_eq!(seen.status, StatusCode::OK);
        assert_eq!(
            seen.body.matches("uptime-monitor").count(),
            2,
            "{}",
            seen.body
        );
        assert!(seen.body.contains("Web Server"), "{}", seen.body);
        assert!(seen.body.contains("Ärger Dienst"), "{}", seen.body);
        // A typo is invisible to viewers.
        assert!(!seen.body.contains("Nowhere"), "{}", seen.body);
        assert!(!seen.body.contains("No status check"), "{}", seen.body);
    }
    let seen = server.get(&mut admin, "/p/board").await;
    assert_eq!(
        seen.body.matches("uptime-monitor").count(),
        2,
        "{}",
        seen.body
    );
    assert!(
        seen.body.contains("No status check is called Nowhere."),
        "{}",
        seen.body
    );
}

#[tokio::test]
async fn html_in_a_checks_name_is_escaped() {
    let server = Server::new().await;
    server
        .monitor(
            "<b>Bold</b> & co",
            "http://192.168.104.1/",
            Some(1),
            false,
            30,
        )
        .await;
    server
        .page("board", "{{status <b>Bold</b> & co}}", "everyone", 1)
        .await;
    let seen = server.get(&mut Browser::default(), "/p/board").await;
    assert!(
        seen.body.contains("&lt;b&gt;Bold&lt;/b&gt; &amp; co"),
        "{}",
        seen.body
    );
    assert!(!seen.body.contains("<b>Bold</b>"), "{}", seen.body);
}

#[tokio::test]
async fn a_name_two_checks_share_draws_nothing_for_viewers_and_tells_the_admin() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .monitor("Twin", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    server
        .monitor("twin ", "http://192.168.104.2/", Some(1), false, 30)
        .await;
    server.page("board", "{{status TWIN}}", "everyone", 1).await;
    let seen = server.get(&mut Browser::default(), "/p/board").await;
    assert!(!seen.body.contains("uptime-monitor"), "{}", seen.body);
    assert!(!seen.body.contains("Twin"), "{}", seen.body);
    assert!(!seen.body.contains("More than one"), "{}", seen.body);
    let seen = server.get(&mut admin, "/p/board").await;
    assert!(!seen.body.contains("uptime-monitor"), "{}", seen.body);
    assert!(
        seen.body
            .contains("More than one check is called TWIN: rename one in Settings"),
        "{}",
        seen.body
    );
}

#[tokio::test]
async fn skipped_and_gone_checks_draw_nothing() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .monitor("Skipped", "http://192.168.104.1/", Some(1), true, 30)
        .await;
    server
        .monitor(
            "Vanished",
            "http://192.168.104.2/",
            Some(1),
            false,
            3 * 3600,
        )
        .await;
    server
        .monitor("Recent", "http://192.168.104.3/", Some(1), false, 3600)
        .await;
    server
        .page(
            "board",
            "{{status Skipped}}\n{{status Vanished}}\n{{status Recent}}",
            "everyone",
            1,
        )
        .await;
    let seen = server.get(&mut Browser::default(), "/p/board").await;
    assert_eq!(
        seen.body.matches("uptime-monitor").count(),
        1,
        "{}",
        seen.body
    );
    assert!(seen.body.contains("Recent"));
    assert!(!seen.body.contains("Skipped"), "{}", seen.body);
    assert!(!seen.body.contains("Vanished"), "{}", seen.body);
    assert!(!seen.body.contains("being checked"), "{}", seen.body);
    // An admin hears about the gone one; a skipped one stays quiet.
    let seen = server.get(&mut admin, "/p/board").await;
    assert_eq!(
        seen.body.matches("uptime-monitor").count(),
        1,
        "{}",
        seen.body
    );
    assert!(
        seen.body.contains("Vanished isn't being checked."),
        "{}",
        seen.body
    );
    assert!(
        seen.body.contains("Skipped isn't being checked."),
        "{}",
        seen.body
    );
}

#[tokio::test]
async fn a_message_and_a_plugins_text_never_draw_uptime() {
    let server = Server::new().await;
    server
        .monitor("Web server", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    // `draw_message` is how the sign-in message, the status page's message
    // and every code plugin's block are drawn.
    let drawn =
        bottleship::web::pages::site_pages::draw_message("Hello\n{{status Web server}}\nBye")
            .into_string();
    assert!(drawn.contains("Hello") && drawn.contains("Bye"), "{drawn}");
    assert!(!drawn.contains("Web server"), "{drawn}");
    assert!(!drawn.contains("uptime-monitor"), "{drawn}");
    assert!(!drawn.contains("{{status"), "{drawn}");

    // The status page's own message, drawn on a real request.
    server
        .db
        .call(|db| {
            for (key, value) in [
                ("status_on", "1"),
                ("status_message", "Notes\n{{status Web server}}"),
            ] {
                db.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)",
                    (key, value),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let status = server.get(&mut Browser::default(), "/status").await;
    assert_eq!(status.status, StatusCode::OK, "{}", status.body);
    assert!(status.body.contains("Notes"), "{}", status.body);
    assert!(!status.body.contains("Web server"), "{}", status.body);
}

#[tokio::test]
async fn adding_a_status_line_needs_the_second_step_and_is_logged() {
    let server = Server::new().await;
    server
        .monitor("Web server", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    let page = server.page("board", "Hello.", "everyone", 1).await;
    let mut one_step = server.pat_password_only().await;

    // Without the second step: refused, nothing saved, and the way is shown.
    let refused = server
        .save_body(
            &mut one_step,
            page,
            "board",
            "Hello.\n{{status Web server}}",
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
    assert!(
        refused
            .body
            .contains("Adding a status check to a page needs the second sign-in step"),
        "{}",
        refused.body
    );
    assert!(
        refused.body.contains("href=\"/account\""),
        "{}",
        refused.body
    );
    assert_eq!(server.body_of(page).await, "Hello.");
    assert!(server.log().await.is_empty());
    // The reminder doesn't list the mark for them.
    let editor = server
        .get(&mut one_step, &format!("/admin/page?id={page}"))
        .await;
    assert!(
        !editor.body.contains("{{status &lt;name&gt;}}"),
        "{}",
        editor.body
    );

    // With it: saved, logged, and listed in the reminder.
    let mut two_step = server.sam_two_step().await;
    let editor = server
        .get(&mut two_step, &format!("/admin/page?id={page}"))
        .await;
    assert!(
        editor.body.contains("{{status &lt;name&gt;}}"),
        "{}",
        editor.body
    );
    assert!(
        editor
            .body
            .contains("alone on a line: shows a status check, whether it's up and its uptime"),
        "{}",
        editor.body
    );
    let saved = server
        .save_body(
            &mut two_step,
            page,
            "board",
            "Hello.\n{{status Web server}}",
        )
        .await;
    assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
    assert_eq!(server.body_of(page).await, "Hello.\n{{status Web server}}");
    assert_eq!(
        server.log().await,
        [(
            "status page".into(),
            "".into(),
            "Web server on page board".into()
        )]
    );

    // A save that leaves the marks as they were needs no second step, even
    // for an admin who only has a password.
    let saved = server
        .save_body(
            &mut one_step,
            page,
            "board",
            "Hello again.\n{{status  WEB server }}",
        )
        .await;
    assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
    let log = server.log().await;
    assert_eq!(log.len(), 1, "{log:?}");

    // Taking the mark away is logged too.
    let saved = server
        .save_body(&mut two_step, page, "board", "Just words.")
        .await;
    assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
    let log = server.log().await;
    assert_eq!(log.len(), 2, "{log:?}");
    assert_eq!(log[1].1, "WEB server on page board");
    assert_eq!(log[1].2, "");
}

#[tokio::test]
async fn a_page_made_from_a_plugins_template_loses_its_status_lines() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .monitor("Web server", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    let sam = server.sam(&admin).await;
    let plugin = zip(&[
        (
            "plugin.json",
            br#"{"format": 1, "interface": 1, "key": "club", "name": "Club pages", "version": "1.0.0", "author": "Sam"}"#,
        ),
        (
            "templates/events.json",
            br#"{"name": "Events", "description": "What's on.", "body": "Coming up\n\n{{status Web server}}\n\nSee you there"}"#,
        ),
    ]);
    let plugin = bottleship::plugins::read(&plugin).unwrap();
    server
        .auth
        .install_plugin(&sam, plugin, false, "192.168.1.20".parse().unwrap(), now())
        .await
        .unwrap()
        .unwrap();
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
    let body = server.body_of(id).await;
    assert!(
        body.contains("Coming up") && body.contains("See you there"),
        "{body}"
    );
    assert!(!body.contains("{{status"), "{body}");
    assert!(server.log().await.is_empty());
}

#[tokio::test]
async fn a_home_page_and_a_page_on_another_site_draw_it_too() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .monitor("Web server", "http://192.168.104.1/", Some(1), false, 30)
        .await;

    // The visitors' home page.
    let home = server
        .page("front", "Welcome\n{{status Web server}}", "everyone", 1)
        .await;
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO hub_site_settings (hub_site_id, key, value)
                 VALUES (1, 'home_visitors', ?1)
                 ON CONFLICT (hub_site_id, key) DO UPDATE SET value = excluded.value",
                [format!("page:{home}")],
            )
        })
        .await
        .unwrap();
    let front = server.get(&mut Browser::default(), "/").await;
    assert_eq!(front.status, StatusCode::OK, "{}", front.body);
    assert!(front.body.contains("Web server"), "{}", front.body);
    assert!(front.body.contains(UP), "{}", front.body);

    // A page of a second site, at that site's own domain: checks are global,
    // so it draws the same check under its own page's rule.
    let done = server
        .post(
            &mut admin,
            "/admin/sites/new",
            &format!("name=Orchard&domain={ORCHARD}"),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    server
        .page("orchard", "Orchard\n{{status Web server}}", "everyone", 2)
        .await;
    server.go_online().await;
    let seen = server
        .get_at(&mut Browser::default(), ORCHARD, "/p/orchard")
        .await;
    assert_eq!(seen.status, StatusCode::OK, "{}", seen.body);
    assert!(seen.body.contains("Web server"), "{}", seen.body);
    assert!(seen.body.contains(UP), "{}", seen.body);
}

#[tokio::test]
async fn a_gone_duplicate_does_not_block_the_live_check_and_a_skipped_one_tells_the_admin() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    server
        .monitor("Twin", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    server
        .monitor("twin", "http://192.168.104.2/", Some(1), false, 3 * 3600)
        .await;
    server
        .monitor("Quiet", "http://192.168.104.3/", Some(1), true, 30)
        .await;
    server
        .monitor("quiet", "http://192.168.104.4/", Some(1), false, 3 * 3600)
        .await;
    server
        .page("board", "{{status Twin}}\n{{status Quiet}}", "everyone", 1)
        .await;
    let seen = server.get(&mut Browser::default(), "/p/board").await;
    assert_eq!(
        seen.body.matches("uptime-monitor").count(),
        1,
        "{}",
        seen.body
    );
    assert!(!seen.body.contains("More than one"), "{}", seen.body);
    assert!(!seen.body.contains("being checked"), "{}", seen.body);
    let seen = server.get(&mut admin, "/p/board").await;
    assert_eq!(
        seen.body.matches("uptime-monitor").count(),
        1,
        "{}",
        seen.body
    );
    assert!(!seen.body.contains("More than one"), "{}", seen.body);
    assert!(
        seen.body.contains("Quiet isn't being checked."),
        "{}",
        seen.body
    );
}

#[tokio::test]
async fn widening_or_publishing_a_page_with_a_mark_needs_the_second_step() {
    let server = Server::new().await;
    server
        .monitor("Web server", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    let body = "Hello.\n{{status Web server}}";
    let page = server.page("board", body, "admins", 1).await;
    let draft = server.page("soon", body, "everyone", 1).await;
    server
        .db
        .call(move |db| db.execute("UPDATE pages SET draft = 1 WHERE id = ?1", [draft]))
        .await
        .unwrap();
    let mut one_step = server.signed_in("Sam", PASSWORD).await;
    let widening =
        "Showing a page with a status check to more people needs the second sign-in step";

    // The page editor, without the second step: refused, nothing changed.
    let refused = server
        .save_with(&mut one_step, page, "board", body, "everyone", false)
        .await;
    assert!(refused.body.contains(widening), "{}", refused.body);
    assert_eq!(server.reach(page).await, ("admins".to_string(), false));
    let refused = server
        .save_with(&mut one_step, page, "board", body, "signed_in", false)
        .await;
    assert!(refused.body.contains(widening), "{}", refused.body);
    let refused = server
        .save_with(&mut one_step, draft, "soon", body, "everyone", false)
        .await;
    assert!(refused.body.contains(widening), "{}", refused.body);
    assert_eq!(server.reach(draft).await, ("everyone".to_string(), true));

    // The Page access screen: the same refusal, with a notice.
    let refused = server
        .post(
            &mut one_step,
            "/admin/users/access",
            &format!("kind=page&id={page}&access=everyone"),
        )
        .await;
    assert!(
        refused.location().contains("notice=status_widen"),
        "{}",
        refused.body
    );
    assert_eq!(server.reach(page).await, ("admins".to_string(), false));
    let shown = server
        .get(&mut one_step, "/admin/users/access?notice=status_widen")
        .await;
    assert!(shown.body.contains(widening), "{}", shown.body);

    // Narrowing, and widening a page without a mark, need nothing extra.
    let plain = server.page("plain", "Just words.", "admins", 1).await;
    let saved = server
        .save_with(
            &mut one_step,
            plain,
            "plain",
            "Just words.",
            "everyone",
            false,
        )
        .await;
    assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);

    // With the second step: allowed.
    let mut two_step = server.sam_two_step().await;
    let saved = server
        .save_with(&mut two_step, page, "board", body, "everyone", false)
        .await;
    assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
    assert_eq!(server.reach(page).await, ("everyone".to_string(), false));
    let saved = server
        .save_with(&mut two_step, draft, "soon", body, "everyone", false)
        .await;
    assert!(saved.location().ends_with("notice=saved"), "{}", saved.body);
    assert_eq!(server.reach(draft).await, ("everyone".to_string(), false));
    let other = server.page("other", body, "admins", 1).await;
    let done = server
        .post(
            &mut two_step,
            "/admin/users/access",
            &format!("kind=page&id={other}&access=signed_in"),
        )
        .await;
    assert!(done.location().contains("notice=saved"), "{}", done.body);
    assert_eq!(server.reach(other).await, ("signed_in".to_string(), false));
}

#[tokio::test]
async fn a_stale_form_cannot_re_add_a_mark_a_two_step_admin_removed() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let sam = server.sam(&admin).await;
    server
        .monitor("Web server", "http://192.168.104.1/", Some(1), false, 30)
        .await;
    // The mark was removed in the meantime: the page holds none.
    let page = server.page("board", "Just words.", "everyone", 1).await;
    // What the Page access screen writes back: text read earlier, with the mark.
    let stale = bottleship::content::PageForm {
        title: "Status board".into(),
        slug: "board".into(),
        body: "Hello.\n{{status Web server}}".into(),
        layout: bottleship::content::Layout::Plain,
        draft: false,
        access: bottleship::access::Access::Everyone,
        description: String::new(),
    };
    let pages = bottleship::content::Pages::new(server.db.clone());
    let id = bottleship::content::PageId::new(page);
    let outcome = pages
        .update(
            &sam,
            id,
            stale.clone(),
            false,
            "192.168.1.20".parse().unwrap(),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(
        outcome,
        bottleship::content::SaveOutcome::Refused(vec![
            bottleship::content::PageRefused::StatusNeedsTwoStep
        ])
    );
    assert_eq!(server.body_of(page).await, "Just words.");
    // The same save with the second step is allowed.
    let outcome = pages
        .update(
            &sam,
            id,
            stale,
            true,
            "192.168.1.20".parse().unwrap(),
            now(),
        )
        .await
        .unwrap();
    assert!(matches!(
        outcome,
        bottleship::content::SaveOutcome::Saved(_)
    ));
    let _ = &mut admin;
}
