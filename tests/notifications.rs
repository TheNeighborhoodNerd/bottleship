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
            events: events.clone(),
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
    let page = server.get(&mut browser, "/alerts").await;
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

#[tokio::test]
async fn the_page_shows_only_the_persons_own_and_opening_it_marks_them_read() {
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

    let signed_out = server.get(&mut Browser::default(), "/alerts").await;
    assert_eq!(signed_out.status, StatusCode::UNAUTHORIZED);
    // The old address sends bookmarks on, for good (#467).
    let old = server.get(&mut robin, "/notifications?x=1").await;
    assert_eq!(old.status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(old.location(), "/alerts?x=1");

    let before = server.get(&mut robin, "/home").await;
    assert!(before.body.contains("1 unread"), "badge before");
    let page = server.get(&mut robin, "/alerts").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Robins own notice"));
    assert!(!page.body.contains("Sams private alert"));
    assert!(!page.body.contains("Old admin detail"));
    assert!(page.body.contains("Unread"), "unread is said in words");
    assert!(
        !page.body.contains("1 unread"),
        "this page's badge is already down"
    );
    let after = server.get(&mut robin, "/home").await;
    assert!(!after.body.contains("unread"));
    assert!(after.body.contains("/alerts"));
    // Sam's is still unread.
    assert!(server.rows_of(sam_id).await[0].3);
    let sam_home = server.get(&mut sam, "/home").await;
    assert!(sam_home.body.contains("1 unread"));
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
        .post(&mut robin, "/alerts/delete", &format!("id={sams_id}"))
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
        .post(&mut robin, "/alerts/delete", &format!("id={own}"))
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

#[tokio::test]
async fn the_page_is_fifty_at_a_time_with_older() {
    let server = Server::new().await;
    let sam = server.id_of("Sam").await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    for i in 0..60 {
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
    let page = server.get(&mut browser, "/alerts").await;
    assert!(page.body.contains("Row number 59"));
    assert!(!page.body.contains("Row number 09<"));
    assert!(page.body.contains("Older"));
    let next = server.get(&mut browser, "/alerts?before=11").await;
    assert_eq!(next.status, StatusCode::OK);
    assert!(!page.body.contains("Nothing yet"));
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
    let first = server.get(&mut browser, "/alerts").await;
    let before = first
        .body
        .split("?before=")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("an Older link")
        .to_string();
    let second = server
        .get(&mut browser, &format!("/alerts?before={before}"))
        .await;
    for i in 0..60 {
        let row = format!("Row number {i:02} end");
        let shown =
            usize::from(first.body.contains(&row)) + usize::from(second.body.contains(&row));
        assert_eq!(shown, 1, "{row} on exactly one page");
    }
    assert_eq!(
        server.unread_of(sam).await,
        0,
        "every row was shown, so read"
    );
}

#[tokio::test]
async fn empty_says_nothing_yet() {
    let server = Server::new().await;
    let mut browser = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut browser, "/alerts").await;
    assert!(page.body.contains("Nothing yet"));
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
    let alerts = server.get(&mut robin, "/alerts").await;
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
