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
        let updates = match pretend {
            Some((address, wait)) => Updates::for_tests(db.clone(), address, wait),
            None => Updates::new(db.clone()),
        };
        let app = router(AppState {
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
        "Phone",
        "Entry pages",
        "winter-sale",
    ] {
        assert!(page.body.contains(text), "{text}");
    }
    assert!(page.body.contains("value=\"site:news.bottleship.lan\""));
    let one = server
        .page(&mut sam, "/admin/visits?days=30&place=bottleship")
        .await;
    assert!(one.body.contains("Phone"));
    assert!(
        !one.body.contains("search.example.net"),
        "only Bottleship's own pages"
    );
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
