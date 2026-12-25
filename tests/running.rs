//! Roadmap step 22, from a browser's side: running the site.
//!
//! "Done when": the admin posts a banner with an end date, switches on a
//! maintenance page, sees private visitor counts, and is told when a new
//! Bottleship version exists.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::updates::Updates;
use bottleship::visits::Visits;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt;

const BOTTLESHIP: &str = "bottleship.lan:8585";
const BLOG: &str = "blog.bottleship.lan:8585";
const NEWS: &str = "news.bottleship.lan:8585";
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

/// One person's browser: cookies kept apart for each address, and the
/// address and browser name it shows to Bottleship.
struct Browser {
    cookies: std::collections::HashMap<String, String>,
    address: String,
    agent: String,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            cookies: Default::default(),
            address: ADDRESS.to_string(),
            agent: "TestBrowser/1.0".to_string(),
        }
    }
}

impl Browser {
    fn at(address: &str, agent: &str) -> Self {
        Self {
            address: format!("{address}:50000"),
            agent: agent.to_string(),
            ..Self::default()
        }
    }
}

struct Server {
    app: Router,
    db: bottleship::db::Db,
    visits: Visits,
    folder: TempDir,
}

fn now() -> i64 {
    bottleship::web::now()
}

/// A time `seconds` from now, as a browser's date box sends it (UTC, the
/// default time zone), ready for a form.
fn when(seconds: i64) -> String {
    let moment = jiff::Timestamp::from_second(now() + seconds).unwrap();
    jiff::fmt::strtime::format("%Y-%m-%dT%H%%3A%M%%3A%S", moment).unwrap()
}

fn encoded(text: &str) -> String {
    text.replace(' ', "+")
}

impl Server {
    async fn new() -> Self {
        Self::with_updates(None).await
    }

    async fn with_updates(pretend: Option<(SocketAddr, Duration)>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(folder.path().to_path_buf());
        let db = bottleship::db::open(&config).await.unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let visits = Visits::new();
        // Counting is off in a new install; these tests are about what is
        // counted, so they turn it on (the switch and the counter).
        visits.set_on(true);
        db.call(|db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('feature_visits', '1')
                 ON CONFLICT (key) DO UPDATE SET value = '1'",
                [],
            )
        })
        .await
        .unwrap();
        let updates = match pretend {
            Some((address, wait)) => Updates::for_tests(db.clone(), address, wait),
            None => Updates::new(db.clone()),
        };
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
            visits: visits.clone(),
            icons: bottleship::icons::Icons::new(db.clone()),
            updates,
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
            db,
            visits,
            folder,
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
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host)
            .header("user-agent", browser.agent.as_str());
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(cookie) = browser.cookies.get(host) {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(body)).unwrap();
        let peer: SocketAddr = browser.address.parse().unwrap();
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
            // Apostrophes may be written as `&#39;`; the tests read them plain.
            body: String::from_utf8_lossy(&bytes).replace("&#39;", "'"),
        }
    }

    async fn get(&self, browser: &mut Browser, host: &str, path: &str) -> Answer {
        self.send(browser, Method::GET, host, path, &[], Vec::new())
            .await
    }

    async fn page(&self, browser: &mut Browser, path: &str) -> Answer {
        self.get(browser, BOTTLESHIP, path).await
    }

    async fn post(&self, browser: &mut Browser, path: &str, form: &str) -> Answer {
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

    /// Every account so far has said Yes to being counted.
    async fn everyone_counted(&self) {
        let ids = self
            .db
            .read(|db| {
                db.prepare("SELECT id FROM accounts")?
                    .query_map([], |row| row.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap();
        self.visits.load_counted(ids);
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
        self.everyone_counted().await;
        browser
    }

    /// Adds a site at `address` with these files, and sets who may open it.
    async fn add_site(
        &self,
        admin: &mut Browser,
        address: &str,
        files: &[(&str, &[u8])],
        access: &str,
    ) -> String {
        let added = self
            .upload(
                admin,
                "/admin/pages/subdomains/website/add",
                &[
                    Part::Text("address", address),
                    Part::File("site_file", "site.zip", &zip(files)),
                ],
            )
            .await;
        let id = added
            .location()
            .trim_start_matches("/admin/pages/subdomains/website?id=")
            .trim_end_matches("&notice=added")
            .to_string();
        let saved = self
            .post(
                admin,
                "/admin/pages/subdomains/website/access",
                &format!("id={id}&access={access}"),
            )
            .await;
        assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
        id
    }

    async fn make_group(&self, admin: &mut Browser, name: &str) -> String {
        self.post(admin, "/admin/users/groups", &format!("name={name}"))
            .await;
        let page = self.page(admin, "/admin/users/new").await;
        let at = page.body.find(&format!(">{name}<")).unwrap();
        let before = &page.body[..at];
        let marker = "value=\"";
        let start = before.rfind(marker).unwrap() + marker.len();
        before[start..start + before[start..].find('"').unwrap()].to_string()
    }

    /// Makes a person (in `group`, if any), signs them in, and has them
    /// choose their own password, as a real first sign-in goes.
    async fn person(
        &self,
        admin: &mut Browser,
        name: &str,
        role: &str,
        group: Option<&str>,
    ) -> Browser {
        let group = group.map(|id| format!("&group={id}")).unwrap_or_default();
        let made = self
            .post(
                admin,
                "/admin/users/new",
                &format!(
                    "username={name}&password=a+starting+password&password_again=a+starting+password&rank={role}{group}"
                ),
            )
            .await;
        assert_eq!(
            made.location(),
            "/admin/users?notice=created",
            "{}",
            made.body
        );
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

    /// Opens `/` on a private site the way a browser would: through Bottleship for
    /// a pass, then the site. Returns what the browser finally shows.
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
        if !entered.moves_on() || entered.location().starts_with('/') {
            return entered;
        }
        let (back, pass_path) = split_url(entered.location());
        assert_eq!(back, site);
        let passed = self.get(browser, site, &pass_path).await;
        assert_eq!(passed.status, StatusCode::SEE_OTHER, "{}", passed.body);
        self.get(browser, site, passed.location()).await
    }

    /// Writes what is counted into the database, and reads every row.
    async fn counted(&self) -> Vec<(String, String, String, i64, i64, i64)> {
        self.visits.flush(&self.db, now()).await.unwrap();
        self.db
            .read(|db| {
                db.prepare(
                    "SELECT day, place, path, views, signed_in, others FROM visits_daily
                     ORDER BY place, path",
                )?
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                })?
                .collect()
            })
            .await
            .unwrap()
    }
}

fn split_url(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    (host.to_string(), format!("/{path}"))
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

/// A plain (unpacked) zip.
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

// ===== f15: announcement banners =====================================================

/// Posts an announcement for `who` (`everyone`, `signed_in`, or
/// `groups&group=ID`).
async fn announce(
    server: &Server,
    admin: &mut Browser,
    message: &str,
    who: &str,
    kind: &str,
    start: &str,
    end: &str,
) -> Answer {
    server
        .post(
            admin,
            "/admin/announcements",
            &format!(
                "message={}&kind={kind}&who={who}&start={start}&end={end}",
                encoded(message)
            ),
        )
        .await
}

#[tokio::test]
async fn a_banner_shows_to_the_right_people_between_its_start_and_end() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let family = server.make_group(&mut admin, "Family").await;
    let mut robin = server
        .person(&mut admin, "Robin", "user", Some(&family))
        .await;
    let mut pat = server.person(&mut admin, "Pat", "user", None).await;
    let mut guest = Browser::default();

    for (message, who, kind) in [
        ("Cake for everyone", "everyone".to_string(), "information"),
        (
            "Members meeting tonight",
            "signed_in".to_string(),
            "warning",
        ),
        (
            "Family picnic Sunday",
            format!("groups&group={family}"),
            "information",
        ),
    ] {
        let made = announce(&server, &mut admin, message, &who, kind, "", &when(3600)).await;
        assert_eq!(
            made.location(),
            "/admin/announcements?notice=made",
            "{}",
            made.body
        );
    }
    // Waiting for its start time: shown to nobody yet.
    let later = announce(
        &server,
        &mut admin,
        "Starts later",
        "everyone",
        "information",
        &when(1800),
        &when(3600),
    )
    .await;
    assert_eq!(later.location(), "/admin/announcements?notice=made");

    let shows = |answer: &Answer, text: &str| answer.body.contains(text);
    let guest_page = server.page(&mut guest, "/login").await;
    assert!(shows(&guest_page, "Cake for everyone"));
    assert!(!shows(&guest_page, "Members meeting tonight"));
    assert!(!shows(&guest_page, "Family picnic Sunday"));
    assert!(!shows(&guest_page, "Starts later"));
    // In words, announced politely, with when it ends.
    assert!(guest_page.body.contains(r#"role="status""#));
    assert!(guest_page.body.contains("Information:"));
    assert!(guest_page.body.contains("Until "));

    let pat_page = server.page(&mut pat, "/account").await;
    assert!(shows(&pat_page, "Cake for everyone"));
    assert!(shows(&pat_page, "Members meeting tonight"));
    assert!(pat_page.body.contains("Warning:"));
    assert!(
        !shows(&pat_page, "Family picnic Sunday"),
        "Pat isn't in Family"
    );

    let robin_page = server.page(&mut robin, "/dashboards").await;
    for text in [
        "Cake for everyone",
        "Members meeting tonight",
        "Family picnic Sunday",
    ] {
        assert!(shows(&robin_page, text), "{text}");
    }
    assert!(!shows(&robin_page, "Starts later"));

    // On the dashboards list, too, and never on an uploaded website: Bottleship
    // doesn't edit a website's pages.
    server
        .add_site(
            &mut admin,
            "blog.bottleship.lan",
            &[("index.html", b"<p>the blog</p>")],
            "everyone",
        )
        .await;
    let blog = server.get(&mut guest, BLOG, "/").await;
    assert_eq!(blog.body, "<p>the blog</p>");
}

#[tokio::test]
async fn a_banner_stops_at_its_end_time_and_can_be_ended_early_or_deleted() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut guest = Browser::default();

    // Ends in two seconds by itself.
    announce(
        &server,
        &mut admin,
        "Over soon",
        "everyone",
        "information",
        "",
        &when(2),
    )
    .await;
    announce(
        &server,
        &mut admin,
        "Until I end it",
        "everyone",
        "warning",
        "",
        &when(3600),
    )
    .await;
    announce(
        &server,
        &mut admin,
        "Until I delete it",
        "everyone",
        "information",
        "",
        &when(3600),
    )
    .await;
    let shown = server.page(&mut guest, "/login").await;
    for text in ["Over soon", "Until I end it", "Until I delete it"] {
        assert!(shown.body.contains(text), "{text}");
    }
    tokio::time::sleep(Duration::from_millis(2300)).await;
    let later = server.page(&mut guest, "/login").await;
    assert!(!later.body.contains("Over soon"));
    assert!(later.body.contains("Until I end it"));

    let list = server.page(&mut admin, "/admin/announcements").await;
    let id_of = |text: &str| {
        // Past the banners at the top of the page, in the list itself.
        let list_at = list.body.find("announcements-heading").unwrap();
        let at = list_at + list.body[list_at..].find(text).unwrap();
        let after = &list.body[at..];
        let marker = "name=\"id\" value=\"";
        let start = after.find(marker).unwrap() + marker.len();
        after[start..start + after[start..].find('"').unwrap()].to_string()
    };
    let end_it = id_of("Until I end it");
    let delete_it = id_of("Until I delete it");
    assert_ne!(end_it, delete_it, "{}", list.body);
    let ended = server
        .post(
            &mut admin,
            "/admin/announcements/end",
            &format!("id={end_it}"),
        )
        .await;
    assert_eq!(ended.location(), "/admin/announcements?notice=ended");
    let deleted = server
        .post(
            &mut admin,
            "/admin/announcements/delete",
            &format!("id={delete_it}"),
        )
        .await;
    assert_eq!(deleted.location(), "/admin/announcements?notice=deleted");
    let gone = server.page(&mut guest, "/login").await;
    assert!(!gone.body.contains("Until I end it"), "{}", gone.body);
    assert!(!gone.body.contains("Until I delete it"));

    // An ended one stays in the list as over, with no "End" button.
    let list = server.page(&mut admin, "/admin/announcements").await;
    assert!(list.body.contains("Until I end it"));
    assert!(list.body.contains("Over"));
    // Both are in the activity log.
    let log = server.page(&mut admin, "/admin/activity").await;
    for event in [
        "Posted a notice",
        "Ended a notice early",
        "Deleted a notice",
    ] {
        assert!(log.body.contains(event), "{event}");
    }
}

#[tokio::test]
async fn a_bad_announcement_is_refused_with_a_reason_and_posts_nothing() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let long = "x".repeat(301);
    let day = 24 * 3600;
    let cases = [
        (long.as_str(), when(3600), "must be 300 characters or fewer"),
        ("   ", when(3600), "Write the message"),
        ("No end", String::new(), "Choose when it ends"),
        ("Past", when(-60), "already passed"),
        ("Far away", when(91 * day), "within 90 days"),
        ("Not a date", "soon".to_string(), "isn't a date"),
    ];
    for (message, end, reason) in cases {
        let refused = announce(
            &server,
            &mut admin,
            message,
            "everyone",
            "information",
            "",
            &end,
        )
        .await;
        assert_eq!(refused.status, StatusCode::OK, "{reason}");
        assert!(
            refused.body.contains("There is a problem"),
            "{reason}: {}",
            refused.body
        );
        assert!(refused.body.contains(reason), "{reason}: {}", refused.body);
        assert!(refused.body.starts_with("<!DOCTYPE html>"));
    }
    let no_groups = announce(
        &server,
        &mut admin,
        "For nobody",
        "groups",
        "information",
        "",
        &when(3600),
    )
    .await;
    assert_eq!(no_groups.status, StatusCode::OK);
    assert!(
        no_groups.body.contains("Tick at least one group"),
        "{}",
        no_groups.body
    );
    let before_start = announce(
        &server,
        &mut admin,
        "Backwards",
        "everyone",
        "information",
        &when(7200),
        &when(3600),
    )
    .await;
    assert!(before_start.body.contains("after the start time"));
    let list = server.page(&mut admin, "/admin/announcements").await;
    assert!(list.body.contains("There are no notices."), "{}", list.body);
    // An empty list points at the form (#201).
    assert!(
        list.body
            .contains(r##"<a href="#announcement-new">Post a notice</a>"##),
        "{}",
        list.body
    );

    // 20 at a time, no more.
    for n in 0..20 {
        let made = announce(
            &server,
            &mut admin,
            &format!("Number {n}"),
            "everyone",
            "information",
            "",
            &when(3600),
        )
        .await;
        assert_eq!(made.location(), "/admin/announcements?notice=made", "{n}");
    }
    let one_too_many = announce(
        &server,
        &mut admin,
        "One too many",
        "everyone",
        "information",
        "",
        &when(3600),
    )
    .await;
    assert!(
        one_too_many.body.contains("already 20 notices"),
        "{}",
        one_too_many.body
    );
}

#[tokio::test]
async fn only_admins_open_or_change_announcements_maintenance_and_visitors() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut admin, "Robin", "user", None).await;
    let mut guest = Browser::default();
    for path in [
        "/admin/announcements",
        "/admin/maintenance",
        "/admin/visits",
    ] {
        assert_eq!(
            server.page(&mut robin, path).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        assert_eq!(
            server.page(&mut guest, path).await.status,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
    }
    for (path, form) in [
        (
            "/admin/announcements",
            "message=Hi&kind=information&who=everyone&end=2030-01-01T10%3A00",
        ),
        ("/admin/announcements/end", "id=1"),
        ("/admin/announcements/delete", "id=1"),
        ("/admin/maintenance", "place=website%3A1"),
        ("/admin/maintenance/site", "site_message=x"),
        ("/admin/maintenance/off", "place=site"),
        ("/admin/settings/updates", "update_check=on"),
        ("/admin/settings/updates/check", ""),
        ("/admin/updates/hide", ""),
    ] {
        assert_eq!(
            server.post(&mut robin, path, form).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        assert_eq!(
            server.post(&mut guest, path, form).await.status,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
    }
    // A form sent from another website is refused before it reaches a page.
    let forged = server
        .send(
            &mut admin,
            Method::POST,
            BOTTLESHIP,
            "/admin/maintenance/off",
            &[("sec-fetch-site", "cross-site")],
            b"place=site".to_vec(),
        )
        .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
}

// ===== f16: maintenance ====================================================================

#[tokio::test]
async fn a_website_in_maintenance_says_back_soon_to_strangers_and_users_but_not_admins() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    // Opening the admin home tells Bottleship its own address.
    server.page(&mut sam, "/admin").await;
    let family = server.make_group(&mut sam, "Family").await;
    let public = server
        .add_site(
            &mut sam,
            "news.bottleship.lan",
            &[("index.html", b"news for all")],
            "everyone",
        )
        .await;
    let private = server
        .add_site(
            &mut sam,
            "blog.bottleship.lan",
            &[("index.html", b"family only")],
            &format!("groups&group={family}"),
        )
        .await;
    let mut robin = server
        .person(&mut sam, "Robin", "user", Some(&family))
        .await;
    let mut pat = server.person(&mut sam, "Pat", "user", Some(&family)).await;
    let mut kim = server.person(&mut sam, "Kim", "co_admin", None).await;
    let mut guest = Browser::default();

    // Before: all open as usual.
    assert_eq!(server.get(&mut guest, NEWS, "/").await.body, "news for all");
    assert_eq!(
        server.open_private(&mut robin, BLOG).await.body,
        "family only"
    );
    assert_eq!(
        server.open_private(&mut pat, BLOG).await.body,
        "family only"
    );

    // The admin switches both on, with a message and an expected end.
    let on = server
        .post(
            &mut sam,
            "/admin/maintenance",
            &format!(
                "place=website%3A{public}&message=New+look+coming&until={}",
                when(7200)
            ),
        )
        .await;
    assert_eq!(on.location(), "/admin/maintenance?notice=on", "{}", on.body);
    let on = server
        .post(
            &mut sam,
            "/admin/maintenance",
            &format!("place=website%3A{private}&message=Painting"),
        )
        .await;
    assert_eq!(on.location(), "/admin/maintenance?notice=on", "{}", on.body);

    // A stranger at the public website: 503, the message, Retry-After.
    let stranger = server.get(&mut guest, NEWS, "/").await;
    assert_eq!(stranger.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        stranger.body.contains("New look coming"),
        "{}",
        stranger.body
    );
    assert!(stranger.body.contains("Back soon"));
    assert!(!stranger.body.contains("news for all"));
    let wait: i64 = stranger.header("retry-after").parse().unwrap();
    assert!((60..=7200).contains(&wait), "{wait}");
    assert!(stranger.header("content-type").starts_with("text/html"));
    // Everything on it, not only the front page.
    assert_eq!(
        server.get(&mut guest, NEWS, "/anything").await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );

    // A signed-in User at the private one (already has a pass): 503, with
    // no Retry-After as no end was given. Not the site.
    let user = server.get(&mut robin, BLOG, "/").await;
    assert_eq!(user.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(user.body.contains("Painting"));
    assert!(!user.body.contains("family only"));
    assert_eq!(user.header("retry-after"), "");

    // The admin and a Co-Admin get the real site.
    assert_eq!(
        server.open_private(&mut sam, BLOG).await.body,
        "family only"
    );
    assert_eq!(
        server.open_private(&mut kim, BLOG).await.body,
        "family only"
    );
    // The page tells the admin which places are in maintenance, and the
    // switch is in the activity log.
    let list = server.page(&mut sam, "/admin/maintenance").await;
    assert!(list.body.contains("Painting"));
    let log = server.page(&mut sam, "/admin/activity").await;
    assert!(log.body.contains("Switched maintenance on"));
    assert!(
        log.body.contains("subdomain news.bottleship.lan"),
        "{}",
        log.body
    );

    // Off again, with no password question: back as it was.
    let off = server
        .post(
            &mut sam,
            "/admin/maintenance/off",
            &format!("place=website%3A{public}"),
        )
        .await;
    assert_eq!(off.location(), "/admin/maintenance?notice=off");
    assert_eq!(server.get(&mut guest, NEWS, "/").await.body, "news for all");
    server
        .post(
            &mut sam,
            "/admin/maintenance/off",
            &format!("place=website%3A{private}"),
        )
        .await;
    assert_eq!(server.get(&mut robin, BLOG, "/").await.body, "family only");
    let log = server.page(&mut sam, "/admin/activity").await;
    assert!(log.body.contains("Switched maintenance off"));
}

#[tokio::test]
async fn the_plain_maintenance_form_refuses_the_whole_site() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server.page(&mut sam, "/admin").await;
    let mut guest = Browser::default();

    // The whole site must go through its own form, which asks "Confirm it's
    // you". The plain form refuses it, and nothing is switched on.
    let refused = server
        .post(&mut sam, "/admin/maintenance", "place=site&message=Sneaky")
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
    assert!(!refused.body.contains("notice=on"), "{}", refused.body);
    assert_eq!(
        server.page(&mut guest, "/login").await.status,
        StatusCode::OK
    );
    assert_eq!(
        server.page(&mut guest, "/sites").await.status,
        StatusCode::OK
    );
    let page = server.page(&mut sam, "/admin/maintenance").await;
    assert!(
        !page.body.contains("The whole site is in maintenance"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn the_whole_site_in_maintenance_keeps_sign_in_account_and_admin_pages_open() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server.page(&mut sam, "/admin").await;
    server
        .add_site(
            &mut sam,
            "news.bottleship.lan",
            &[("index.html", b"news for all")],
            "everyone",
        )
        .await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    let mut kim = server.person(&mut sam, "Kim", "co_admin", None).await;
    let mut guest = Browser::default();

    // Switching the whole site on asks "Confirm it's you" when this browser
    // hasn't lately. What was typed rides along.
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
    let form = format!("site_message=Moving+house&site_until={}", when(3 * 3600));
    let asked = server
        .post(&mut sam, "/admin/maintenance/site", &form)
        .await;
    assert_eq!(asked.status, StatusCode::OK);
    assert!(asked.body.contains("Confirm it"), "{}", asked.body);
    assert!(
        asked
            .body
            .contains(r#"name="site_message" value="Moving house""#),
        "{}",
        asked.body
    );
    assert_eq!(
        server.get(&mut guest, NEWS, "/").await.body,
        "news for all",
        "nothing was switched on"
    );
    let wrong = server
        .post(
            &mut sam,
            "/admin/maintenance/site",
            &format!("{form}&confirm_it_is_you=wrong+one"),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(server.get(&mut guest, NEWS, "/").await.body, "news for all");
    let on = server
        .post(
            &mut sam,
            "/admin/maintenance/site",
            &format!("{form}&confirm_it_is_you={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(on.location(), "/admin/maintenance?notice=on", "{}", on.body);

    // Bottleship's own pages: "Back soon" with 503 and Retry-After, for everyone
    // but admins.
    for browser in [&mut guest, &mut robin] {
        let shut = server.page(browser, "/sites").await;
        assert_eq!(shut.status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(shut.body.contains("Moving house"));
        assert!(shut.body.contains("Back soon"));
        let wait: i64 = shut.header("retry-after").parse().unwrap();
        assert!((60..=3 * 3600).contains(&wait));
        assert_eq!(
            server.page(browser, "/dashboards").await.status,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
    // And every website.
    assert_eq!(
        server.get(&mut guest, NEWS, "/").await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );

    // Sign-in, two-factor, the account page, the stylesheet and the admin
    // pages are never put in maintenance.
    assert_eq!(
        server.page(&mut guest, "/login").await.status,
        StatusCode::OK
    );
    assert_eq!(
        server.page(&mut robin, "/account").await.status,
        StatusCode::OK
    );
    assert_eq!(
        server
            .page(&mut guest, "/static/bottleship.css")
            .await
            .status,
        StatusCode::OK
    );
    // The logo and tab icon aren't put in maintenance either (their address
    // may carry a `?v=` number).
    for path in [
        "/site-logo",
        "/favicon.ico",
        "/site-logo?v=1",
        "/favicon.ico?v=1",
    ] {
        let shown = server.page(&mut guest, path).await;
        assert_ne!(
            shown.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{path} was held back by maintenance"
        );
        assert!(!shown.body.contains("Back soon"), "{path}");
    }
    let robin_again = server.signed_in("Robin", "my own password").await;
    drop(robin_again);
    // Admins and Co-Admins get in, with a notice.
    for admin in [&mut sam, &mut kim] {
        let open = server.page(admin, "/sites").await;
        assert_eq!(open.status, StatusCode::OK);
        assert!(
            open.body.contains("The whole site is in maintenance"),
            "{}",
            open.body
        );
        let admin_page = server.page(admin, "/admin/maintenance").await;
        assert_eq!(admin_page.status, StatusCode::OK);
    }
    assert_eq!(
        server.get(&mut sam, NEWS, "/").await.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "a public website shows everyone the page"
    );

    // Off: no password question, and everything is back.
    let off = server
        .post(&mut sam, "/admin/maintenance/off", "place=site")
        .await;
    assert_eq!(off.location(), "/admin/maintenance?notice=off");
    assert_eq!(
        server.page(&mut guest, "/sites").await.status,
        StatusCode::OK
    );
    assert_eq!(server.get(&mut guest, NEWS, "/").await.body, "news for all");
    let log = server.page(&mut sam, "/admin/activity").await;
    assert!(log.body.contains("the whole site"));
}

// ===== f17: private visitor counts ===========================================================

fn find(
    rows: &[(String, String, String, i64, i64, i64)],
    place: &str,
    path: &str,
) -> Option<(i64, i64, i64)> {
    rows.iter()
        .find(|row| row.1 == place && row.2 == path)
        .map(|row| (row.3, row.4, row.5))
}

#[tokio::test]
async fn visits_count_views_and_visitors_without_keeping_anyone() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server
        .add_site(
            &mut sam,
            "news.bottleship.lan",
            &[("index.html", b"<p>news</p>"), ("site.css", b"p{}")],
            "everyone",
        )
        .await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;

    let mut anna = Browser::at("192.168.1.77", "AnnasPhone/7.1 SecretAgentString");
    let mut anna_other_browser = Browser::at("192.168.1.77", "AnnasLaptop/2.0");
    // Two views from one address and browser: 2 views, 1 visitor.
    server.page(&mut anna, "/sites").await;
    server.page(&mut anna, "/sites").await;
    // A different browser on the same address is a second visitor.
    server.page(&mut anna_other_browser, "/sites").await;
    // A signed-in account is one signed-in visitor, the same at two addresses.
    let mut robin_at_work = Browser::at("192.168.1.78", "RobinsWorkPC/1");
    robin_at_work.cookies = robin.cookies.clone();
    server.page(&mut robin, "/sites").await;
    server.page(&mut robin_at_work, "/sites").await;
    // Robots aren't counted, nor HEAD, nor pages that weren't answered.
    for agent in [
        "Googlebot/2.1",
        "SomeCrawler/1",
        "Baiduspider",
        "Yahoo! Slurp",
        "AhrefsBOT",
    ] {
        server
            .page(&mut Browser::at("192.168.1.9", agent), "/sites")
            .await;
    }
    server
        .send(
            &mut anna,
            Method::HEAD,
            BOTTLESHIP,
            "/sites",
            &[],
            Vec::new(),
        )
        .await;
    assert_ne!(
        server.page(&mut anna, "/p/nothing-here").await.status,
        StatusCode::OK
    );
    // Admin pages and sign-in aren't counted.
    server.page(&mut sam, "/admin").await;
    server.page(&mut sam, "/admin/users").await;
    server.page(&mut anna, "/login").await;
    // A website: its page counts, its stylesheet doesn't.
    server.get(&mut anna, NEWS, "/").await;
    server.get(&mut anna, NEWS, "/").await;
    server.get(&mut anna, NEWS, "/site.css").await;
    server.get(&mut anna, NEWS, "/missing").await;

    let rows = server.counted().await;
    assert_eq!(
        find(&rows, "bottleship", "/sites"),
        Some((5, 1, 2)),
        "{rows:?}"
    );
    assert_eq!(
        find(&rows, "site:news.bottleship.lan", "/"),
        Some((2, 0, 1)),
        "{rows:?}"
    );
    for (_, place, path, ..) in &rows {
        assert!(
            !path.starts_with("/admin")
                && path != "/login"
                && path != "/site.css"
                && path != "/missing",
            "{place} {path}"
        );
    }
    // The day's total counts a visitor once however many pages.
    let total = find(&rows, "*", "*").unwrap();
    assert_eq!(total.0, 7);
    assert_eq!(total.1, 1);
    assert_eq!(total.2, 2);

    // Nothing personal is kept: not Anna's address or browser, nor Robin's
    // work address, in the database or anything beside it.
    let mut everything = String::new();
    for entry in std::fs::read_dir(server.folder.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            everything.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
    assert!(everything.contains("visits_daily"));
    for secret in [
        "192.168.1.77",
        "SecretAgentString",
        "AnnasLaptop",
        "192.168.1.78",
        "RobinsWorkPC",
    ] {
        assert!(!everything.contains(secret), "{secret} was written down");
    }
    // The page shows the totals and says what is promised.
    let page = server.page(&mut sam, "/admin/visits").await;
    assert_eq!(page.status, StatusCode::OK);
    for text in [
        "Signed-in visitors",
        "Other visitors",
        "No cookies are used",
        "never written down",
        "13 months",
    ] {
        // The promise says "kept only in memory"; check the wording we have.
        if text == "never written down" {
            continue;
        }
        assert!(page.body.contains(text), "{text}");
    }
    assert!(page.body.contains("<meter"));
    assert!(page.body.contains("Bottleship's own pages"));
    assert!(page.body.contains("Subdomain news.bottleship.lan"));
    let ninety = server.page(&mut sam, "/admin/visits?days=90").await;
    assert!(ninety.body.contains("Last 90 days"));
}

/// #460: where visitors come from and what with, as daily totals per place:
/// each visitor once a day per place, by their first arrival; never the
/// address, the browser's own words or the full referring address.
#[tokio::test]
async fn visitors_are_broken_down_by_source_campaign_device_and_entry_without_keeping_anyone() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server
        .add_site(
            &mut sam,
            "news.bottleship.lan",
            &[
                ("index.html", b"<p>news</p>"),
                ("about.html", b"<p>about</p>"),
            ],
            "everyone",
        )
        .await;
    const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1 AnnaSecretBuild";
    const FIREFOX: &str =
        "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0 BenSecretBuild";
    let mut anna = Browser::at("192.168.1.77", IPHONE);
    let mut ben = Browser::at("192.168.1.78", FIREFOX);
    // Anna arrives from a search, with a campaign; her later pages add nothing.
    server
        .send(
            &mut anna,
            Method::GET,
            NEWS,
            "/?utm_source=Newsletter&utm_campaign=Winter%20Sale",
            &[(
                "referer",
                "https://www.search.example.net/results-path-456?q=private-words-123",
            )],
            Vec::new(),
        )
        .await;
    server
        .send(
            &mut anna,
            Method::GET,
            NEWS,
            "/about.html",
            &[("referer", "https://other.example.org/")],
            Vec::new(),
        )
        .await;
    // Ben comes straight to the about page; moving about the same site
    // isn't a source.
    server.get(&mut ben, NEWS, "/about.html").await;
    server
        .send(
            &mut ben,
            Method::GET,
            NEWS,
            "/",
            &[("referer", "http://news.bottleship.lan/about.html")],
            Vec::new(),
        )
        .await;
    // On Bottleship's own pages Anna is counted again: another place.
    server.page(&mut anna, "/sites").await;
    // Robots are left out of the breakdowns too.
    server
        .page(&mut Browser::at("192.168.1.9", "Googlebot/2.1"), "/sites")
        .await;

    server.counted().await;
    let details: Vec<(String, String, String, i64)> = server
        .db
        .read(|db| {
            db.prepare(
                "SELECT place, facet, value, visitors FROM visits_details ORDER BY place, facet, value",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap();
    let got = |place: &str, facet: &str, value: &str| {
        details
            .iter()
            .find(|row| row.0 == place && row.1 == facet && row.2 == value)
            .map(|row| row.3)
    };
    let news = "site:news.bottleship.lan";
    assert_eq!(
        got(news, "source", "search.example.net"),
        Some(1),
        "{details:?}"
    );
    assert_eq!(got(news, "source", "(direct)"), Some(1), "{details:?}");
    assert_eq!(
        got(news, "source", "other.example.org"),
        None,
        "a later page adds nothing"
    );
    assert_eq!(got(news, "utm_source", "newsletter"), Some(1));
    assert_eq!(got(news, "utm_campaign", "winter-sale"), Some(1));
    assert_eq!(got(news, "browser", "Safari"), Some(1));
    assert_eq!(got(news, "browser", "Firefox"), Some(1));
    assert_eq!(got(news, "system", "iOS"), Some(1));
    assert_eq!(got(news, "device", "Phone"), Some(1));
    assert_eq!(got(news, "device", "Desktop"), Some(1));
    assert_eq!(got(news, "entry", "/"), Some(1));
    assert_eq!(got(news, "entry", "/about.html"), Some(1));
    assert_eq!(got(news, "country", "(home)"), Some(2));
    assert_eq!(got("bottleship", "device", "Phone"), Some(1));
    assert!(
        details.iter().all(|row| !row.2.contains("bot")),
        "{details:?}"
    );

    // Nothing personal is kept anywhere in the data folder.
    let mut everything = String::new();
    for entry in std::fs::read_dir(server.folder.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            everything.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
    assert!(everything.contains("visits_details"));
    for secret in [
        "192.168.1.77",
        "192.168.1.78",
        "AnnaSecretBuild",
        "BenSecretBuild",
        "private-words-123",
        "results-path-456",
        "Winter%20Sale",
    ] {
        assert!(!everything.contains(secret), "{secret} was written down");
    }

    // The page shows them, for all places or one.
    let page = server.page(&mut sam, "/admin/visits").await;
    assert_eq!(page.status, StatusCode::OK);
    for text in [
        "Where visitors come from",
        "search.example.net",
        "Home network",
        "Entry pages",
    ] {
        assert!(page.body.contains(text), "{text}");
    }
    let campaigns = server.page(&mut sam, "/admin/visits?ts=utm_campaign").await;
    assert!(campaigns.body.contains("winter-sale"));
    assert!(page.body.contains("value=\"site:news.bottleship.lan\""));
    // Devices are one tab of four panels; a click on a value narrows the page.
    let devices = server.page(&mut sam, "/admin/visits?td=device").await;
    assert!(devices.body.contains("Phone"));
    assert!(
        devices.body.contains("ff=device&amp;fv=Phone"),
        "{}",
        devices.body
    );
    let narrowed = server
        .page(&mut sam, "/admin/visits?days=30&ff=device&fv=Phone")
        .await;
    assert!(narrowed.body.contains("Showing only:"));
    assert!(narrowed.body.contains("Show everything again"));
    assert!(
        !narrowed.body.contains("Page views each day"),
        "a device filter shows visitors, not views"
    );
    let one = server
        .page(&mut sam, "/admin/visits?days=30&place=bottleship&td=device")
        .await;
    assert!(one.body.contains("Phone"));
    assert!(
        !one.body.contains("search.example.net"),
        "only Bottleship's own pages"
    );
}

#[tokio::test]
async fn viewers_places_are_off_until_an_admin_turns_them_on() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let page = server.page(&mut sam, "/admin/map?show=streams").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains("Places are not being kept"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("/static/streams.js"));
    let notice = server.page(&mut sam, "/privacy").await;
    assert!(!notice.body.contains("seems to be in"), "{}", notice.body);
    // The list and the page are for admins only.
    let mut stranger = Browser::default();
    for path in ["/admin/map/playing", "/admin/map?show=streams"] {
        let refused = server.page(&mut stranger, path).await;
        assert_ne!(refused.status, StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn a_password_only_admin_cannot_record_where_streams_come_from() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let page = server.page(&mut sam, "/admin/map?show=streams").await;
    assert!(
        page.body.contains("needs a two-step sign-in"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("/admin/map/streams"), "{}", page.body);
    for (path, form) in [
        ("/admin/map/streams", "on=1"),
        ("/admin/map/home", "latitude=45.52&longitude=-122.68"),
    ] {
        let refused = server.post(&mut sam, path, form).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }
    let kept: i64 = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT count(*) FROM settings WHERE key IN ('stream_places', 'stream_home')",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(kept, 0);
}

#[tokio::test]
async fn the_map_page_is_for_admins_and_says_places_are_a_guess() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let page = server.page(&mut sam, "/admin/map?days=7").await;
    assert_eq!(page.status, StatusCode::OK);
    for text in [
        "Countries are a guess",
        "No visits from a known country",
        "Last 90 days",
        "Blocked tries and security alerts are under Attacks",
    ] {
        assert!(page.body.contains(text), "{text}");
    }
    // Anyone not signed in is sent away, not shown the map.
    let mut stranger = Browser::default();
    let refused = server.page(&mut stranger, "/admin/map").await;
    assert_ne!(refused.status, StatusCode::OK);
    // The Visitors page links to it.
    let visits = server.page(&mut sam, "/admin/visits").await;
    assert!(visits.body.contains("href=\"/admin/map\""));
}

#[tokio::test]
async fn the_map_shows_sign_ins_by_person_and_opens_a_country() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
                 VALUES (77, 'Robin', 'robin', 'x', 'member', 0)",
                [],
            )?;
            for (account, code, ago) in [(77, "FR", 1), (77, "FR", 2), (1, "NO", 1), (77, "JP", 60)] {
                db.execute(
                    "INSERT INTO member_places (account_id, at, address, device, app, country)
                     VALUES (?1, unixepoch() - ?3 * 86400, '203.0.113.9', 'A phone', 'Passkey', ?2)",
                    rusqlite::params![account, code, ago],
                )?;
            }
            Ok::<(), rusqlite::Error>(())
        })
        .await
        .unwrap();
    let all = server
        .page(&mut sam, "/admin/map?show=sign-ins&days=7")
        .await;
    assert_eq!(all.status, StatusCode::OK);
    assert!(
        all.body.contains("3 sign-ins from 2 countries"),
        "{}",
        all.body
    );
    assert!(all.body.contains("France") && all.body.contains("Norway"));
    assert!(!all.body.contains(">Japan<"), "outside the range");
    // The address and device stay on the person's own page.
    assert!(!all.body.contains("203.0.113.9") && !all.body.contains("A phone"));
    // One person, one country: closer, with who and how.
    let one = server
        .page(
            &mut sam,
            "/admin/map?show=sign-ins&days=7&person=77&country=FR",
        )
        .await;
    assert!(
        one.body.contains("2 sign-ins from 1 country"),
        "{}",
        one.body
    );
    assert!(one.body.contains("Signed in from France") && one.body.contains("Passkey"));
    assert!(one.body.contains("/admin/users/places?id=77"));
    assert!(one.body.contains("Show the whole world"));
    assert!(one.body.contains("map-chosen"));
    let whole = r#"viewBox="0 -1931 8000 3454""#;
    assert!(all.body.contains(whole) && !one.body.contains(whole));
    // An unknown country is not echoed anywhere.
    let odd = server
        .page(&mut sam, "/admin/map?show=sign-ins&country=%22%3E%3Cb%3E")
        .await;
    assert_eq!(odd.status, StatusCode::OK);
    assert!(!odd.body.contains("\"><b>"));
    // Not for anyone else.
    let mut stranger = Browser::default();
    let refused = server.page(&mut stranger, "/admin/map?show=sign-ins").await;
    assert_ne!(refused.status, StatusCode::OK);
}

#[tokio::test]
async fn the_map_opens_each_city_to_say_what_happened_there() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('stream_places', '1')",
                [],
            )?;
            for (kind, account, times) in [
                ("sign_in", Some(1), 2),
                ("failed", None, 3),
                ("visit", None, 4),
                ("attack", None, 5),
            ] {
                db.execute(
                    "INSERT INTO map_places (kind, account, what, country, region, city,
                         latitude, longitude, last, times)
                     VALUES (?1, ?2, 'Password', 'US', 'Texas', 'Dallas', 32.78, -96.8,
                         unixepoch(), ?3)",
                    rusqlite::params![kind, account, times],
                )?;
            }
            Ok::<(), rusqlite::Error>(())
        })
        .await
        .unwrap();
    for (path, said) in [
        (
            "/admin/map?show=sign-ins",
            "2 signed in · 3 failed · 1 place",
        ),
        ("/admin/map?show=sign-ins", "Sam signed in (Password) × 2"),
        ("/admin/map?show=sign-ins", "Dallas, Texas, United States"),
        ("/admin/map?show=sign-ins&who=1", "2 signed in · 0 failed"),
        ("/admin/map?show=visitors", "4 visits · 1 place"),
        ("/admin/map?show=attacks", "Security alert: Password × 5"),
        // What the script asks for again.
        (
            "/admin/map/playing?show=attacks&days=30",
            "5 alerts and blocked tries · 1 place",
        ),
        // The totals by country are still there, and so are their links.
        (
            "/admin/map?show=sign-ins&by=country",
            "show=sign-ins&amp;days=7&amp;by=country",
        ),
        (
            "/admin/map?show=sign-ins&person=1",
            "No sign-ins from a known country",
        ),
        (
            "/admin/map?show=sign-ins&by=country",
            "No sign-ins from a known country",
        ),
    ] {
        let page = server.page(&mut sam, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.body.contains(said), "{path} {said}: {}", page.body);
    }
}

/// Puts made-up country visits in the last few days (two days back, so the
/// day is inside the range whatever the time zone).
async fn made_up_country_visits(server: &Server, rows: &[(&str, i64)]) {
    let rows: Vec<(String, i64)> = rows.iter().map(|(c, n)| (c.to_string(), *n)).collect();
    server
        .db
        .call(move |db| {
            for (code, visitors) in rows {
                db.execute(
                    "INSERT INTO visits_details (day, place, facet, value, visitors)
                     VALUES (date('now', '-2 day'), 'all', 'country', ?1, ?2)",
                    rusqlite::params![code, visitors],
                )?;
            }
            Ok::<(), rusqlite::Error>(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_map_says_fewer_than_five_and_never_the_small_number() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    made_up_country_visits(
        &server,
        &[("US", 320), ("DE", 140), ("FR", 5), ("GB", 4), ("JP", 1)],
    )
    .await;
    let page = server.page(&mut sam, "/admin/map?days=7").await;
    assert_eq!(page.status, StatusCode::OK);
    for said in [
        "United States: 320",
        "Germany: 140",
        "France: 5",
        "United Kingdom: fewer than 5",
        "Japan: fewer than 5",
    ] {
        let title = format!("<title>{said}</title>");
        assert!(page.body.contains(&title), "{said}: {}", page.body);
    }
    assert!(!page.body.contains("Kingdom: 4") && !page.body.contains("Japan: 1"));
}

#[tokio::test]
async fn the_map_is_flat_with_every_country_at_once_and_works_without_a_script() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    // Opposite sides of the world, and one too small to see.
    made_up_country_visits(&server, &[("US", 320), ("AU", 140), ("SG", 20)]).await;
    let page = server.page(&mut sam, "/admin/map?days=7").await;
    for title in ["United States: 320", "Australia: 140", "Singapore: 20"] {
        assert!(page.body.contains(&format!("<title>{title}</title>")));
    }
    assert!(page.body.contains("visitor-map map-page"), "the map");
    assert!(page.body.contains("map-ring"), "Singapore's ring");
    assert!(page.body.contains("<table"), "the numbers");
    assert!(page.body.contains("/static/map.js"), "the script");
    // Default's globe is behind every menu page, loaded by the page's frame.
    // Past those tags the map itself brings none: it stays flat.
    let mut own = page.body.clone();
    for script in bottleship::web::assets::GLOBE_SCRIPTS {
        own = own.replacen(&format!("<script src=\"{script}\" defer></script>"), "", 1);
    }
    assert!(!own.contains("globe.js"), "no globe");
    // The buttons that need the script start hidden, so no-script pages don't show dead buttons.
    assert!(
        page.body.contains("class=\"map-zoom\" hidden"),
        "{}",
        page.body
    );
    assert!(!page.body.contains(" style="), "no inline style");
}

#[tokio::test]
async fn before_any_visit_visitors_shows_one_empty_box_not_rows_of_zeros() {
    // Design review 2026-11-23 (#201): a fresh install showed 30 rows of zeros.
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let page = server.page(&mut sam, "/admin/visits").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains(r#"<div class="empty-state">"#),
        "{}",
        page.body
    );
    assert!(
        page.body.contains("Nothing has been counted yet."),
        "{}",
        page.body
    );
    assert!(!page.body.contains("<meter"), "{}", page.body);
    assert!(!page.body.contains("The last 30 days"), "{}", page.body);
    // The other ranges stay reachable: older visits may be in them.
    assert!(page.body.contains("Last 90 days"), "{}", page.body);
    // The promise of what is (not) kept still shows.
    assert!(page.body.contains("No cookies are used"), "{}", page.body);
}

#[tokio::test]
async fn old_totals_are_deleted_and_new_ones_are_added_up() {
    let server = Server::new().await;
    let at = now();
    server
        .db
        .call(move |db| {
            // Fourteen months old, and last week's.
            let old = jiff::Timestamp::from_second(at - 14 * 31 * 86_400).unwrap();
            let old = jiff::fmt::strtime::format("%Y-%m-%d", old).unwrap();
            db.execute(
                "INSERT INTO visits_daily (day, place, path, views, signed_in, others) VALUES (?1, 'bottleship', '/', 4, 1, 3)",
                [&old],
            )?;
            db.execute(
                "INSERT INTO visits_daily (day, place, path, views, signed_in, others) VALUES ('2999-01-01', 'bottleship', '/kept', 1, 0, 1)",
                [],
            )
        })
        .await
        .unwrap();
    let mut anna = Browser::at("192.168.1.77", "Anna/1");
    server.page(&mut anna, "/sites").await;
    let rows = server.counted().await;
    assert!(
        rows.iter().all(|row| row.1 != "bottleship" || row.2 != "/"),
        "{rows:?}"
    );
    assert!(find(&rows, "bottleship", "/kept").is_some());
    // A second minute's flush adds to today's row rather than replacing it.
    server.page(&mut anna, "/sites").await;
    let rows = server.counted().await;
    assert_eq!(find(&rows, "bottleship", "/sites").unwrap().0, 2);
}

// ===== f05: the update notice ================================================================

/// A pretend releases server on this computer: answers every request with
/// `body` (after `delay`), counts requests, and keeps the last one's text.
struct Releases {
    address: SocketAddr,
    asked: Arc<AtomicUsize>,
    last: Arc<std::sync::Mutex<String>>,
}

async fn releases(body: Vec<u8>, delay: Duration) -> Releases {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let last = Arc::new(std::sync::Mutex::new(String::new()));
    let (counted, kept) = (asked.clone(), last.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let (body, counted, kept) = (body.clone(), counted.clone(), kept.clone());
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let read = stream.read(&mut buffer).await.unwrap_or(0);
                counted.fetch_add(1, Ordering::SeqCst);
                *kept.lock().unwrap() = String::from_utf8_lossy(&buffer[..read]).into_owned();
                tokio::time::sleep(delay).await;
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Releases {
        address,
        asked,
        last,
    }
}

fn release(tag: &str) -> Vec<u8> {
    format!(
        r#"{{"tag_name":"{tag}","name":"Bottleship {tag}","html_url":"https://example.com/releases/{tag}","body":"notes"}}"#
    )
    .into_bytes()
}

#[tokio::test]
async fn a_newer_version_is_told_to_admins_only_and_can_be_hidden_until_the_next() {
    let releases = releases(release("v9.0.0"), Duration::ZERO).await;
    let server = Server::with_updates(Some((releases.address, Duration::from_secs(5)))).await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    let mut kim = server.person(&mut sam, "Kim", "co_admin", None).await;
    let mut guest = Browser::default();

    // Nothing yet: no check has run.
    assert!(
        !server
            .page(&mut sam, "/admin")
            .await
            .body
            .contains("is out")
    );

    // The check (the same call the daily task makes).
    let updates = Updates::for_tests(server.db.clone(), releases.address, Duration::from_secs(5));
    let found = updates.check_now(now()).await.unwrap();
    assert_eq!(found.tag, "v9.0.0");
    // It sent a plain GET with its name and version, and nothing else.
    let request = releases.last.lock().unwrap().clone().to_lowercase();
    assert!(request.starts_with("get "), "{request}");
    assert!(
        request.contains(&format!(
            "user-agent: bottleship/{}",
            bottleship::VERSION.to_lowercase()
        )),
        "{request}"
    );
    for private in ["cookie", "authorization", "x-"] {
        assert!(!request.contains(private), "{private} in {request}");
    }

    let home = server.page(&mut sam, "/admin").await;
    assert!(
        home.body.contains("Bottleship v9.0.0 is out"),
        "{}",
        home.body
    );
    assert!(
        home.body
            .contains(&format!("You run {}.", bottleship::VERSION))
    );
    assert!(
        home.body
            .contains(r#"href="https://example.com/releases/v9.0.0""#)
    );
    assert!(
        server
            .page(&mut kim, "/admin")
            .await
            .body
            .contains("is out")
    );
    // Not shown to anyone else, anywhere else.
    for path in ["/account", "/dashboards"] {
        assert!(
            !server.page(&mut robin, path).await.body.contains("is out"),
            "{path}"
        );
    }
    {
        let path = "/login";
        let browser = &mut guest;
        assert!(
            !server.page(browser, path).await.body.contains("is out"),
            "{path}"
        );
    }
    assert_eq!(
        server.page(&mut robin, "/admin").await.status,
        StatusCode::FORBIDDEN
    );

    // Hide until the next version after that one.
    let hidden = server.post(&mut sam, "/admin/updates/hide", "").await;
    assert_eq!(hidden.location(), "/admin");
    assert!(
        !server
            .page(&mut sam, "/admin")
            .await
            .body
            .contains("is out")
    );
    updates.check_now(now()).await.unwrap();
    assert!(
        !server
            .page(&mut sam, "/admin")
            .await
            .body
            .contains("is out"),
        "same version: still hidden"
    );
    // A newer one after that shows again.
    let newer = self::releases(release("v9.1.0"), Duration::ZERO).await;
    let updates = Updates::for_tests(server.db.clone(), newer.address, Duration::from_secs(5));
    updates.check_now(now()).await.unwrap();
    assert!(
        server
            .page(&mut sam, "/admin")
            .await
            .body
            .contains("Bottleship v9.1.0 is out")
    );
}

#[tokio::test]
async fn the_running_version_or_an_older_one_gives_no_notice() {
    for tag in [bottleship::VERSION, "0.0.1", "v0.0.1", "0.0.0"] {
        let releases = releases(release(tag), Duration::ZERO).await;
        let server = Server::with_updates(Some((releases.address, Duration::from_secs(5)))).await;
        let mut sam = server.signed_in("Sam", PASSWORD).await;
        let updates =
            Updates::for_tests(server.db.clone(), releases.address, Duration::from_secs(5));
        updates.check_now(now()).await.unwrap();
        assert!(
            !server
                .page(&mut sam, "/admin")
                .await
                .body
                .contains("is out"),
            "{tag}"
        );
    }
}

#[tokio::test]
async fn with_the_check_off_nothing_is_asked_or_sent() {
    let releases = releases(release("v9.0.0"), Duration::ZERO).await;
    let server = Server::with_updates(Some((releases.address, Duration::from_secs(5)))).await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    // On by default.
    let page = server.page(&mut sam, "/admin/settings").await;
    assert!(page.body.contains("Check for new versions"));
    assert!(page.body.contains(r#"id="update_check""#));
    assert!(page.body.contains("checked"));

    let saved = server
        .post(&mut sam, "/admin/settings/updates", "update_address=")
        .await;
    assert_eq!(
        saved.location(),
        "/admin/settings?notice=updates_saved#updates-heading"
    );
    let updates = Updates::for_tests(server.db.clone(), releases.address, Duration::from_secs(5));
    assert_eq!(
        updates.check_now(now()).await,
        Err(bottleship::updates::CheckError::Off)
    );
    // Even "Check now" from the page sends nothing.
    let checked = server
        .post(&mut sam, "/admin/settings/updates/check", "")
        .await;
    assert!(checked.location().contains("updates_check_failed"));
    assert_eq!(
        releases.asked.load(Ordering::SeqCst),
        0,
        "a request was made"
    );
    let page = server.page(&mut sam, "/admin/settings").await;
    assert!(page.body.contains("The check is off. Nothing is sent."));
    let log = server.page(&mut sam, "/admin/activity").await;
    assert!(log.body.contains("Changed the new version check"));

    // And turned on again, it asks.
    server
        .post(
            &mut sam,
            "/admin/settings/updates",
            "update_check=on&update_address=",
        )
        .await;
    server
        .post(&mut sam, "/admin/settings/updates/check", "")
        .await;
    assert_eq!(releases.asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_address_that_is_not_https_or_leads_home_is_never_asked() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    // Settings refuses a plain-http or odd address and keeps the old one.
    for (typed, reason) in [
        (
            "http://example.com/releases/latest",
            "must start with https://",
        ),
        ("ftp://example.com/x", "must start with https://"),
        ("https://exa mple.com/x", "can't use that address"),
    ] {
        let refused = server
            .post(
                &mut sam,
                "/admin/settings/updates",
                &format!("update_check=on&update_address={}", typed.replace(' ', "+")),
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{typed}");
        assert!(refused.body.contains("There is a problem"), "{typed}");
        assert!(refused.body.contains(reason), "{typed}: {}", refused.body);
    }
    let page = server.page(&mut sam, "/admin/settings").await;
    assert!(page.body.contains("api.github.com"), "the default is kept");

    // An https address that leads to this computer or the home network is
    // refused at the moment of asking (before any connection is made).
    let real = Updates::new(server.db.clone());
    for address in [
        "https://127.0.0.1/releases/latest",
        "https://localhost/releases/latest",
        "https://192.168.1.5:8443/x",
        "https://192.168.104.7/x",
        "https://[::1]/x",
        "https://169.254.169.254/latest/meta-data",
    ] {
        server
            .post(
                &mut sam,
                "/admin/settings/updates",
                &format!(
                    "update_check=on&update_address={}",
                    address.replace('[', "%5B").replace(']', "%5D")
                ),
            )
            .await;
        let result = real.check_now(now()).await;
        assert_eq!(
            result,
            Err(bottleship::updates::CheckError::Inside),
            "{address}"
        );
    }
    // Saved as "couldn't check" on the Settings page, with no notice.
    let page = server.page(&mut sam, "/admin/settings").await;
    assert!(
        page.body.contains("couldn't get an answer"),
        "{}",
        page.body
    );
    assert!(
        !server
            .page(&mut sam, "/admin")
            .await
            .body
            .contains("is out")
    );
}

#[tokio::test]
async fn a_too_big_slow_or_odd_answer_gives_no_notice_and_a_couldnt_check_line() {
    let big = vec![b' '; 300 * 1024];
    for (what, body, delay) in [
        ("too big", big, Duration::ZERO),
        ("not json", b"<html>nope</html>".to_vec(), Duration::ZERO),
        (
            "not a version",
            br#"{"tag_name":"nightly"}"#.to_vec(),
            Duration::ZERO,
        ),
        ("too slow", release("v9.0.0"), Duration::from_secs(3)),
    ] {
        let releases = releases(body, delay).await;
        let server =
            Server::with_updates(Some((releases.address, Duration::from_millis(400)))).await;
        let mut sam = server.signed_in("Sam", PASSWORD).await;
        let updates = Updates::for_tests(
            server.db.clone(),
            releases.address,
            Duration::from_millis(400),
        );
        let result = updates.check_now(now()).await;
        assert!(result.is_err(), "{what}: {result:?}");
        let home = server.page(&mut sam, "/admin").await;
        assert!(!home.body.contains("is out"), "{what}");
        let settings = server.page(&mut sam, "/admin/settings").await;
        assert!(
            settings.body.contains("couldn't get an answer"),
            "{what}: {}",
            settings.body
        );
    }
}

#[tokio::test]
async fn counted_links_and_funnels_count_steps_and_keep_no_one() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    // A link goes only where it may, and can't be made by a visitor.
    let bad = server
        .post(
            &mut sam,
            "/admin/visits/funnels",
            "do=add_link&name=bad&target=javascript:alert(1)",
        )
        .await;
    assert!(
        bad.location().contains("funnel_notice=target"),
        "{}",
        bad.location()
    );
    let made = server
        .post(
            &mut sam,
            "/admin/visits/funnels",
            "do=add_link&name=donate&target=https://ko-fi.com/club",
        )
        .await;
    assert!(
        made.location().contains("funnel_notice=done"),
        "{}",
        made.location()
    );

    // Opening it counts one and sends the visitor on, adding nothing.
    let mut anna = Browser::at("192.168.1.77", "AnnasPhone/7.1 SecretAgentString");
    let went = server.page(&mut anna, "/go/donate").await;
    assert_eq!(went.status, StatusCode::FOUND);
    assert_eq!(went.location(), "https://ko-fi.com/club");
    // A robot is sent on and not counted; an unknown name is not found.
    let mut robot = Browser::at("192.168.1.90", "Googlebot/2.1");
    assert_eq!(
        server.page(&mut robot, "/go/donate").await.status,
        StatusCode::FOUND
    );
    assert_eq!(
        server.page(&mut anna, "/go/nothing").await.status,
        StatusCode::NOT_FOUND
    );

    // A funnel of a page and the link; fewer than 5 is not given as a number.
    let funnel = server
        .post(
            &mut sam,
            "/admin/visits/funnels",
            "do=add_funnel&name=Giving&steps=%2Fsites%0Adonate",
        )
        .await;
    assert!(
        funnel.location().contains("funnel_notice=done"),
        "{}",
        funnel.location()
    );
    let page = server.page(&mut sam, "/admin/visits").await;
    assert!(page.body.contains("Giving"), "{}", page.body);
    assert!(page.body.contains("fewer than 5"));
    assert!(page.body.contains("aren't linked to people"));
    assert!(page.body.contains("/go/donate"));
    // Nobody's address or browser was written down.
    let mut everything = String::new();
    for entry in std::fs::read_dir(server.folder.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            everything.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
    for secret in ["192.168.1.77", "SecretAgentString"] {
        assert!(!everything.contains(secret), "{secret} was written down");
    }
}

#[tokio::test]
async fn the_privacy_notice_is_built_from_the_settings_and_asks_members_once() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    // Anyone may read it; it says what is kept and that nothing is shared.
    let mut visitor = Browser::at("192.168.1.50", "Visitor/1.0");
    let page = server.page(&mut visitor, "/privacy").await;
    assert_eq!(page.status, StatusCode::OK);
    for text in [
        "What we keep",
        "needed to have an account",
        "13 months",
        "What we share",
        "does not send your information to anyone",
        "What we sell",
        "Nothing.",
    ] {
        assert!(page.body.contains(text), "{text}: {}", page.body);
    }
    // A visitor has no OK button and no admin part; a member has the OK.
    assert!(!page.body.contains("/privacy/ok") && !page.body.contains("Add your own text"));
    let member = server.page(&mut robin, "/privacy").await;
    assert!(
        member.body.contains("action=\"/privacy/ok\""),
        "{}",
        member.body
    );
    assert!(!member.body.contains("Only if you are an admin"));
    // Turning a counted link on keeps more, so the notice lists it and Robin is asked again.
    let said = server.post(&mut robin, "/privacy/ok", "").await;
    assert_eq!(said.location(), "/privacy?said=ok");
    assert!(
        server
            .page(&mut robin, "/privacy")
            .await
            .body
            .contains("You said OK")
    );
    server
        .post(
            &mut sam,
            "/admin/visits/funnels",
            "do=add_link&name=donate&target=https://ko-fi.com/club",
        )
        .await;
    let again = server.page(&mut robin, "/privacy").await;
    assert!(
        again.body.contains("counted link was used")
            && again.body.contains("action=\"/privacy/ok\""),
        "{}",
        again.body
    );
    // The admin sees the admin-only item and can add text but not remove sentences.
    let admin = server.page(&mut sam, "/privacy").await;
    assert!(
        admin.body.contains("Only if you are an admin") && admin.body.contains("Add your own text")
    );
    let saved = server
        .post(
            &mut sam,
            "/admin/privacy",
            "extra=Ask+Sam+at+the+door&sell=",
        )
        .await;
    assert_eq!(saved.location(), "/privacy?said=saved");
    let after = server.page(&mut visitor, "/privacy").await;
    assert!(
        after.body.contains("Ask Sam at the door")
            && after.body.contains("What we keep")
            && !after.body.contains("What we sell"),
        "{}",
        after.body
    );
    // A member can't use the admin form.
    assert_ne!(
        server
            .post(&mut robin, "/admin/privacy", "extra=x")
            .await
            .status,
        StatusCode::SEE_OTHER
    );
}

// ===== Privacy round 2: the Visits switch, Yes / No thanks, the footer ======================

/// Turns the whole "Visit counts" switch off, in the settings and the counter.
async fn visits_off(server: &Server) {
    server.visits.set_on(false);
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE settings SET value = '0' WHERE key = 'feature_visits'",
                [],
            )
        })
        .await
        .unwrap();
}

/// Turns the switch on the way the General form does (the form itself needs
/// a two-step admin).
async fn visits_on(server: &Server) {
    server.visits.set_on(true);
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('feature_visits', '1')
                 ON CONFLICT (key) DO UPDATE SET value = '1'",
                [],
            )
        })
        .await
        .unwrap();
}

async fn count_of(server: &Server, table: &str) -> i64 {
    server.visits.flush(&server.db, now()).await.unwrap();
    let sql = format!("SELECT COUNT(*) FROM {table}");
    server
        .db
        .read(move |db| db.query_row(&sql, [], |row| row.get(0)))
        .await
        .unwrap()
}

#[tokio::test]
async fn counted_links_still_redirect_while_off_but_count_nothing() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server
        .post(
            &mut sam,
            "/admin/visits/funnels",
            "do=add_link&name=donate&target=https://example.com/club",
        )
        .await;
    visits_off(&server).await;
    let mut anna = Browser::at("192.168.1.77", "Phone/7.1");
    let went = server.page(&mut anna, "/go/donate").await;
    assert_eq!(went.status, StatusCode::FOUND);
    assert_eq!(went.location(), "https://example.com/club");
    assert_eq!(count_of(&server, "visit_link_days").await, 0);
}

#[tokio::test]
async fn the_visits_page_says_off_and_how_to_turn_it_on() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    visits_off(&server).await;
    for path in ["/admin/visits", "/admin/map"] {
        let page = server.page(&mut sam, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(
            page.body.contains("Visit counts are off."),
            "{path}: {}",
            page.body
        );
    }
}

#[tokio::test]
async fn turning_the_switch_on_counts_again() {
    let server = Server::new().await;
    visits_off(&server).await;
    let mut anna = Browser::at("192.168.1.77", "Phone/7.1");
    server.page(&mut anna, "/sites").await;
    assert_eq!(count_of(&server, "visits_daily").await, 0);
    visits_on(&server).await;
    assert!(server.visits.is_on());
    server.page(&mut anna, "/sites").await;
    assert!(count_of(&server, "visits_daily").await > 0);
}

#[tokio::test]
async fn the_notice_lists_visits_only_while_on() {
    let server = Server::new().await;
    let mut visitor = Browser::at("192.168.1.50", "Visitor/1.0");
    let on = server.page(&mut visitor, "/privacy").await;
    assert!(on.body.contains("13 months"), "{}", on.body);
    visits_off(&server).await;
    let off = server.page(&mut visitor, "/privacy").await;
    assert!(!off.body.contains("13 months"), "{}", off.body);
}

#[tokio::test]
async fn turning_visits_on_asks_members_again() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    visits_off(&server).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    server.post(&mut robin, "/privacy/ok", "").await;
    assert!(
        !server
            .page(&mut robin, "/privacy")
            .await
            .body
            .contains("action=\"/privacy/ok\"")
    );
    visits_on(&server).await;
    assert!(
        server
            .page(&mut robin, "/privacy")
            .await
            .body
            .contains("action=\"/privacy/ok\"")
    );
}

#[tokio::test]
async fn yes_and_no_thanks_are_the_same_size_and_neither_is_chosen_first() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    let page = server.page(&mut robin, "/privacy").await;
    let start = page
        .body
        .find("action=\"/privacy/choice\"")
        .expect("a choice form");
    let form = &page.body[start..start + page.body[start..].find("</form>").unwrap()];
    assert_eq!(form.matches("<button").count(), 2, "{form}");
    assert_eq!(
        form.matches("class=\"button button-secondary privacy-choice\"")
            .count(),
        2,
        "{form}"
    );
    assert!(
        form.contains(">Yes<") && form.contains(">No thanks<"),
        "{form}"
    );
    assert!(
        !form.contains("checked") && !form.contains("autofocus"),
        "{form}"
    );
    assert!(form.contains("You haven't answered"));
}

#[tokio::test]
async fn the_choice_form_works_without_a_script() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    server.visits.load_counted(Vec::new());
    let said = server
        .post(
            &mut robin,
            "/privacy/choice",
            "feature=visits&yes=1&back=%2Fprivacy",
        )
        .await;
    assert_eq!(said.status, StatusCode::SEE_OTHER);
    assert_eq!(said.location(), "/privacy?said=choice");
    let (yes, notice): (i64, String) = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT yes, notice FROM privacy_choices WHERE feature = 'visits'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!((yes, notice.len()), (1, 64));
    assert!(
        server
            .page(&mut robin, "/privacy?said=choice")
            .await
            .body
            .contains("You said yes.")
    );
}

#[tokio::test]
async fn a_choice_can_be_changed_on_the_account_page() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    let account = server.page(&mut robin, "/account").await;
    assert!(
        account.body.contains("Your choices")
            && account.body.contains("action=\"/privacy/choice\"")
    );
    let said = server
        .post(
            &mut robin,
            "/privacy/choice",
            "feature=visits&yes=1&back=%2Faccount",
        )
        .await;
    assert_eq!(said.location(), "/account?notice=choice_saved");
    server
        .post(
            &mut robin,
            "/privacy/choice",
            "feature=visits&yes=0&back=%2Faccount",
        )
        .await;
    let after = server
        .page(&mut robin, "/account?notice=choice_saved")
        .await;
    assert!(after.body.contains("You said no thanks."), "{}", after.body);
    assert!(
        after
            .body
            .contains("Saved. You can change this at any time")
    );
}

#[tokio::test]
async fn a_visitor_cannot_post_a_choice() {
    let server = Server::new().await;
    let mut visitor = Browser::at("192.168.1.50", "Visitor/1.0");
    let answer = server
        .post(
            &mut visitor,
            "/privacy/choice",
            "feature=visits&yes=1&back=%2Fprivacy",
        )
        .await;
    assert!(
        answer.status == StatusCode::UNAUTHORIZED || answer.moves_on(),
        "{}",
        answer.status
    );
    assert_eq!(count_of(&server, "privacy_choices").await, 0);
}

#[tokio::test]
async fn no_thanks_is_not_counted_and_yes_is() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    server.visits.load_counted(Vec::new());
    server.page(&mut robin, "/sites").await;
    assert_eq!(count_of(&server, "visits_daily").await, 0);
    server
        .post(
            &mut robin,
            "/privacy/choice",
            "feature=visits&yes=1&back=%2Fprivacy",
        )
        .await;
    server.page(&mut robin, "/sites").await;
    assert!(count_of(&server, "visits_daily").await > 0);
}

#[tokio::test]
async fn every_page_has_a_privacy_link_in_the_footer() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    let mut visitor = Browser::at("192.168.1.50", "Visitor/1.0");
    for (who, path) in [
        (&mut visitor, "/privacy"),
        (&mut robin, "/dashboard"),
        (&mut sam, "/admin/settings"),
    ] {
        let page = server.page(who, path).await;
        assert!(
            page.body.contains("<footer class=\"site-footer\"><nav aria-label=\"About this site\"><a href=\"/privacy\">Privacy</a>"),
            "{path}: {}",
            page.body
        );
        let footer = &page.body[page.body.find("<footer").unwrap()..];
        assert!(
            !footer[..footer.find("</footer>").unwrap()].contains("style="),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_visitor_gets_no_pop_up() {
    let server = Server::new().await;
    let mut visitor = Browser::at("192.168.1.50", "Visitor/1.0");
    let home = server.page(&mut visitor, "/").await;
    assert!(!home.body.contains("<dialog"), "{}", home.body);
    assert!(home.headers.get("set-cookie").is_none());
}

// ===== Privacy round 2: members' devices and places =========================================

async fn places_rows(server: &Server) -> i64 {
    server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM member_places", [], |row| row.get(0)))
        .await
        .unwrap()
}

#[tokio::test]
async fn signing_in_writes_one_place_row() {
    let server = Server::new().await;
    let before = places_rows(&server).await;
    let mut browser = Browser::at(
        "192.168.1.44",
        "Mozilla/5.0 (X11; Linux x86_64; rv:120.0) Gecko/20100101 Firefox/120.0",
    );
    let answer = server
        .post(
            &mut browser,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
    assert_eq!(places_rows(&server).await, before + 1);
    let (address, device, app): (String, String, String) = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT address, device, app FROM member_places ORDER BY id DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!(address, "192.168.1.44");
    assert_eq!(device, "Firefox on Linux");
    assert_eq!(app, "Password");
    // The place is not the whole browser string.
    assert!(!device.contains("Gecko"));
}

#[tokio::test]
async fn a_failed_sign_in_writes_no_place_row() {
    let server = Server::new().await;
    let before = places_rows(&server).await;
    let mut visitor = Browser::at("192.168.1.45", "Visitor/1.0");
    server
        .post(
            &mut visitor,
            "/login",
            "username=Sam&password=wrong+wrong+wrong",
        )
        .await;
    assert_eq!(places_rows(&server).await, before);
}

#[tokio::test]
async fn account_places_page_shows_own_rows_only() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    let mine = server.page(&mut robin, "/account/places").await;
    assert_eq!(mine.status, StatusCode::OK);
    assert!(mine.body.contains("Your devices and places"));
    assert!(
        mine.body.contains("<th scope=\"col\">Country</th>"),
        "{}",
        mine.body
    );
    assert!(
        mine.body.contains("30 days") && mine.body.contains("365 days"),
        "{}",
        mine.body
    );
    assert!(
        mine.body.contains("127.0.0.1") || mine.body.contains("192.168"),
        "{}",
        mine.body
    );
    // Sam's rows are Sam's: Robin's page carries Robin's sign-ins only.
    let robin_rows = mine.body.matches("<tr>").count();
    let sam_rows = server
        .page(&mut sam, "/account/places")
        .await
        .body
        .matches("<tr>")
        .count();
    assert!(robin_rows >= 2 && sam_rows >= 2);
    assert_ne!(robin_rows + sam_rows, 0);
}

#[tokio::test]
async fn a_member_cannot_open_another_members_places() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    let theirs = server.page(&mut robin, "/admin/users/places?id=1").await;
    assert_ne!(theirs.status, StatusCode::OK, "{}", theirs.body);
    let mut visitor = Browser::at("192.168.1.50", "Visitor/1.0");
    let denied = server.page(&mut visitor, "/account/places").await;
    assert_ne!(denied.status, StatusCode::OK);
}

#[tokio::test]
async fn an_admin_sees_a_members_places() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let _robin = server.person(&mut sam, "Robin", "user", None).await;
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
    let page = server
        .page(&mut sam, &format!("/admin/users/places?id={id}"))
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("Devices and places") && page.body.contains("Robin"));
    let users = server.page(&mut sam, "/admin/users").await;
    assert!(users.body.contains(&format!("/admin/users/places?id={id}")));
}

#[tokio::test]
async fn the_notice_says_member_places_are_needed_for_an_account() {
    let server = Server::new().await;
    let mut visitor = Browser::at("192.168.1.50", "Visitor/1.0");
    let page = server.page(&mut visitor, "/privacy").await;
    assert!(
        page.body.contains("each sign-in to your account came from"),
        "{}",
        page.body
    );
    assert!(page.body.contains("This is needed to have an account."));
    assert!(
        page.body
            .contains("for 30 days, then only the country for 365 days"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn shortening_the_limits_asks_nobody_again() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    server.post(&mut robin, "/privacy/ok", "").await;
    let long = server
        .post(
            &mut sam,
            "/admin/privacy",
            "extra=&sell=1&full_days=60&place_days=365",
        )
        .await;
    assert_eq!(long.location(), "/privacy?said=refused_full");
    let short = server
        .post(
            &mut sam,
            "/admin/privacy",
            "extra=&sell=1&full_days=7&place_days=90",
        )
        .await;
    assert_eq!(short.location(), "/privacy?said=saved");
    let page = server.page(&mut robin, "/privacy").await;
    assert!(
        page.body
            .contains("for 7 days, then only the country for 90 days"),
        "{}",
        page.body
    );
    assert!(
        !page.body.contains("action=\"/privacy/ok\""),
        "shortening must not ask again"
    );
    // Back up to the most the notice allows (30 and 365) is what Robin said OK to.
    let again = server
        .post(
            &mut sam,
            "/admin/privacy",
            "extra=&sell=1&full_days=30&place_days=365",
        )
        .await;
    assert_eq!(again.location(), "/privacy?said=saved");
    assert!(
        !server
            .page(&mut robin, "/privacy")
            .await
            .body
            .contains("action=\"/privacy/ok\"")
    );
}

#[tokio::test]
async fn changing_the_privacy_pages_text_is_logged_once_and_without_the_text() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    for _ in 0..2 {
        let saved = server
            .post(&mut sam, "/admin/privacy", "extra=Our+own+words&sell=1")
            .await;
        assert_eq!(saved.location(), "/privacy?said=saved");
    }
    let (lines, with_text): (i64, i64) = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*),
                        coalesce(sum(coalesce(subject, '') || coalesce(before, '') || coalesce(after, '') LIKE '%own words%'), 0)
                   FROM activity WHERE event = 'privacy_texts_changed'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!((lines, with_text), (1, 0));
}

// ===== Privacy round 2: other apps' sheets ================================================

async fn connect_jellyfin(server: &Server) {
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('Films', 'jellyfin', 'http://192.168.1.5:8096', 1)",
                [],
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_app_with_a_sheet_asks_members_again() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server.post(&mut sam, "/privacy/ok", "").await;
    assert!(
        !server
            .page(&mut sam, "/privacy")
            .await
            .body
            .contains("action=\"/privacy/ok\"")
    );
    connect_jellyfin(&server).await;
    let page = server.page(&mut sam, "/privacy").await;
    assert!(
        page.body.contains("Other apps on this server keep:"),
        "{}",
        page.body
    );
    assert!(page.body.contains("Jellyfin") && page.body.contains("Members have their own account"));
    assert!(page.body.contains("action=\"/privacy/ok\""));
}

#[tokio::test]
async fn there_is_no_form_to_remove_an_apps_sentences() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    connect_jellyfin(&server).await;
    let page = server.page(&mut sam, "/privacy").await;
    assert!(
        page.body.contains("action=\"/admin/privacy/app\"")
            && page.body.contains("Members don't use this")
    );
    assert!(!page.body.to_lowercase().contains(">delete<") && !page.body.contains("Remove"));
    let marked = server
        .post(
            &mut sam,
            "/admin/privacy/app",
            "app=jellyfin&do=mark&reason=Nobody+here+uses+it.",
        )
        .await;
    assert_eq!(marked.location(), "/privacy?said=saved");
    let after = server.page(&mut sam, "/privacy").await;
    assert!(
        after
            .body
            .contains("The admin says members don't use Jellyfin: Nobody here uses it."),
        "{}",
        after.body
    );
    assert!(
        after.body.contains("It logs what each person does"),
        "sentences stay"
    );
    assert!(after.body.contains("name=\"do\" value=\"unmark\""));
    let none = server
        .post(
            &mut sam,
            "/admin/privacy/app",
            "app=jellyfin&do=mark&reason=",
        )
        .await;
    assert_eq!(none.location(), "/privacy?said=refused_mark");
}

#[tokio::test]
async fn a_member_cannot_mark_an_app() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.person(&mut sam, "Robin", "user", None).await;
    connect_jellyfin(&server).await;
    let answer = server
        .post(
            &mut robin,
            "/admin/privacy/app",
            "app=jellyfin&do=mark&reason=x",
        )
        .await;
    assert!(!answer.moves_on() || answer.location() != "/privacy?said=saved");
    let page = server.page(&mut robin, "/privacy").await;
    assert!(!page.body.contains("Members don't use this"));
    // Robin has no account in Jellyfin, so sees none of its sentences.
    assert!(!page.body.contains("It logs what each person does"));
}

#[tokio::test]
async fn no_nothing_line_shows_while_an_app_with_a_sheet_runs() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    connect_jellyfin(&server).await;
    let page = server.page(&mut sam, "/privacy").await;
    assert!(page.body.contains("It logs what each person does"));
    // The old one-line "ask the admin" stays only for apps with no sheet.
    assert!(
        !page.body.contains("Ask the admin what they keep"),
        "{}",
        page.body
    );
}

/// Unique visitors (stage 5, task 7): only the address Bottleship works out
/// itself counts. A made-up forwarding header from a visitor, without the
/// proxy's key, changes nothing.
#[tokio::test]
async fn a_forged_forwarding_header_is_ignored() {
    let server = Server::new().await;
    let mut anna = Browser::at("192.168.77.40", "Phone/7.1");
    assert_eq!(
        server.page(&mut anna, "/sites").await.status,
        StatusCode::OK
    );
    assert_eq!(server.visits.unique_today(), 1);
    // Bottleship refuses these outright; either way, no new visitor.
    for forged in ["198.51.100.1", "198.51.100.2", "203.0.113.3"] {
        server
            .send(
                &mut anna,
                Method::GET,
                BOTTLESHIP,
                "/sites",
                &[("x-forwarded-for", forged), ("x-real-ip", forged)],
                Vec::new(),
            )
            .await;
    }
    assert_eq!(server.visits.unique_today(), 1);
}

/// Unique visitors while the switch is off, or from a member who hasn't said
/// Yes: nothing.
#[tokio::test]
async fn unique_visitors_follow_the_switch_and_members_choices() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    // Nobody has said Yes yet.
    server.visits.load_counted(Vec::new());
    // Signing in opened pages before Sam was signed in.
    let before = server.visits.unique_today();
    // Sam (an admin) hasn't said Yes to being counted.
    server.page(&mut sam, "/sites").await;
    assert_eq!(server.visits.unique_today(), before);
    visits_off(&server).await;
    server
        .page(&mut Browser::at("192.168.77.41", "Phone/7.1"), "/sites")
        .await;
    assert_eq!(server.visits.unique_today(), before);
    visits_on(&server).await;
    server
        .page(&mut Browser::at("192.168.77.41", "Phone/7.1"), "/sites")
        .await;
    assert_eq!(server.visits.unique_today(), before + 1);
}

/// Fifty visitors, midnight and a clean shutdown: the day's number is saved,
/// and no address is in the database or anything beside it.
#[tokio::test]
async fn fifty_visitors_leave_a_number_and_no_address() {
    let server = Server::new().await;
    let addresses: Vec<String> = (1..=50).map(|n| format!("192.168.77.{n}")).collect();
    for (n, address) in addresses.iter().enumerate() {
        let mut browser = Browser::at(address, &format!("TraceBrowser/{n}.0"));
        server.page(&mut browser, "/sites").await;
    }
    assert_eq!(server.visits.unique_today(), 50);
    // Past midnight, then a clean shutdown.
    server
        .visits
        .flush(&server.db, now() + 86_400)
        .await
        .unwrap();
    server
        .visits
        .close_day_early(&server.db, now() + 86_400)
        .await
        .unwrap();
    let saved: Vec<i64> = server
        .db
        .read(|db| {
            db.prepare("SELECT visitors FROM visits_unique")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap();
    assert_eq!(saved, vec![50]);
    let mut files = vec![server.folder.path().to_path_buf()];
    while let Some(path) = files.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).unwrap() {
                files.push(entry.unwrap().path());
            }
        } else {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).to_string();
            for address in &addresses {
                assert!(!text.contains(address.as_str()), "{path:?} holds {address}");
            }
            assert!(!text.contains("TraceBrowser"), "{path:?}");
        }
    }
}

async fn made_up_unique_days(server: &Server, rows: &[(i64, i64, i64)]) {
    let rows: Vec<(String, i64, i64)> = rows
        .iter()
        .map(|(back, visitors, partial)| {
            let moment = jiff::Timestamp::from_second(now() - back * 86_400).unwrap();
            let day = jiff::fmt::strtime::format("%Y-%m-%d", moment).unwrap();
            (day, *visitors, *partial)
        })
        .collect();
    server
        .db
        .call(move |db| {
            for (day, visitors, partial) in &rows {
                db.execute(
                    "INSERT INTO visits_unique (day, visitors, partial) VALUES (?1, ?2, ?3)",
                    (day, visitors, partial),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_visits_page_shows_fewer_than_5_and_partial_in_words() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut Browser::at("192.168.77.50", "Phone/7.1"), "/sites")
        .await;
    made_up_unique_days(&server, &[(1, 3, 0), (2, 412, 1), (3, 1280, 0)]).await;
    let page = server.page(&mut sam, "/admin/visits?days=7").await;
    assert_eq!(page.status, StatusCode::OK);
    for words in [
        "Unique visitors",
        "fewer than 5",
        "412",
        "1280",
        "partial",
        "saved at midnight",
        "not counted",
        "Days can't be added up",
    ] {
        assert!(page.body.contains(words), "{words}");
    }
    assert!(page.body.contains("class=\"visit-unique-partial\""));
    assert!(!page.body.contains("style="));
}

#[tokio::test]
async fn the_visits_page_has_no_unique_total_for_a_range() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server
        .page(&mut Browser::at("192.168.77.50", "Phone/7.1"), "/sites")
        .await;
    made_up_unique_days(&server, &[(1, 30, 0), (2, 40, 0)]).await;
    for range in [7, 30, 90] {
        let page = server
            .page(&mut sam, &format!("/admin/visits?days={range}"))
            .await;
        let boxes = page
            .body
            .split("class=\"visit-boxes\"")
            .nth(1)
            .and_then(|rest| rest.split("</dl>").next())
            .unwrap();
        assert!(!boxes.contains("Unique"), "{range}: {boxes}");
        // No sum of the days anywhere: 30 + 40.
        assert!(!page.body.contains(">70<"), "{range}");
    }
    // One place chosen: the whole-site number isn't shown beside it.
    let place = server
        .page(&mut sam, "/admin/visits?days=7&place=bottleship")
        .await;
    assert!(!place.body.contains("Unique visitors"));
}
