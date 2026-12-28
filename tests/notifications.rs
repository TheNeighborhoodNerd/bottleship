//! Notifications (#323): the admins' copy of alerts, "your access ends", the
//! Alerts page (/alerts, once /notifications), and what is kept.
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
const PASSWORD: &str = "correct horse battery";
const ROBIN_PASSWORD: &str = "robins own password";
const ADDRESS: &str = "192.168.1.20:50000";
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
    state: AppState,
    auth: Auth,
    db: bottleship::db::Db,
    caddy: bottleship::caddy::Caddy,
    events: bottleship::events::Events,
    mail: bottleship::mail::Mail,
    mailbox: std::sync::Arc<bottleship::mail::Mailbox>,
    /// Set once Bottleship is online: every request then arrives the way Caddy
    /// passes it on.
    proxy_key: Mutex<Option<String>>,
    _folder: TempDir,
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
        let events = bottleship::events::Events::new(db.clone());
        tokio::spawn(bottleship::alerts::keep_alerting(
            events.clone(),
            db.clone(),
            auth.git_sealer(),
            mail.clone(),
        ));
        let state = AppState {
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
            events: events.clone(),
            library: None,
            themes: None,
            pictures: Default::default(),
            db: db.clone(),
            auth: auth.clone(),
            home_networks: Vec::new().into(),
        };
        let app = router(state.clone());
        auth.create_first_admin("Sam", PASSWORD, now())
            .await
            .unwrap();
        Self {
            app,
            state,
            auth,
            db,
            caddy,
            events,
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
}

const DAY: i64 = 24 * 60 * 60;

fn event(kind: EventKind, subject: &str, address: Option<&str>) -> Event {
    Event {
        kind,
        subject: subject.to_string(),
        at: 0,
        address: address.map(str::to_string),
        urgent: false,
    }
}

use bottleship::events::{Event, EventKind};

impl Server {
    async fn id_of(&self, name: &'static str) -> i64 {
        self.db
            .call(move |db| {
                db.query_row("SELECT id FROM accounts WHERE username = ?1", [name], |r| {
                    r.get(0)
                })
            })
            .await
            .unwrap()
    }

    /// Makes `name` a Co-Admin (an admin who is not the owner).
    async fn make_co_admin(&self, name: &'static str) {
        self.db
            .call(move |db| {
                db.execute(
                    "UPDATE accounts SET role = 'admin' WHERE username = ?1",
                    [name],
                )
            })
            .await
            .unwrap();
    }

    async fn alert(&self, event: Event, now: i64) {
        self.db
            .call(move |db| bottleship::notifications::note_alert(db, &event, now))
            .await
            .unwrap();
    }

    async fn rows_of(&self, id: i64) -> Vec<(String, String, String, bool)> {
        self.db
            .call(move |db| {
                db.prepare(
                    "SELECT kind, title, body, read_at IS NULL FROM notifications
                      WHERE account_id = ?1 ORDER BY id",
                )?
                .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
            })
            .await
            .unwrap()
    }

    async fn unread_of(&self, id: i64) -> i64 {
        self.db
            .call(move |db| {
                db.query_row(
                    "SELECT COUNT(*) FROM notifications WHERE account_id = ?1 AND read_at IS NULL",
                    [id],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap()
    }

    async fn insert(&self, id: i64, kind: &'static str, title: &str, at: i64, read: bool) {
        let title = title.to_string();
        self.db
            .call(move |db| {
                db.execute(
                    "INSERT INTO notifications (account_id, kind, title, body, created_at, read_at)
                     VALUES (?1, ?2, ?3, 'body', ?4, ?5)",
                    rusqlite::params![id, kind, title, at, read.then_some(at)],
                )
            })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn an_app_going_down_reaches_every_admin_and_no_member_with_no_places_set_up() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let _robin = server.member(&mut sam, "Robin").await;
    let _co = server.member(&mut sam, "Casey").await;
    server.make_co_admin("Casey").await;
    let (sam_id, robin_id, casey_id) = (
        server.id_of("Sam").await,
        server.id_of("Robin").await,
        server.id_of("Casey").await,
    );
    // Through the real listener: nothing is set up to send to.
    server
        .db
        .call(|db| {
            bottleship::events::record_for(
                db,
                EventKind::AppDown,
                "Jellyfin",
                Some("http://jellyfin.lan"),
                now(),
            )
        })
        .await
        .unwrap();
    server.events.deliver().await.unwrap();
    for _ in 0..100 {
        if server
            .rows_of(casey_id)
            .await
            .iter()
            .any(|r| r.0 == "app_down")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    for id in [sam_id, casey_id] {
        let rows: Vec<_> = server
            .rows_of(id)
            .await
            .into_iter()
            .filter(|r| r.0 == "app_down")
            .collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].0, "app_down");
        assert_eq!(rows[0].1, "App not answering");
        assert!(rows[0].2.contains("About: Jellyfin"), "{}", rows[0].2);
    }
    assert!(server.rows_of(robin_id).await.is_empty());
}

#[tokio::test]
async fn the_same_alert_is_not_doubled_inside_its_quiet_time() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let down = || event(EventKind::BackupFailed, "nightly.tar", None);
    server.alert(down(), 1_000_000).await;
    server.alert(down(), 1_000_000 + 6 * 60 * 60 - 1).await;
    assert_eq!(server.rows_of(sam).await.len(), 1);
    server.alert(down(), 1_000_000 + 6 * 60 * 60 + 1).await;
    assert_eq!(server.rows_of(sam).await.len(), 2);
    // A different subject is its own alert.
    server
        .alert(
            event(EventKind::BackupFailed, "other.tar", None),
            1_000_000 + 6 * 60 * 60 + 2,
        )
        .await;
    assert_eq!(server.rows_of(sam).await.len(), 3);
}

#[tokio::test]
async fn the_inbox_repeat_key_leaves_the_places_alone() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    server
        .alert(event(EventKind::BackupFailed, "nightly.tar", None), 5_000)
        .await;
    assert_eq!(server.rows_of(sam).await.len(), 1);
    let (plain, inbox): (i64, i64) = server
        .db
        .call(|db| {
            Ok((
                db.query_row(
                    "SELECT COUNT(*) FROM alerts_sent WHERE kind = 'backup_failed'",
                    [],
                    |r| r.get(0),
                )?,
                db.query_row(
                    "SELECT COUNT(*) FROM alerts_sent WHERE kind = 'inbox:backup_failed'",
                    [],
                    |r| r.get(0),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!((plain, inbox), (0, 1));
    // The places still judge it as new.
    let sent = server
        .db
        .call(|db| {
            bottleship::alerts::sent_lately(
                db,
                &event(EventKind::BackupFailed, "nightly.tar", None),
                5_001,
            )
        })
        .await
        .unwrap();
    assert!(!sent);
}

#[tokio::test]
async fn app_alerts_are_every_change_at_most_six_an_hour() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    for i in 0..10 {
        let kind = if i % 2 == 0 {
            EventKind::AppDown
        } else {
            EventKind::AppUp
        };
        server
            .alert(
                event(kind, "Jellyfin", Some("http://jellyfin.lan")),
                10_000 + i,
            )
            .await;
    }
    assert_eq!(server.rows_of(sam).await.len(), 6);
    // Another app has its own six, and the next hour its own.
    server
        .alert(
            event(EventKind::AppDown, "Plex", Some("http://plex.lan")),
            10_100,
        )
        .await;
    server
        .alert(
            event(EventKind::AppDown, "Jellyfin", Some("http://jellyfin.lan")),
            10_000 + 3_601,
        )
        .await;
    assert_eq!(server.rows_of(sam).await.len(), 8);
    // The monitors' own count (what the places' catch-up uses) is untouched.
    let held: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM alerts_sent WHERE kind = 'app_down'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(held, 0);
}

#[tokio::test]
async fn co_admin_actions_go_to_the_owner_and_sign_ins_to_the_owner_and_that_admin() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    for name in ["Casey", "Drew"] {
        server.member(&mut sam, name).await;
        server.make_co_admin(name).await;
    }
    let (sam_id, casey, drew) = (
        server.id_of("Sam").await,
        server.id_of("Casey").await,
        server.id_of("Drew").await,
    );
    server
        .alert(
            event(EventKind::CoAdminAction, "Casey removed a token", None),
            100,
        )
        .await;
    assert_eq!(server.rows_of(sam_id).await.len(), 1);
    assert!(server.rows_of(casey).await.is_empty());
    assert!(server.rows_of(drew).await.is_empty());

    server
        .alert(
            event(EventKind::AdminSignIn, "Casey from 203.0.113.0/24", None),
            100,
        )
        .await;
    assert_eq!(server.rows_of(sam_id).await.len(), 2);
    assert_eq!(server.rows_of(casey).await.len(), 1);
    assert!(server.rows_of(drew).await.is_empty());

    // Any other alert goes to every admin.
    server
        .alert(event(EventKind::BackupFailed, "x.tar", None), 100)
        .await;
    for id in [sam_id, casey, drew] {
        assert!(
            server
                .rows_of(id)
                .await
                .iter()
                .any(|r| r.0 == "backup_failed")
        );
    }
}

#[tokio::test]
async fn an_alert_is_stored_as_plain_text_and_escaped_on_the_page() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    server
        .alert(
            event(EventKind::BackupFailed, "<script>x</script>*bold*", None),
            100,
        )
        .await;
    let body = &server.rows_of(sam).await[0].2;
    assert!(
        body.contains("<script>x</script>*bold*"),
        "raw, not defanged: {body}"
    );
    let page = server.get(&mut browser, "/home?bell=all").await;
    assert!(!page.body.contains("<script>x</script>"));
    assert!(page.body.contains("&lt;script&gt;x&lt;/script&gt;"));
}

#[tokio::test]
async fn a_member_without_mail_gets_one_access_notice_once() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server.member(&mut sam, "Robin").await;
    let robin = server.id_of("Robin").await;
    let at = now();
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE accounts SET access_until = ?1 WHERE username = 'Robin'",
                [at + DAY],
            )
        })
        .await
        .unwrap();
    server
        .auth
        .watch_access_once(&server.mail, at)
        .await
        .unwrap();
    server
        .auth
        .watch_access_once(&server.mail, at + 60)
        .await
        .unwrap();
    let rows = server.rows_of(robin).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "access_ends");
    assert!(rows[0].2.contains("ends on"), "{}", rows[0].2);
    assert!(server.mailbox.sent().is_empty());
}

/// The id of the one notification with this title.
async fn id_titled(server: &Server, title: &'static str) -> i64 {
    server
        .db
        .call(move |db| {
            db.query_row(
                "SELECT id FROM notifications WHERE title = ?1",
                [title],
                |r| r.get(0),
            )
        })
        .await
        .unwrap()
}

/// What the bell's Older link asks for (`?bell=…`), if there is one. Each
/// alert's own forms carry the page they came from, so the link is found by
/// its word, not by the first `?bell=` on the page.
fn older_of(body: &str) -> Option<String> {
    let before = &body[..body.find("\">Older<")?];
    Some(before[before.rfind("?bell=")? + "?bell=".len()..].to_string())
}

/// The bell's list on a page (the drop-down in the top bar).
fn bell_list(body: &str) -> String {
    let Some(start) = body.find("class=\"bell-list\"") else {
        return String::new();
    };
    let end = body[start..]
        .find("</ul>")
        .map_or(body.len(), |at| start + at);
    body[start..end].to_string()
}

#[tokio::test]
async fn the_bell_shows_only_the_persons_own_and_marks_them_read_when_asked() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let (sam_id, robin_id) = (server.id_of("Sam").await, server.id_of("Robin").await);
    server
        .insert(sam_id, "backup_failed", "Sams private alert", 100, false)
        .await;
    server
        .insert(robin_id, "access_ends", "Robins own notice", 100, false)
        .await;
    // An alert row left over from when Robin was an admin stays hidden.
    server
        .insert(robin_id, "backup_failed", "Old admin detail", 101, false)
        .await;

    // The page is gone (2026-12-18): its addresses, the older one too,
    // send everyone to Home with the bell open on every alert.
    for browser in [&mut Browser::default(), &mut robin] {
        for old in ["/alerts", "/alerts?before=3", "/notifications?x=1"] {
            let sent = server.get(browser, old).await;
            assert_eq!(sent.status, StatusCode::SEE_OTHER, "{old}");
            assert_eq!(sent.location(), "/home?bell=all", "{old}");
        }
    }

    let before = server.get(&mut robin, "/home").await;
    assert!(before.body.contains("1 unread"), "badge before");
    let bell = server.get(&mut robin, "/home?bell=all").await;
    assert_eq!(bell.status, StatusCode::OK);
    assert!(
        bell.body.contains("id=\"bell\" open"),
        "asked for, it is open"
    );
    let list = bell_list(&bell.body);
    assert!(list.contains("Robins own notice"), "{list}");
    assert!(!list.contains("Sams private alert"));
    assert!(!list.contains("Old admin detail"));
    assert!(list.contains("Mark read"));
    // Looking marks nothing read.
    assert!(
        server
            .get(&mut robin, "/home")
            .await
            .body
            .contains("1 unread")
    );

    // Someone else's id changes nothing.
    let sams = id_titled(&server, "Sams private alert").await;
    let answer = server
        .post(
            &mut robin,
            "/alerts/read",
            &format!("ids={sams}&back=%2Fhome%3Fbell%3Dall"),
        )
        .await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(
        answer.location(),
        "/home?bell=all",
        "back to the bell as it was"
    );
    assert!(server.rows_of(sam_id).await[0].3, "Sam's is still unread");
    // Robin's own: read, and the badge goes.
    let own = id_titled(&server, "Robins own notice").await;
    server
        .post(&mut robin, "/alerts/read", &format!("ids={own}"))
        .await;
    let after = server.get(&mut robin, "/home").await;
    assert!(!after.body.contains("unread"));
    assert!(
        !after.body.contains("href=\"/alerts\""),
        "nothing links to the old page"
    );
    let sam_home = server.get(&mut sam, "/home").await;
    assert!(sam_home.body.contains("1 unread"));
}

/// #619: Activity → Alerts has the admin's own alerts, whole, those close
/// together as one card; the old address goes there, and the bell links to
/// it.
#[tokio::test]
async fn activity_has_an_alerts_tab_with_the_whole_message() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let (sam_id, robin_id) = (server.id_of("Sam").await, server.id_of("Robin").await);
    server
        .insert(sam_id, "backup_failed", "Backupbroke", 100, false)
        .await;
    server
        .insert(sam_id, "backup_failed", "Backupbroke", 101, false)
        .await;
    server
        .insert(sam_id, "backup_failed", "Backupagain", 90_000, true)
        .await;
    server
        .insert(robin_id, "access_ends", "Robinsnotice", 100, false)
        .await;

    let sent = server.get(&mut sam, "/alerts").await;
    assert_eq!(sent.location(), "/admin/activity/alerts");
    let tab = server.get(&mut sam, "/admin/activity/alerts").await;
    assert_eq!(tab.status, StatusCode::OK);
    let cards: Vec<&str> = tab.body.split("class=\"alerts-card\"").skip(1).collect();
    assert_eq!(cards.len(), 2, "two close together, one a day later");
    let list = cards.concat();
    // Newest first, and the two on one card with both ids on its buttons.
    assert!(cards[0].contains("Backupagain</h3>"), "{list}");
    assert!(cards[1].contains("2 alerts within a minute."), "{list}");
    assert_eq!(cards[1].matches("alerts-mark is-problem").count(), 2);
    assert!(cards[1].contains("Delete all 2"), "{list}");
    let old = server
        .get(&mut sam, "/admin/activity/alerts?order=old&page=9")
        .await;
    let (first, second) = (
        old.body.find("Delete all 2").unwrap(),
        old.body.find("Backupagain</h3>").unwrap(),
    );
    assert!(first < second, "oldest first, on the only page there is");
    let new = server
        .get(&mut sam, "/admin/activity/alerts?show=new")
        .await;
    assert!(!new.body.contains("Backupagain</h3>"));
    assert!(!list.contains("Robinsnotice"));
    assert!(tab.body.contains("class=\"bell-all\""));

    // Members have the bell only.
    let refused = server.get(&mut robin, "/admin/activity/alerts").await;
    assert_ne!(refused.status, StatusCode::OK);
    let home = server.get(&mut robin, "/home?bell=all").await;
    assert!(!home.body.contains("/admin/activity/alerts"));
    assert!(bell_list(&home.body).contains("bell-ends"));
}

/// "Still going" counts from when it began, is left off an alert about an
/// earlier time, and off an app that is no longer checked.
#[tokio::test]
async fn still_going_is_only_said_of_what_is_wrong_now() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let (hour, now) = (3600, now());
    let down = |kind, name, address| event(kind, name, Some(address));
    let immich = "http://immich.test";
    for (kind, name, address, hours) in [
        // Its "answering again" was deleted.
        (EventKind::AppDown, "Immich", immich, 96),
        (EventKind::AppDown, "Immich", immich, 5),
        (EventKind::AppStillDown, "Immich", immich, 1),
        (EventKind::AppDown, "Kavita", "http://kavita.test", 20),
    ] {
        server
            .alert(down(kind, name, address), now - hours * hour)
            .await;
    }
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO monitors (address, name, up, since, seen_at) VALUES
                     ('http://immich.test', 'Immich', 0, ?1, ?2),
                     ('http://kavita.test', 'Kavita', 0, ?3, ?3)",
                [now - 5 * hour, now, now - 20 * hour],
            )
        })
        .await
        .unwrap();
    let tab = server.get(&mut sam, "/admin/activity/alerts").await;
    assert_eq!(tab.body.matches("still going, 5 h").count(), 2);
    assert_eq!(tab.body.matches("still going").count(), 2);
}

/// A host's problem and its end are worded differently: they match by what
/// they are about, kept beside the alert.
#[tokio::test]
async fn a_problem_and_its_end_are_matched_on_the_timeline() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let thing = Some("host:a1/offline/");
    let at = now() - 3600;
    server
        .alert(
            event(
                EventKind::MachineWarning,
                "attic: Not heard from (critical)",
                thing,
            ),
            at,
        )
        .await;
    server
        .alert(
            event(EventKind::AppDown, "Immich", Some("http://immich.test")),
            at + 60,
        )
        .await;
    let tab = server.get(&mut sam, "/admin/activity/alerts").await;
    assert!(tab.body.contains("attic first, then Immich"));
    assert!(
        !tab.body.contains("still going"),
        "neither is known to be wrong now"
    );
    assert!(!tab.body.contains("All back to normal."));
    server
        .alert(
            event(EventKind::MachineCleared, "attic is answering again", thing),
            at + 840,
        )
        .await;
    server
        .alert(
            event(EventKind::AppUp, "Immich", Some("http://immich.test")),
            at + 900,
        )
        .await;
    let tab = server.get(&mut sam, "/admin/activity/alerts").await;
    assert_eq!(tab.body.matches("lasted 14 min").count(), 2);
    assert!(tab.body.contains("All back to normal."));
}

#[tokio::test]
async fn delete_and_delete_all_read_act_only_on_the_persons_own() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let (sam_id, robin_id) = (server.id_of("Sam").await, server.id_of("Robin").await);
    server
        .insert(sam_id, "backup_failed", "Sams read", 100, true)
        .await;
    server
        .insert(robin_id, "access_ends", "Robins read", 100, true)
        .await;
    server
        .insert(robin_id, "access_ends", "Robins unread", 101, false)
        .await;
    let sams_id: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM notifications WHERE title = 'Sams read'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    // Someone else's id changes nothing.
    let answer = server
        .post(&mut robin, "/alerts/delete", &format!("ids={sams_id}"))
        .await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(server.rows_of(sam_id).await.len(), 1);
    // Delete all read: Robin's read one goes, the unread one and Sam's stay.
    let answer = server.post(&mut robin, "/alerts/delete-read", "").await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    let titles: Vec<String> = server
        .rows_of(robin_id)
        .await
        .into_iter()
        .map(|r| r.1)
        .collect();
    assert_eq!(titles, ["Robins unread"]);
    assert_eq!(server.rows_of(sam_id).await.len(), 1);
    // Delete one of their own.
    let own: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM notifications WHERE title = 'Robins unread'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    server
        .post(&mut robin, "/alerts/delete", &format!("ids={own}"))
        .await;
    assert!(server.rows_of(robin_id).await.is_empty());
    // A POST from another site is refused, and changes nothing.
    server
        .insert(robin_id, "access_ends", "Kept", 100, false)
        .await;
    let host = server.home_or_online();
    let refused = server
        .send(
            &mut robin,
            Method::POST,
            host,
            "/alerts/delete-read",
            &[("sec-fetch-site", "cross-site")],
            Vec::new(),
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
    assert_eq!(server.rows_of(robin_id).await.len(), 1);
}

/// A dashboard is shared, its Alerts item isn't: each person sees their own,
/// on the page and in what the page asks every 30 seconds.
#[tokio::test]
async fn an_alerts_item_shows_each_person_only_their_own() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let (sam_id, robin_id) = (server.id_of("Sam").await, server.id_of("Robin").await);
    server
        .insert(sam_id, "backup_failed", "Sams own", 100, false)
        .await;
    server
        .insert(robin_id, "access_ends", "Robins own", 100, false)
        .await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                r#"INSERT INTO dashboards (id, name, visibility, created_at)
                   VALUES (1, 'Shared', 'signed_in', 0);
                   INSERT INTO tiles (dashboard_id, kind, title, options)
                   VALUES (1, 'alerts', '', '{"show":"My alerts, as in the bell"}');"#,
            )
        })
        .await
        .unwrap();
    // The bell is on the page too, so the item is looked at by its own box.
    let item = |body: &str| -> String {
        let (_, after) = body.split_once("data-own-alerts").unwrap();
        after.split_once("bell-pick-bar").unwrap().0.to_owned()
    };
    let shown = item(&server.get(&mut sam, "/dashboard?id=1").await.body);
    assert!(shown.contains("Sams own"), "{shown}");
    assert!(!shown.contains("Robins own"), "{shown}");
    let shown = item(&server.get(&mut robin, "/dashboard?id=1").await.body);
    assert!(shown.contains("Robins own"), "{shown}");
    assert!(!shown.contains("Sams own"), "{shown}");
    assert!(!shown.contains("bell-whole"), "a short message: {shown}");
    let asked = server.get(&mut robin, "/dashboard/status?id=1").await.body;
    assert!(asked.contains("Robins own"), "{asked}");
    assert!(!asked.contains("Sams own"), "{asked}");
    // #616: the item's own lines have the whole message too.
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE notifications SET body = ?1 WHERE account_id = ?2",
                rusqlite::params!["A long message. ".repeat(6), robin_id],
            )
        })
        .await
        .unwrap();
    let shown = item(&server.get(&mut robin, "/dashboard?id=1").await.body);
    assert!(shown.contains("bell-whole"), "{shown}");
}

/// #616: a line that may not show all its message has it in a fold, for members too. A shared line
/// that hides messages keeps the fold; one message alone is left to the script to judge.
#[tokio::test]
async fn a_bell_line_has_the_whole_message_behind_a_fold() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let robin_id = server.id_of("Robin").await;
    let say = |title: &'static str, body: &'static str, at: i64| {
        server.db.call(move |db| {
            db.execute(
                "INSERT INTO notifications (account_id, kind, title, body, created_at)
                 VALUES (?1, 'access_ends', ?2, ?3, ?4)",
                rusqlite::params![robin_id, title, body, at],
            )
        })
    };
    say("Short", "Brief words.", 100).await.unwrap();
    let list = bell_list(&server.get(&mut robin, "/home").await.body);
    assert!(!list.contains("bell-whole"), "{list}");

    let long = "A message with far more to say than two narrow lines of the bell can hold, to the last word.";
    say("Long", long, 101).await.unwrap();
    let list = bell_list(&server.get(&mut robin, "/home").await.body);
    assert_eq!(list.matches("bell-whole").count(), 1, "{list}");
    assert!(list.contains("data-if-cut"), "{list}");
    assert!(list.contains(&["<p>", long, "</p>"].concat()), "{list}");

    say("Shared", "The first of two.", 102).await.unwrap();
    say("Shared", "The second of two.", 103).await.unwrap();
    let list = bell_list(&server.get(&mut robin, "/home").await.body);
    assert_eq!(list.matches("bell-whole").count(), 2, "{list}");
    assert_eq!(list.matches("data-if-cut").count(), 1, "{list}");
    assert!(list.contains("<p>The first of two.</p>"), "{list}");
    assert!(list.contains("<p>The second of two.</p>"), "{list}");

    // Long ones are cut on a shared line, and told apart although they begin
    // alike; the fold has them whole.
    let first = "Robin asked for a film that has a very long name, part one.";
    let second = "Robin asked for a film that has a very long name, part two.";
    say("Asked", first, 104).await.unwrap();
    say("Asked", second, 105).await.unwrap();
    let list = bell_list(&server.get(&mut robin, "/home").await.body);
    let cut = "Robin asked for a film that has a very l…";
    assert!(
        list.contains(&format!("bell-names\">{cut}, {cut}<")),
        "{list}"
    );
    assert!(list.contains(&["<p>", first, "</p>"].concat()), "{list}");
    assert!(list.contains(&["<p>", second, "</p>"].concat()), "{list}");

    // The same words about two pages: the line cuts them, so the fold stays.
    let same = "This message is a little longer than a name.";
    say("Same", same, 106).await.unwrap();
    say("Same", same, 107).await.unwrap();
    server
        .db
        .call(|db| {
            db.execute_batch(
                "UPDATE notifications SET link = '/home' WHERE created_at = 106;
                 UPDATE notifications SET link = '/account' WHERE created_at = 107;",
            )
        })
        .await
        .unwrap();
    let list = bell_list(&server.get(&mut robin, "/home").await.body);
    assert_eq!(
        list.matches(&["<p>", same, "</p>"].concat()).count(),
        1,
        "{list}"
    );
}

/// 2026-12-25: a line starts with what it is about and opens it; several
/// apps under one title are all named, and deleting them asks first.
#[tokio::test]
async fn the_bell_names_and_opens_what_each_alert_is_about() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO monitors (address, name, up, since, seen_at) VALUES
                     ('http://immich.test', 'Immich', 0, 1, 1),
                     ('http://immich-two.test', 'Immich', 0, 1, 1),
                     ('http://kavita.test', 'Kavita', 0, 1, 1);
                 INSERT INTO machines (id, name, made_at, allowed)
                 VALUES ('machine-0001', 'Pi', 1, 'stats');",
            )
        })
        .await
        .unwrap();
    let down = |name: &str, address: &str| event(EventKind::AppDown, name, Some(address));
    server
        .alert(down("Immich", "http://immich.test"), 100)
        .await;
    let one = bell_list(&server.get(&mut browser, "/home").await.body);
    let immich = "href=\"/admin/monitor/item?address=http%3A";
    assert!(one.contains(immich), "one alert is a link: {one}");
    assert!(
        one.contains("<span class=\"bell-about\">Immich</span>. An app"),
        "{one}"
    );
    assert!(!one.contains("bell-sure"), "one is deleted at once: {one}");

    server
        .alert(down("Kavita", "http://kavita.test"), 101)
        .await;
    // One no longer checked is named, without a link to a page that isn't there.
    server.alert(down("Gone", "http://gone.test"), 102).await;
    let several = bell_list(&server.get(&mut browser, "/home").await.body);
    assert!(several.contains("bell-names\">Gone, <a href="), "{several}");
    assert!(several.contains(">Kavita</a>, <a href="), "{several}");
    assert!(several.contains(">Immich</a>"), "{several}");
    assert_eq!(several.matches(immich).count(), 2, "{several}");
    assert!(several.contains("Delete 3 alerts?"), "{several}");
    // A second app of the same name is named too, with its own link; the
    // same app again is not.
    server
        .alert(down("Immich", "http://immich-two.test"), 102)
        .await;
    server
        .alert(down("Kavita", "http://kavita.test"), 102)
        .await;
    let twins = bell_list(&server.get(&mut browser, "/home").await.body);
    assert_eq!(twins.matches(">Immich</a>").count(), 2, "{twins}");
    assert_eq!(twins.matches(">Kavita</a>").count(), 1, "{twins}");

    server
        .alert(
            event(
                EventKind::MachineWarning,
                "Pi: disk / is 93 % full (warning)",
                Some("host:machine-0001/disk//"),
            ),
            103,
        )
        .await;
    let host = bell_list(&server.get(&mut browser, "/home").await.body);
    assert!(
        host.contains("href=\"/machines/one?id=machine-0001\""),
        "{host}"
    );
    assert!(host.contains("bell-about\">Pi: disk / is 93"), "{host}");
    assert_eq!(server.rows_of(sam).await.len(), 6);
    // The whole messages, on Activity, open the same pages.
    let tab = server.get(&mut browser, "/admin/activity/alerts").await;
    assert!(tab.body.contains(immich));
}

/// Alerts whose message says it all have no name beside it: each host's own
/// is there. Two alerts about one host are one thing, however it is worded.
#[tokio::test]
async fn the_bell_tells_every_host_that_restarted_and_one_host_once() {
    let server = Server::new().await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO machines (id, name, made_at, allowed)
                 VALUES ('machine-0001', 'Pi', 1, 'stats'), ('machine-0002', 'NAS', 1, 'stats');",
            )
        })
        .await
        .unwrap();
    let pi = "href=\"/machines/one?id=machine-0001\"";
    let nas = "href=\"/machines/one?id=machine-0002\"";
    let restarted = |said: &str, host: &str| event(EventKind::HostRestarted, said, Some(host));
    server
        .alert(
            restarted("Pi restarted at 03:12.", "host:machine-0001"),
            100,
        )
        .await;
    server
        .alert(
            restarted("NAS restarted at 03:14.", "host:machine-0002"),
            101,
        )
        .await;
    let both = bell_list(&server.get(&mut browser, "/home").await.body);
    assert!(
        both.contains(&format!(
            "bell-names\"><a {nas}>NAS restarted at 03:14.</a> <a {pi}>Pi restarted at 03:12.</a>"
        )),
        "{both}"
    );

    let cleared = |said: &str| event(EventKind::MachineCleared, said, Some("host:machine-0002"));
    server
        .alert(cleared("NAS: disk / has room again"), 102)
        .await;
    server.alert(cleared("NAS is answering again"), 103).await;
    let once = bell_list(&server.get(&mut browser, "/home").await.body);
    assert_eq!(once.matches("bell-names").count(), 1, "{once}");
    assert!(
        once.contains("bell-about\">NAS is answering again</span>"),
        "{once}"
    );
    assert_eq!(once.matches(nas).count(), 2, "{once}");
}

#[tokio::test]
async fn the_bell_is_twenty_at_a_time_with_older_and_newest() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    for i in 0..30 {
        server
            .insert(
                sam,
                "backup_failed",
                &format!("Row number {i:02}"),
                1_000 + i,
                true,
            )
            .await;
    }
    // Nothing is new, so the bell shows All even when not asked.
    let page = server.get(&mut browser, "/home").await;
    let list = bell_list(&page.body);
    assert!(list.contains("Row number 29"), "{list}");
    assert!(list.contains("Row number 10<"));
    assert!(!list.contains("Row number 09<"));
    assert!(page.body.contains(">Older<"));
    let next = server.get(&mut browser, "/home?bell=11").await;
    assert_eq!(next.status, StatusCode::OK);
    let list = bell_list(&next.body);
    assert!(list.contains("Row number 09<"), "{list}");
    assert!(list.contains("Row number 00<"));
    assert!(!list.contains("Row number 10<"));
    assert!(next.body.contains(">Newest<"));
    assert!(!next.body.contains(">Older<"));
}

#[tokio::test]
async fn older_never_skips_or_repeats_a_row_when_times_go_backwards() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    // Later inserts carry earlier times (a clock step, a slow writer).
    for i in 0..60 {
        server
            .insert(
                sam,
                "backup_failed",
                &format!("Row number {i:02} end"),
                10_000 - i,
                false,
            )
            .await;
    }
    // Every page of All, following Older to the end.
    let mut lists = Vec::new();
    let mut address = "/home?bell=all".to_string();
    loop {
        let page = server.get(&mut browser, &address).await;
        lists.push(bell_list(&page.body));
        match older_of(&page.body) {
            Some(id) if lists.len() < 10 => address = format!("/home?bell={id}"),
            _ => break,
        }
    }
    assert_eq!(lists.len(), 3, "60 in pages of 20");
    for i in 0..60 {
        let row = format!("Row number {i:02} end");
        let shown = lists.iter().filter(|list| list.contains(&row)).count();
        assert_eq!(shown, 1, "{row} on exactly one page");
    }
    assert_eq!(
        server.unread_of(sam).await,
        60,
        "the bell marks nothing read"
    );
}

#[tokio::test]
async fn new_goes_back_a_page_at_a_time_too() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    for i in 0..25 {
        server
            .insert(
                sam,
                "backup_failed",
                &format!("Unread number {i:02}"),
                1_000 + i,
                false,
            )
            .await;
    }
    // Something read, which New never shows.
    server
        .insert(sam, "backup_failed", "Already read", 999, true)
        .await;
    let first = server.get(&mut browser, "/home?bell=new").await;
    let list = bell_list(&first.body);
    assert!(list.contains("Unread number 24<"), "{list}");
    assert!(list.contains("Unread number 05<"));
    assert!(!list.contains("Unread number 04<"));
    let older = older_of(&first.body).expect("an Older link");
    assert!(older.starts_with("new-"), "Older stays in New: {older}");
    let second = server
        .get(&mut browser, &format!("/home?bell={older}"))
        .await;
    let list = bell_list(&second.body);
    assert!(list.contains("Unread number 04<"), "{list}");
    assert!(list.contains("Unread number 00<"));
    assert!(!list.contains("Unread number 05<"));
    assert!(!list.contains("Already read"));
    assert!(second.body.contains(">Newest<"));
    assert!(
        second.body.contains("?bell=new\""),
        "Newest goes back to New"
    );
    assert!(!second.body.contains(">Older<"));
}

#[tokio::test]
async fn an_empty_bell_says_so() {
    let server = Server::new().await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    let all = server.get(&mut browser, "/home?bell=all").await;
    assert!(all.body.contains("No alerts."));
    let new = server.get(&mut browser, "/home?bell=new").await;
    assert!(new.body.contains("Nothing new."));
}

#[tokio::test]
async fn each_person_keeps_their_newest_two_hundred() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    server
        .db
        .call(move |db| {
            for i in 0..201 {
                bottleship::notifications::add(
                    db,
                    sam,
                    "backup_failed",
                    &format!("n{i}"),
                    "b",
                    1_000 + i,
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let rows = server.rows_of(sam).await;
    assert_eq!(rows.len(), 200);
    assert_eq!(rows[0].1, "n1", "the oldest went");
    assert_eq!(rows[199].1, "n200");
}

#[tokio::test]
async fn a_flood_pushes_out_read_ones_before_an_unread_one() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    server
        .insert(sam, "admin_sign_in", "keep me", 500, false)
        .await;
    for i in 0..199 {
        server
            .insert(sam, "backup_failed", &format!("r{i}"), 600 + i, true)
            .await;
    }
    server
        .db
        .call(move |db| bottleship::notifications::add(db, sam, "intrusion", "new", "b", 2_000))
        .await
        .unwrap();
    let rows = server.rows_of(sam).await;
    assert_eq!(rows.len(), 200);
    assert_eq!(rows[0].1, "keep me", "the unread one stays");
    assert_eq!(rows[1].1, "r1", "the oldest read one went");
}

#[tokio::test]
async fn tidying_removes_old_read_ones_and_keeps_unread() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let now = 200 * DAY;
    server
        .insert(sam, "backup_failed", "old read", now - 91 * DAY, true)
        .await;
    server
        .insert(sam, "backup_failed", "old unread", now - 91 * DAY, false)
        .await;
    server
        .insert(sam, "backup_failed", "new read", now - 10 * DAY, true)
        .await;
    server
        .db
        .call(move |db| bottleship::notifications::tidy(db, now))
        .await
        .unwrap();
    let titles: Vec<String> = server.rows_of(sam).await.into_iter().map(|r| r.1).collect();
    assert_eq!(titles, ["old unread", "new read"]);
}

#[tokio::test]
async fn the_table_cascades_and_caps_its_text() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    server.member(&mut sam, "Robin").await;
    let robin = server.id_of("Robin").await;
    let long = "é".repeat(5_000);
    server
        .db
        .call(move |db| {
            bottleship::notifications::add(db, robin, &"k".repeat(60), &long, &long, 1)?;
            // The table itself refuses what is over the caps.
            assert!(
                db.execute(
                    "INSERT INTO notifications (account_id, kind, title, body, created_at)
                     VALUES (?1, 'k', ?2, 'b', 1)",
                    rusqlite::params![robin, "x".repeat(201)],
                )
                .is_err()
            );
            assert!(
                db.execute(
                    "INSERT INTO notifications (account_id, kind, title, body, created_at)
                     VALUES (?1, ?2, 't', 'b', 1)",
                    rusqlite::params![robin, "k".repeat(41)],
                )
                .is_err()
            );
            Ok(())
        })
        .await
        .unwrap();
    let rows = server.rows_of(robin).await;
    assert_eq!(rows[0].0.len(), 40);
    assert_eq!(rows[0].1.chars().count(), 200);
    assert_eq!(rows[0].2.chars().count(), 2_000);
    server
        .db
        .call(move |db| {
            db.execute("PRAGMA foreign_keys = ON", [])?;
            db.execute("DELETE FROM accounts WHERE id = ?1", [robin])
        })
        .await
        .unwrap();
    assert!(server.rows_of(robin).await.is_empty());
}

/// Report to Admin and Report to Dev (#468): a member sends a report, the
/// admins hear of it in their Alerts, an admin replies and closes it, and
/// the member sees both in their own Alerts and on their account page.
#[tokio::test]
async fn a_report_reaches_the_admins_and_their_reply_reaches_the_reporter() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let mut casey = server.member(&mut sam, "Casey").await;
    let (sam_id, robin_id, casey_id) = (
        server.id_of("Sam").await,
        server.id_of("Robin").await,
        server.id_of("Casey").await,
    );

    // The form says what goes with it before sending, and Report to Dev
    // carries only the version.
    let form = server
        .get(&mut robin, "/report?page=%2Fapps%3Fsecretword%3Dsesame")
        .await;
    assert_eq!(form.status, StatusCode::OK, "{}", form.body);
    assert!(form.body.contains("<code>/apps</code>"), "{}", form.body);
    assert!(
        form.body.contains("name=\"page\" value=\"/apps\""),
        "the query is never kept: {}",
        form.body
    );
    assert!(form.body.contains(bottleship::VERSION));
    let dev = bottleship::reports::dev_link();
    assert!(
        form.body.contains(&dev.replace('&', "&amp;")),
        "{}",
        form.body
    );
    assert!(!dev.to_lowercase().contains("robin"));
    // Signed out: no form.
    let signed_out = server.get(&mut Browser::default(), "/report").await;
    assert_eq!(signed_out.status, StatusCode::UNAUTHORIZED);

    let sent = server
        .post(
            &mut robin,
            "/report",
            "kind=problem&title=Plex+won%27t+play&body=%3Cb%3Eloud%3C%2Fb%3E&page=%2Fapps",
        )
        .await;
    assert_eq!(sent.location(), "/report?notice=sent", "{}", sent.body);

    // The admins hear of it in their Alerts; members don't.
    server.events.deliver().await.unwrap();
    for _ in 0..100 {
        if server
            .rows_of(sam_id)
            .await
            .iter()
            .any(|r| r.0 == "report_new")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let told: Vec<_> = server
        .rows_of(sam_id)
        .await
        .into_iter()
        .filter(|r| r.0 == "report_new")
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].2.contains("Plex won't play (Robin)"),
        "{}",
        told[0].2
    );
    assert!(
        server
            .rows_of(casey_id)
            .await
            .iter()
            .all(|r| r.0 != "report_new")
    );

    // Admins see every report, its words as text; members can't open the list.
    let list = server.get(&mut sam, "/admin/reports").await;
    assert_eq!(list.status, StatusCode::OK);
    assert!(
        list.body.contains("&lt;b&gt;loud&lt;/b&gt;"),
        "{}",
        list.body
    );
    assert!(!list.body.contains("<b>loud</b>"));
    assert_ne!(
        server.get(&mut robin, "/admin/reports").await.status,
        StatusCode::OK
    );
    let id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM reports", [], |row| row.get(0)))
        .await
        .unwrap();

    // A reply and Done reach Robin's Alerts and account page, not Casey's.
    let replied = server
        .post(
            &mut sam,
            "/admin/reports/reply",
            &format!("id={id}&reply=Restarted+it"),
        )
        .await;
    assert_eq!(replied.location(), "/admin/reports?notice=replied");
    let done = server
        .post(
            &mut sam,
            "/admin/reports/status",
            &format!("id={id}&status=done"),
        )
        .await;
    assert_eq!(done.location(), "/admin/reports?notice=changed");
    let alerts = server.get(&mut robin, "/home?bell=all").await;
    assert!(
        alerts.body.contains("Reply to your report: Plex won"),
        "{}",
        alerts.body
    );
    assert!(alerts.body.contains("Restarted it"));
    assert!(alerts.body.contains("Your report is done: Plex won"));
    let account = server.get(&mut robin, "/account").await;
    assert!(account.body.contains("Restarted it"), "{}", account.body);
    let theirs = server.get(&mut casey, "/account").await;
    assert!(!theirs.body.contains("Plex won"), "{}", theirs.body);

    // At most five an hour.
    for n in 0..4 {
        let more = server
            .post(
                &mut robin,
                "/report",
                &format!("kind=request&title=Ask+{n}"),
            )
            .await;
        assert_eq!(more.location(), "/report?notice=sent");
    }
    let refused = server
        .post(&mut robin, "/report", "kind=request&title=One+too+many")
        .await;
    assert!(
        refused.body.contains("5 reports this hour"),
        "{}",
        refused.body
    );

    // Report to Dev can be hidden; Report to Admin stays.
    let hidden = server
        .post(&mut sam, "/admin/reports/dev", "shown=admins")
        .await;
    assert_eq!(hidden.location(), "/admin/reports?notice=dev");
    let form = server.get(&mut robin, "/report").await;
    assert!(!form.body.contains("id=\"to-dev\""));
    assert!(form.body.contains("id=\"to-admin\""));
    assert!(
        server
            .get(&mut sam, "/report")
            .await
            .body
            .contains("id=\"to-dev\"")
    );

    // Deleting Robin's account deletes Robin's reports.
    server
        .db
        .call(move |db| db.execute("DELETE FROM accounts WHERE id = ?1", [robin_id]))
        .await
        .unwrap();
    let left: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM reports", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// #518 (parts 1 and 2): a member follows their own report on its own page,
/// answers back, and never sees the team's notes or anyone else's report.
#[tokio::test]
async fn a_member_follows_and_answers_their_report_and_never_sees_team_notes() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let mut casey = server.member(&mut sam, "Casey").await;
    server
        .post(
            &mut robin,
            "/report",
            "kind=question&title=Can+I+use+Plex&body=on+my+TV&page=%2Fapps",
        )
        .await;
    let id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM reports", [], |row| row.get(0)))
        .await
        .unwrap();
    // The form says Report a problem and offers all three kinds.
    let form = server.get(&mut robin, "/report").await;
    for text in [
        "Report a problem",
        "A question",
        "My reports",
        "Can I use Plex",
    ] {
        assert!(form.body.contains(text), "{text}: {}", form.body);
    }
    assert!(form.body.contains(&format!("/reports/one?id={id}")));

    // Sam asks for an answer and leaves a note.
    server
        .post(
            &mut sam,
            "/admin/reports/reply",
            &format!("id={id}&reply=Which+TV%3F&needs_answer=1"),
        )
        .await;
    server
        .post(
            &mut sam,
            "/admin/reports/note",
            &format!("id={id}&note=probably+the+old+Roku"),
        )
        .await;
    server
        .post(
            &mut sam,
            "/admin/reports/urgent",
            &format!("id={id}&urgent=1"),
        )
        .await;
    let sam_id = server.id_of("Sam").await;
    let assigned = server
        .post(
            &mut sam,
            "/admin/reports/assign",
            &format!("id={id}&to={sam_id}"),
        )
        .await;
    assert!(assigned.status.is_redirection());
    // A member can't be handed a report.
    let robin_id = server.id_of("Robin").await;
    server
        .post(
            &mut sam,
            "/admin/reports/assign",
            &format!("id={id}&to={robin_id}"),
        )
        .await;
    let admin_view = server.get(&mut sam, "/admin/reports").await;
    for text in [
        "probably the old Roku",
        "Needs an answer",
        "Urgent",
        "Team note",
    ] {
        assert!(
            admin_view.body.contains(text),
            "{text}: {}",
            admin_view.body
        );
    }

    let mine = server
        .get(&mut robin, &format!("/reports/one?id={id}"))
        .await;
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.body);
    assert!(mine.body.contains("Which TV?"));
    assert!(mine.body.contains("Needs an answer"));
    assert!(
        !mine.body.contains("Roku"),
        "a team note reached the member: {}",
        mine.body
    );
    assert!(!mine.body.contains("Urgent"));
    // Casey gets the same 404 as for a number that doesn't exist.
    let other = server
        .get(&mut casey, &format!("/reports/one?id={id}"))
        .await;
    let none = server.get(&mut casey, "/reports/one?id=999").await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    assert_eq!(none.status, StatusCode::NOT_FOUND);
    let blocked = server
        .post(&mut casey, "/reports/reply", &format!("id={id}&answer=hi"))
        .await;
    assert_eq!(blocked.status, StatusCode::NOT_FOUND);

    // Robin answers: Sam sees it, the report is open again.
    let answered = server
        .post(
            &mut robin,
            "/reports/reply",
            &format!("id={id}&answer=The+Samsung"),
        )
        .await;
    assert_eq!(
        answered.location(),
        format!("/reports/one?id={id}&notice=sent")
    );
    let after = server.get(&mut sam, "/admin/reports").await;
    assert!(after.body.contains("The Samsung"), "{}", after.body);
    let status: String = server
        .db
        .read(move |db| {
            db.query_row("SELECT status FROM reports WHERE id = ?1", [id], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(status, "open");
    // The alert about Sam's reply links to the report.
    let link: String = server
        .db
        .read(move |db| {
            db.query_row(
                "SELECT link FROM notifications WHERE account_id = ?1 AND kind = 'report'",
                [robin_id],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(link, format!("/reports/one?id={id}"));
    // Empty answers are refused kindly.
    let empty = server
        .post(&mut robin, "/reports/reply", &format!("id={id}&answer=+"))
        .await;
    assert!(empty.location().ends_with("notice=empty"));
}

#[tokio::test]
async fn reports_go_by_email_with_a_link_and_only_when_asked() {
    use bottleship::mail::{MailSettings, Security};
    let server = Server::new().await;
    let sam_id = server.id_of("Sam").await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let robin_id = server.id_of("Robin").await;
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE accounts SET email = 'sam@example.com', email_key = 'sam@example.com', email_confirmed = 1 WHERE id = ?1",
                [sam_id],
            )?;
            db.execute(
                "UPDATE accounts SET email = 'robin@example.com', email_key = 'robin@example.com', email_confirmed = 1 WHERE id = ?1",
                [robin_id],
            )
        })
        .await
        .unwrap();
    // No mail service yet: the report still saves, and waits.
    let sent = server
        .post(
            &mut robin,
            "/report",
            "kind=problem&title=Plex+won%27t+play&body=It+spins&page=%2Fapps",
        )
        .await;
    assert_eq!(sent.location(), "/report?notice=sent");
    assert_eq!(
        bottleship::web::pages::reports::send_waiting(&server.state)
            .await
            .unwrap(),
        0
    );
    server
        .mail
        .save(
            MailSettings {
                preset: "fastmail".into(),
                host: "smtp.fastmail.com".into(),
                port: 465,
                security: Security::Tls,
                username: "sam@example.com".into(),
                from_address: "bottleship@example.com".into(),
                from_name: "Bottleship".into(),
                link_address: "bottleship.lan:8585".into(),
                trusted_certificate: None,
                last_problem: None,
                last_sent_at: None,
            },
            Some("secret".into()),
        )
        .await
        .unwrap();
    // The failed round moved it a minute on; a minute later it goes.
    server
        .db
        .call(|db| db.execute("UPDATE report_outbox SET next_at = 0", []))
        .await
        .unwrap();
    assert_eq!(
        bottleship::web::pages::reports::send_waiting(&server.state)
            .await
            .unwrap(),
        1
    );
    let mails = server.mailbox.sent();
    assert_eq!(mails.len(), 1, "{mails:?}");
    let text = format!("{:?}", mails[0]);
    assert!(
        text.contains("sam@example.com") && text.contains("Plex won't play"),
        "{text}"
    );
    assert!(
        text.contains("http://bottleship.lan:8585/admin/reports"),
        "{text}"
    );
    // Robin gets nothing until they tick it; then an answer reaches them.
    let page = server.get(&mut robin, "/report").await;
    assert!(page.body.contains("name=\"email_mine\""), "{}", page.body);
    server
        .post(
            &mut robin,
            "/report/email",
            "shown=email_mine&email_mine=on",
        )
        .await;
    server
        .post(&mut sam, "/admin/reports/reply", "id=1&reply=Which+show%3F")
        .await;
    assert_eq!(
        bottleship::web::pages::reports::send_waiting(&server.state)
            .await
            .unwrap(),
        1
    );
    let mails = server.mailbox.sent();
    let last = format!("{:?}", mails[mails.len() - 1]);
    assert!(
        last.contains("robin@example.com") && last.contains("Which show?"),
        "{last}"
    );
    assert!(last.contains("/reports/one?id=1"), "{last}");
    // The admin can switch admin email off; a member can't use that form.
    server
        .post(
            &mut sam,
            "/admin/reports/email",
            "shown=email_admins&shown=email_members&email_members=on",
        )
        .await;
    server
        .post(
            &mut robin,
            "/report",
            "kind=problem&title=Second&body=x&page=%2Fapps",
        )
        .await;
    assert_eq!(
        bottleship::web::pages::reports::send_waiting(&server.state)
            .await
            .unwrap(),
        0
    );
    let refused = server
        .post(
            &mut robin,
            "/admin/reports/email",
            "shown=email_admins&email_admins=on",
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
}

/// A form with one small file, as a browser sends it.
async fn send_picture(
    server: &Server,
    browser: &mut Browser,
    path: &str,
    report: i64,
    file: &[u8],
) -> Answer {
    const EDGE: &str = "----picture-test";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"id\"\r\n\r\n{report}\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(
        format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"picture\"; filename=\"shot.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{EDGE}--\r\n").as_bytes());
    let kind = format!("multipart/form-data; boundary={EDGE}");
    let host = server.home_or_online();
    server
        .send(
            browser,
            Method::POST,
            host,
            path,
            &[
                ("sec-fetch-site", "same-origin"),
                ("content-type", kind.as_str()),
            ],
            body,
        )
        .await
}

#[tokio::test]
async fn a_picture_on_a_report_is_seen_by_the_sender_and_admins_only() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let mut kit = server.member(&mut sam, "Kit").await;
    server
        .post(
            &mut robin,
            "/report",
            "kind=problem&title=Looks+odd&body=See+the+picture&page=%2F",
        )
        .await;
    let report: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM reports", [], |r| r.get(0)))
        .await
        .unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::new(4, 4))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    // The sender adds one; the page shows it.
    let added = send_picture(&server, &mut robin, "/report/image", report, &png).await;
    assert_eq!(
        added.location(),
        format!("/reports/one?id={report}&notice=pic_added")
    );
    let page = server
        .get(&mut robin, &format!("/reports/one?id={report}"))
        .await;
    assert!(page.body.contains("report-picture"), "{}", page.body);
    let picture_id: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM report_images", [], |r| r.get(0)))
        .await
        .unwrap();
    let mine = server
        .get(&mut robin, &format!("/report/image?id={picture_id}"))
        .await;
    assert_eq!(mine.status, StatusCode::OK);
    assert_eq!(mine.header("content-type"), "image/png");
    assert_eq!(mine.header("x-content-type-options"), "nosniff");
    // A renamed web page is refused.
    let bad = send_picture(
        &server,
        &mut robin,
        "/report/image",
        report,
        b"<html>hi</html>",
    )
    .await;
    assert!(
        bad.location().ends_with("notice=pic_bad"),
        "{}",
        bad.location()
    );
    // Another member can neither see it nor add to the report: the same 404 as a missing one.
    let stranger = server
        .get(&mut kit, &format!("/report/image?id={picture_id}"))
        .await;
    assert_eq!(stranger.status, StatusCode::NOT_FOUND);
    let meddle = send_picture(&server, &mut kit, "/report/image", report, &png).await;
    assert_eq!(meddle.status, StatusCode::NOT_FOUND);
    // An admin sees it, in the inbox and by itself.
    let inbox = server.get(&mut sam, "/admin/reports").await;
    assert!(
        inbox.body.contains("/admin/reports/image?id="),
        "{}",
        inbox.body
    );
    let admin = server
        .get(&mut sam, &format!("/admin/reports/image?id={picture_id}"))
        .await;
    assert_eq!(admin.status, StatusCode::OK);
    // A member can't use the admin address.
    let refused = server
        .get(&mut robin, &format!("/admin/reports/image?id={picture_id}"))
        .await;
    assert_ne!(refused.status, StatusCode::OK);
}

#[tokio::test]
async fn too_many_pictures_at_once_are_refused_kindly_and_nothing_is_kept() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    server
        .post(
            &mut robin,
            "/report",
            "kind=problem&title=Looks+odd&body=See+the+picture&page=%2F",
        )
        .await;
    let report: i64 = server
        .db
        .read(|db| db.query_row("SELECT id FROM reports", [], |r| r.get(0)))
        .await
        .unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::new(4, 4))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let gate = server.state.pictures.clone();
    let mut held = Vec::new();
    while let Some(permit) = gate.try_hold() {
        held.push(permit);
    }
    assert!(!held.is_empty());
    let busy = send_picture(&server, &mut robin, "/report/image", report, &png).await;
    assert_eq!(
        busy.location(),
        format!("/reports/one?id={report}&notice=pic_busy")
    );
    let page = server
        .get(
            &mut robin,
            &format!("/reports/one?id={report}&notice=pic_busy"),
        )
        .await;
    assert!(
        page.body
            .contains("Too many pictures are being processed right now. Try again in a moment."),
        "{}",
        page.body
    );
    let stored: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM report_images", [], |r| r.get(0)))
        .await
        .unwrap();
    assert_eq!(stored, 0);
    drop(held);
    let added = send_picture(&server, &mut robin, "/report/image", report, &png).await;
    assert_eq!(
        added.location(),
        format!("/reports/one?id={report}&notice=pic_added")
    );
}

#[tokio::test]
async fn the_reports_inbox_lists_searches_asks_before_deleting_and_keeps_to_admins() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let sam_id = server.id_of("Sam").await;
    let mut robin = server.member(&mut sam, "Robin").await;
    for title in ["Plex+stutters", "100%25+full", "Login+broken"] {
        server
            .post(
                &mut robin,
                "/report",
                &format!("kind=problem&title={title}&body=text&page=%2F"),
            )
            .await;
    }
    let ids: Vec<i64> = server
        .db
        .read(|db| {
            db.prepare("SELECT id FROM reports ORDER BY id")?
                .query_map([], |r| r.get(0))?
                .collect()
        })
        .await
        .unwrap();
    // Assign the Login one to Sam, finish the Plex one.
    server
        .post(
            &mut sam,
            "/admin/reports/assign",
            &format!("id={}&to={sam_id}", ids[2]),
        )
        .await;
    server
        .post(
            &mut sam,
            "/admin/reports/status",
            &format!("id={}&status=done", ids[0]),
        )
        .await;
    let open = server.get(&mut sam, "/admin/reports").await;
    assert!(
        open.body.contains("100% full") && open.body.contains("Login broken"),
        "{}",
        open.body
    );
    assert!(!open.body.contains("Plex stutters"), "{}", open.body);
    let done = server.get(&mut sam, "/admin/reports?show=done").await;
    assert!(done.body.contains("Plex stutters") && !done.body.contains("Login broken"));
    let mine = server.get(&mut sam, "/admin/reports?show=mine").await;
    assert!(mine.body.contains("Login broken") && !mine.body.contains("100% full"));
    // The menu says how many are assigned to this admin.
    assert!(open.body.contains("1 assigned to you"), "{}", open.body);
    // Search by text, with a percent sign as plain text, and by number.
    let found = server.get(&mut sam, "/admin/reports?show=all&q=%25").await;
    assert!(
        found.body.contains("100% full") && !found.body.contains("Login broken"),
        "{}",
        found.body
    );
    let found = server
        .get(
            &mut sam,
            &format!("/admin/reports?show=all&q=%23{}", ids[2]),
        )
        .await;
    assert!(found.body.contains("Login broken") && !found.body.contains("100% full"));
    let none = server.get(&mut sam, "/admin/reports?show=all&q=zzzz").await;
    assert!(none.body.contains("No reports match"), "{}", none.body);
    // Delete asks first: the button leads to a page, and nothing is gone until it is confirmed.
    assert!(
        open.body
            .contains(&format!("/admin/reports/delete-ask?id={}", ids[1]))
    );
    let ask = server
        .get(
            &mut sam,
            &format!("/admin/reports/delete-ask?id={}", ids[1]),
        )
        .await;
    assert!(
        ask.body.contains("Delete this report?") && ask.body.contains("100% full"),
        "{}",
        ask.body
    );
    let kept: i64 = server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM reports", [], |r| r.get(0)))
        .await
        .unwrap();
    assert_eq!(kept, 3);
    // How long finished reports are kept: saved, and refused to a member.
    // It deletes for good, so an admin without the second step is refused
    // (the kept-time test with two-factor is in tests/sites.rs).
    let saved = server
        .post(&mut sam, "/admin/reports/keep", "keep=90")
        .await;
    assert_ne!(saved.status, StatusCode::SEE_OTHER);
    let page = server.get(&mut sam, "/admin/reports").await;
    assert!(
        page.body.contains("Delete finished reports after"),
        "{}",
        page.body
    );
    // A member is refused every admin route.
    for path in [
        "/admin/reports",
        "/admin/reports?show=all&q=x",
        &format!("/admin/reports/delete-ask?id={}", ids[0]),
    ] {
        assert_ne!(
            server.get(&mut robin, path).await.status,
            StatusCode::OK,
            "{path}"
        );
    }
    let refused = server
        .post(&mut robin, "/admin/reports/keep", "keep=365")
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
}

/// #587: the sound is each person's own, off until they turn it on, and the
/// address an open page watches tells them only about their own alerts.
#[tokio::test]
async fn the_sound_is_off_until_chosen_and_the_watch_is_the_persons_own() {
    let server = Server::new().await;
    let mut sam = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut sam, "Robin").await;
    let sam_id = server.id_of("Sam").await;
    server
        .insert(sam_id, "backup_failed", "Sams own alert", 1_000, false)
        .await;
    let ticked = "name=\"sound\" value=\"1\" checked";
    assert!(!server.get(&mut sam, "/home").await.body.contains(ticked));
    server.post(&mut sam, "/account/view", "sound=1").await;
    assert!(server.get(&mut sam, "/home").await.body.contains(ticked));
    assert!(!server.get(&mut robin, "/home").await.body.contains(ticked));
    server.post(&mut sam, "/account/view", "sound=0").await;
    assert!(!server.get(&mut sam, "/home").await.body.contains(ticked));

    let newest = id_titled(&server, "Sams own alert").await;
    let latest = |body: &str| -> i64 {
        let answer: serde_json::Value = serde_json::from_str(body).unwrap();
        assert!(answer["at"].is_i64(), "{body}");
        answer["latest"].as_i64().unwrap()
    };
    let sams = server.get(&mut sam, "/alerts/latest.json").await;
    assert_eq!(latest(&sams.body), newest);
    let robins = server.get(&mut robin, "/alerts/latest.json").await;
    assert_ne!(latest(&robins.body), newest);
    let nobody = server
        .get(&mut Browser::default(), "/alerts/latest.json")
        .await;
    assert_ne!(nobody.status, StatusCode::OK);
}
