//! "What's new" after an update (#491), from a browser's side: who sees the
//! window, Got it, the two switches, and where it never shows.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, LoginOutcome, SecretKey};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tower::ServiceExt;

const BOTTLESHIP: &str = "bottleship.lan:8585";
const PASSWORD: &str = "correct horse battery";
const ADDRESS: &str = "192.168.1.20:50000";
const WINDOW: &str = "id=\"whats-new\"";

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
    _folder: TempDir,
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
            _folder: folder,
        }
    }

    /// Bottleship online at example.com, so requests arrive through Caddy
    /// and each site answers at its own domain.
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
        let peer: SocketAddr = ADDRESS.parse().unwrap();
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
        let host = BOTTLESHIP;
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
                &format!(
                    "username={username}&password={}",
                    password.replace(' ', "+")
                ),
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
        browser
    }

    /// Sam (the Admin), signed in.
    async fn sam(&self) -> Browser {
        self.signed_in("Sam", PASSWORD).await
    }

    /// A member, Robin, made by Sam, signed in with a chosen password.
    async fn robin(&self) -> Browser {
        let from = "192.168.1.20".parse().unwrap();
        let at = now();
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
                "Robin",
                "a starting password",
                bottleship::auth::Role::Member,
                at,
            )
            .await
            .unwrap();
        let mut robin = self.signed_in("Robin", "a starting password").await;
        let chosen = self
            .post(
                &mut robin,
                "/account/password",
                &format!(
                    "current_password=a+starting+password&new_password={0}&new_password_again={0}",
                    PASSWORD.replace(' ', "+")
                ),
            )
            .await;
        assert_eq!(chosen.status, StatusCode::SEE_OTHER, "{}", chosen.body);
        robin
    }

    /// Sets what `username` last saw, as an update from an older version
    /// leaves it.
    async fn set_seen(&self, username: &'static str, seen: Option<&'static str>) {
        self.db
            .call(move |db| {
                db.execute(
                    "UPDATE accounts SET whats_new_seen = ?2 WHERE username = ?1",
                    (username, seen),
                )
            })
            .await
            .unwrap();
    }

    async fn seen(&self, username: &'static str) -> Option<String> {
        self.db
            .call(move |db| {
                db.query_row(
                    "SELECT whats_new_seen FROM accounts WHERE username = ?1",
                    [username],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap()
    }
}

fn running() -> String {
    bottleship::whats_new::plain_version(bottleship::VERSION)
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn an_upgraded_member_gets_the_window_once() {
    let server = Server::new().await;
    let mut robin = server.robin().await;
    server.set_seen("Robin", Some("0.0.0")).await;
    let home = server.get(&mut robin, "/").await;
    assert!(home.body.contains(WINDOW), "{}", home.body);
    assert!(
        home.body
            .contains(&format!("What&#39;s new in version {}", running()))
            || home
                .body
                .contains(&format!("What's new in version {}", running()))
    );
    // Members never see the admins' part.
    assert!(!home.body.contains("For admins"));
    let got_it = server
        .post(&mut robin, "/account/whats-new/seen", "back=%2Fsites")
        .await;
    assert_eq!(got_it.status, StatusCode::SEE_OTHER, "{}", got_it.body);
    assert_eq!(got_it.location(), "/sites");
    assert_eq!(server.seen("Robin").await, Some(running()));
    let again = server.get(&mut robin, "/").await;
    assert!(!again.body.contains(WINDOW));
    // Got it twice is fine.
    let twice = server
        .post(&mut robin, "/account/whats-new/seen", "back=%2F")
        .await;
    assert_eq!(twice.status, StatusCode::SEE_OTHER);
    assert_eq!(server.seen("Robin").await, Some(running()));
}

#[tokio::test]
async fn an_admin_sees_the_admins_part() {
    let server = Server::new().await;
    let mut sam = server.sam().await;
    server.set_seen("Sam", Some("0.0.0")).await;
    let home = server.get(&mut sam, "/").await;
    assert!(home.body.contains(WINDOW), "{}", home.body);
    assert!(home.body.contains("For admins"), "{}", home.body);
}

#[tokio::test]
async fn a_new_account_starts_as_having_seen_this_version() {
    let server = Server::new().await;
    let mut sam = server.sam().await;
    assert_eq!(server.seen("Sam").await, None);
    // Made on this version: nothing to catch up on, so no window, and the
    // first page marks the running version as seen.
    let home = server.get(&mut sam, "/").await;
    assert!(!home.body.contains(WINDOW), "{}", home.body);
    assert_eq!(server.seen("Sam").await, Some(running()));
    assert!(!server.get(&mut sam, "/").await.body.contains(WINDOW));
    // A later version's notes still reach this account.
    server.set_seen("Sam", Some("0.0.0")).await;
    assert!(server.get(&mut sam, "/").await.body.contains(WINDOW));
}

#[tokio::test]
async fn never_on_the_whats_new_page_or_signed_out() {
    let server = Server::new().await;
    let mut sam = server.sam().await;
    let page = server.get(&mut sam, "/whats-new").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains(WINDOW));
    assert!(
        page.body.contains(&format!("Version {}", running())),
        "{}",
        page.body
    );
    assert!(page.body.contains("For admins"));
    let mut stranger = Browser::default();
    assert!(
        !server
            .get(&mut stranger, "/login")
            .await
            .body
            .contains(WINDOW)
    );
    assert!(!server.get(&mut stranger, "/").await.body.contains(WINDOW));
}

#[tokio::test]
async fn the_menu_leads_to_whats_new() {
    let server = Server::new().await;
    let mut robin = server.robin().await;
    let home = server.get(&mut robin, "/").await;
    assert!(home.body.contains("href=\"/whats-new\""), "{}", home.body);
    let page = server.get(&mut robin, "/whats-new").await;
    assert!(!page.body.contains("For admins"), "{}", page.body);
}

#[tokio::test]
async fn got_it_from_another_site_is_refused() {
    let server = Server::new().await;
    let mut robin = server.robin().await;
    server.set_seen("Robin", Some("0.0.0")).await;
    let refused = server
        .send(
            &mut robin,
            Method::POST,
            BOTTLESHIP,
            "/account/whats-new/seen",
            &[("sec-fetch-site", "cross-site")],
            b"back=%2F".to_vec(),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(server.seen("Robin").await.as_deref(), Some("0.0.0"));
}

#[tokio::test]
async fn got_it_only_goes_back_to_this_site() {
    let server = Server::new().await;
    let mut robin = server.robin().await;
    for back in [
        "%2F%2Fevil.example",
        "https%3A%2F%2Fevil.example",
        "%2F%5Cevil.example",
    ] {
        let answer = server
            .post(
                &mut robin,
                "/account/whats-new/seen",
                &format!("back={back}"),
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER);
        assert_eq!(answer.location(), "/", "{back}");
    }
}

#[tokio::test]
async fn got_it_never_moves_seen_back() {
    let server = Server::new().await;
    let mut robin = server.robin().await;
    server.set_seen("Robin", Some("99.0.0")).await;
    assert!(!server.get(&mut robin, "/").await.body.contains(WINDOW));
    server
        .post(&mut robin, "/account/whats-new/seen", "back=%2F")
        .await;
    assert_eq!(server.seen("Robin").await.as_deref(), Some("99.0.0"));
}

#[tokio::test]
async fn the_sites_switch_hides_it_for_everyone() {
    let server = Server::new().await;
    let mut sam = server.sam().await;
    let mut robin = server.robin().await;
    server.set_seen("Robin", Some("0.0.0")).await;
    let settings = server.get(&mut sam, "/admin/settings").await;
    assert!(
        settings
            .body
            .contains("Show what&#39;s new after an update")
            || settings.body.contains("Show what's new after an update"),
        "{}",
        settings.body
    );
    let off = server.post(&mut sam, "/admin/settings/whats-new", "").await;
    assert_eq!(off.status, StatusCode::SEE_OTHER, "{}", off.body);
    assert!(!server.get(&mut robin, "/").await.body.contains(WINDOW));
    // A member can't switch it back on.
    let refused = server
        .post(&mut robin, "/admin/settings/whats-new", "whats_new=on")
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
    assert!(!server.get(&mut robin, "/").await.body.contains(WINDOW));
    server
        .post(&mut sam, "/admin/settings/whats-new", "whats_new=on")
        .await;
    assert!(server.get(&mut robin, "/").await.body.contains(WINDOW));
}

#[tokio::test]
async fn each_person_can_switch_it_off() {
    let server = Server::new().await;
    let mut robin = server.robin().await;
    server.set_seen("Robin", Some("0.0.0")).await;
    let account = server.get(&mut robin, "/account").await;
    assert!(
        account.body.contains("whats_new_wanted"),
        "{}",
        account.body
    );
    let off = server
        .post(&mut robin, "/account/whats-new", "back=%2Faccount")
        .await;
    assert_eq!(off.status, StatusCode::SEE_OTHER, "{}", off.body);
    assert!(
        off.location()
            .starts_with("/account?notice=whats_new_saved")
    );
    assert!(!server.get(&mut robin, "/").await.body.contains(WINDOW));
    server
        .post(
            &mut robin,
            "/account/whats-new",
            "wanted=on&back=%2Fwhats-new",
        )
        .await;
    assert!(server.get(&mut robin, "/").await.body.contains(WINDOW));
}

/// Got it closes the dialog from a script. Its box for browsers without
/// scripts must apply to an open dialog only: a closed one is also
/// `:not(:modal)`, and `display: block` on it kept the window on the page.
#[test]
fn a_closed_window_is_not_shown_by_the_no_scripts_box() {
    let css = include_str!("../static/bottleship.css");
    assert!(
        css.contains(".whats-new[open]:not(:modal) {"),
        "the no-scripts box must be limited to an open dialog"
    );
    assert!(
        !css.contains(".whats-new:not(:modal) {"),
        "a closed dialog would be shown as a box"
    );
}
