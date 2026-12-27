//! Roadmap steps 4 and 5, from a browser's side: make the first admin, sign
//! in, stay signed in safely, sign out, and use two-factor. Everything goes
//! through Bottleship's real router, cookies and all.
//!
//! "Done when" for step 4: install it, make your admin, log in. For step 5:
//! a stolen or forged form can't change anything, and a person can see and
//! end every place they are signed in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, Exposure, LoginOutcome, SecretKey, Session, UserSession};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "bottleship.lan:8585";
const PASSWORD: &str = "correct horse battery";
const ADDRESS: &str = "192.168.1.20:50000";
const SETUP_CODE: &str = "TEST-CODE-0000-ABCD";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn location(&self) -> &str {
        self.headers["location"].to_str().unwrap()
    }

    fn cookies(&self) -> Vec<&str> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect()
    }
}

/// One person's browser: it remembers the login cookie, like a real one.
#[derive(Default, Clone)]
struct Browser {
    cookie: Option<String>,
}

impl Browser {
    fn token(&self) -> Option<&str> {
        self.cookie
            .as_deref()
            .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
    }

    fn learn_from(&mut self, answer: &Answer) {
        for set in answer.cookies() {
            // Only the login cookie is kept; tests read an app's pass
            // from the answer that set it.
            if set.starts_with("__Host-bottleship_app_pass=") {
                continue;
            }
            let pair = set.split(';').next().unwrap();
            if set.contains("Max-Age=0") {
                self.cookie = None;
            } else {
                self.cookie = Some(pair.to_string());
            }
        }
    }
}

struct Site {
    app: Router,
    auth: Auth,
    caddy: bottleship::caddy::Caddy,
    db: bottleship::db::Db,
    /// Once set, requests arrive the way Caddy passes them on: from Caddy's
    /// address, with Bottleship's key, over https, for example.com.
    through_caddy: std::sync::Mutex<Option<String>>,
    visits: bottleship::visits::Visits,
    _folder: TempDir,
}

impl Site {
    async fn fresh() -> Self {
        Self::fresh_with(Default::default()).await
    }

    /// A site whose Caddy files are where `paths` says.
    async fn fresh_with(paths: bottleship::caddy::CaddyPaths) -> Self {
        Self::fresh_with_rule(paths, bottleship::auth::SecondStepRule::Required).await
    }

    /// A site run with `BOTTLESHIP_SECOND_STEP` set to `rule` (#412).
    async fn fresh_with_rule(
        paths: bottleship::caddy::CaddyPaths,
        rule: bottleship::auth::SecondStepRule,
    ) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(folder.path().to_path_buf());
        let db = bottleship::db::open(&config).await.unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap()).with_second_step_rule(rule);
        // #497: a fresh install has a setup code, set the way
        // BOTTLESHIP_SETUP_CODE sets it.
        auth.issue_setup_code(now(), Some(SETUP_CODE.to_string()))
            .await
            .unwrap();
        let visits = bottleship::visits::Visits::new();
        visits.set_on(true);
        let caddy = bottleship::caddy::Caddy::new(db.clone(), paths);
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
            updates: bottleship::updates::Updates::new(db.clone()),
            // No network: adding an app looks for its icon.
            icons: bottleship::icons::Icons::for_tests(
                db.clone(),
                std::sync::Arc::new(|_: &str| None),
            ),
            caddy: caddy.clone(),
            events: bottleship::events::Events::new(db.clone()),
            library: None,
            themes: None,
            pictures: Default::default(),
            db: db.clone(),
            auth: auth.clone(),
            home_networks: Vec::new().into(),
        });
        Self {
            app,
            auth,
            caddy,
            db,
            through_caddy: std::sync::Mutex::new(None),
            visits,
            _folder: folder,
        }
    }

    /// A site that already has its admin, Sam, with PASSWORD.
    async fn with_admin() -> Self {
        let site = Self::fresh().await;
        site.auth
            .create_first_admin("Sam", PASSWORD, now())
            .await
            .unwrap();
        site
    }

    async fn send(
        &self,
        browser: &mut Browser,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> Answer {
        let caddy_key = self.through_caddy.lock().unwrap().clone();
        let mut request = Request::builder().method(method).uri(path);
        let mut peer: SocketAddr = ADDRESS.parse().unwrap();
        match &caddy_key {
            None => request = request.header("host", HOST),
            Some(key) => {
                request = request
                    .header("host", "example.com")
                    .header("x-bottleship-proxy-key", key.as_str())
                    .header("x-bottleship-client-ip", "203.0.113.9")
                    .header("x-bottleship-scheme", "https");
                peer = "127.0.0.1:40000".parse().unwrap();
            }
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(cookie) = &browser.cookie {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(body)).unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));

        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let answer = Answer {
            status,
            headers,
            body: String::from_utf8(bytes.to_vec()).unwrap(),
        };
        browser.learn_from(&answer);
        answer
    }

    /// Exactly this request, from `peer`, with no help from the site.
    async fn raw(
        &self,
        peer: &str,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
    ) -> Answer {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).unwrap();
        let peer: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            headers,
            body: String::from_utf8(bytes.to_vec()).unwrap(),
        }
    }

    /// A sign-in form as Caddy passes it on from `visitor`.
    async fn sign_in_through_caddy(&self, key: &str, visitor: &str, password: &str) -> Answer {
        let mut request = Request::post("/login")
            .header("host", "example.com")
            .header("x-bottleship-proxy-key", key)
            .header("x-bottleship-client-ip", visitor)
            .header("x-bottleship-scheme", "https")
            .header("sec-fetch-site", "same-origin")
            .body(Body::from(format!(
                "username=Sam&password={}",
                encoded(password)
            )))
            .unwrap();
        let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            headers,
            body: String::from_utf8(bytes.to_vec()).unwrap(),
        }
    }

    async fn get(&self, browser: &mut Browser, path: &str) -> Answer {
        self.send(browser, Method::GET, path, &[], String::new())
            .await
    }

    /// A form sent from Bottleship's own page, the way a browser does.
    async fn post(&self, browser: &mut Browser, path: &str, form: &str) -> Answer {
        self.send(
            browser,
            Method::POST,
            path,
            &[("sec-fetch-site", "same-origin")],
            form.to_string(),
        )
        .await
    }

    /// Puts Bottleship online at example.com, and sends every later request the
    /// way Caddy passes it on.
    async fn go_online(&self, admin: &bottleship::auth::TwoStepAdminSession) {
        let from = "192.168.1.20".parse().unwrap();
        self.caddy
            .set_domain(admin, "example.com", from, now())
            .await
            .unwrap()
            .unwrap();
        let key = self.caddy.proxy_key().await.unwrap().unwrap();
        self.auth
            .go_online(admin, "example.com", from, now())
            .await
            .unwrap()
            .unwrap();
        *self.through_caddy.lock().unwrap() = Some(key);
    }

    /// A browser for Sam, signed in.
    async fn sam(&self) -> Browser {
        let mut browser = Browser::default();
        let answer = self
            .post(
                &mut browser,
                "/login",
                &format!("username=Sam&password={}", PASSWORD.replace(' ', "+")),
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
        assert!(browser.cookie.is_some());
        browser
    }

    async fn person_of(&self, browser: &Browser) -> UserSession {
        match self
            .auth
            .session_for_token(browser.token().unwrap(), now())
            .await
            .unwrap()
            .unwrap()
        {
            Session::Member(member) => member,
            Session::Admin(admin) => admin.as_member(),
            Session::TwoStepAdmin(admin) => admin.as_admin().as_member(),
        }
    }
}

fn now() -> i64 {
    bottleship::web::now()
}

/// Form text for a password: spaces become `+`.
fn encoded(text: &str) -> String {
    text.replace(' ', "+")
}

/// Any text as one form value: every byte but letters and digits as `%XX`.
fn form_value(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

// Small helpers for reading the pages. Bottleship writes its HTML in one
// consistent style, so plain text search is enough.

fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let opening = format!("<{name}");
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find(&opening) {
        let after = &rest[start + opening.len()..];
        if after.starts_with([' ', '>', '/']) {
            let end = after.find('>').unwrap();
            found.push(&rest[start..start + opening.len() + end + 1]);
        }
        rest = &rest[start + opening.len()..];
    }
    found
}

fn attribute<'a>(tag: &'a str, attribute: &str) -> Option<&'a str> {
    let key = format!(" {attribute}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')?;
    Some(&tag[start..start + end])
}

fn title(html: &str) -> &str {
    let start = html.find("<title>").unwrap() + "<title>".len();
    let end = html.find("</title>").unwrap();
    &html[start..end]
}

/// The text between `<code class="key">` and `</code>`.
fn key_on(html: &str) -> String {
    let start = html.find("<code class=\"key\">").unwrap() + "<code class=\"key\">".len();
    let end = html[start..].find("</code>").unwrap();
    html[start..start + end].replace(' ', "")
}

// ----- step 4: the first admin ---------------------------------------------

#[tokio::test]
async fn a_fresh_install_sends_everyone_to_make_the_admin() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();

    let front = site.get(&mut browser, "/").await;
    assert_eq!(front.status, StatusCode::SEE_OTHER);
    assert_eq!(front.location(), "/setup");

    let login = site.get(&mut browser, "/login").await;
    assert_eq!(login.location(), "/setup");

    let setup = site.get(&mut browser, "/setup").await;
    assert_eq!(setup.status, StatusCode::OK);
    assert_eq!(title(&setup.body), "Create your admin account – Bottleship");
    // There is no default account to sign in to.
    assert!(site.auth.needs_first_admin().await.unwrap());
}

#[tokio::test]
async fn the_admin_can_only_be_made_from_home() {
    // 2026-11-22: set-up stays local only. Home-network mode (every
    // fresh install) answers no outside address and no public name, so a
    // server reachable from the internet before its admin exists can't be
    // claimed from outside.
    let site = Site::fresh().await;
    let from_outside = site
        .raw(
            "203.0.113.9:40000",
            Method::GET,
            "/setup",
            &[("host", HOST)],
        )
        .await;
    assert_eq!(
        from_outside.status,
        StatusCode::FORBIDDEN,
        "{}",
        from_outside.body
    );
    // Home-network mode already refuses every outside address.
    assert!(
        from_outside.body.contains("home-network mode"),
        "{}",
        from_outside.body
    );
    let by_public_name = site
        .raw(ADDRESS, Method::GET, "/setup", &[("host", "example.com")])
        .await;
    // ... and every public name: only its address or a local name.
    assert_eq!(by_public_name.status, StatusCode::FORBIDDEN);
    assert!(
        by_public_name.body.contains("local name"),
        "{}",
        by_public_name.body
    );
    let posted = site
        .raw(
            "203.0.113.9:40000",
            Method::POST,
            "/setup",
            &[
                ("host", HOST),
                ("content-type", "application/x-www-form-urlencoded"),
                ("sec-fetch-site", "same-origin"),
            ],
        )
        .await;
    assert_ne!(posted.status, StatusCode::SEE_OTHER, "{}", posted.body);
    assert!(site.auth.needs_first_admin().await.unwrap());
    // From home, by the server's local name: the form.
    let mut browser = Browser::default();
    assert_eq!(
        site.get(&mut browser, "/setup").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn making_the_admin_signs_them_straight_in() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();

    let form = format!(
        "setup_code=TEST-CODE-0000-ABCD&username=Sam&password={0}&password_again={0}",
        encoded(PASSWORD)
    );
    let made = site.post(&mut browser, "/setup", &form).await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    assert_eq!(made.location(), "/");

    // The login cookie is locked down as far as a plain-HTTP home network
    // allows: unreadable by scripts, and not sent along with other sites'
    // forms.
    let cookie = made.cookies()[0];
    assert!(cookie.starts_with("bottleship_session="));
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Lax"));
    assert!(cookie.contains("Path=/"));

    let admin = site.get(&mut browser, "/admin").await;
    assert_eq!(admin.status, StatusCode::OK);
    assert_eq!(title(&admin.body), "Settings – Bottleship");
    assert!(admin.body.contains("Sam"));
    // Two-factor is suggested, not forced.
    assert!(admin.body.contains("Two-factor is off for your account"));
    assert!(admin.body.contains("href=\"/account\""));

    assert!(!site.auth.needs_first_admin().await.unwrap());
}

#[tokio::test]
async fn set_up_problems_are_explained_and_nothing_is_made() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();

    // An empty form lists every problem at once, not just the first.
    let empty = site
        .post(
            &mut browser,
            "/setup",
            "setup_code=TEST-CODE-0000-ABCD&username=&password=&password_again=x",
        )
        .await;
    for wanted in [
        "Enter a username",
        "Password must be at least 8 characters",
        "The two passwords are not the same",
    ] {
        assert!(empty.body.contains(wanted), "{wanted}");
    }

    for (form, wanted) in [
        (
            format!(
                "setup_code=TEST-CODE-0000-ABCD&username=Sam&password={}&password_again=something+else+entirely",
                encoded(PASSWORD)
            ),
            "The two passwords are not the same",
        ),
        (
            "setup_code=TEST-CODE-0000-ABCD&username=Sam&password=short&password_again=short"
                .to_string(),
            "Password must be at least 8 characters",
        ),
        (
            format!(
                "setup_code=TEST-CODE-0000-ABCD&username=&password={0}&password_again={0}",
                encoded(PASSWORD)
            ),
            "Enter a username",
        ),
        (
            format!(
                "setup_code=TEST-CODE-0000-ABCD&username=Sam+Smith&password={0}&password_again={0}",
                encoded(PASSWORD)
            ),
            "Bottleship is not connected to Jellyfin yet, so a name cannot have spaces.",
        ),
    ] {
        let answer = site.post(&mut browser, "/setup", &form).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert!(answer.body.contains(wanted), "{wanted}\n{}", answer.body);
        assert!(answer.body.contains("problem-list"));
        // The tab title says "Error:" first, which a screen reader reads out.
        assert!(title(&answer.body).starts_with("Error:"));
        // A password is never put back in the page.
        assert!(!answer.body.contains("correct horse"));
        assert!(!answer.body.contains("something"));
        assert!(browser.cookie.is_none());
    }
    assert!(site.auth.needs_first_admin().await.unwrap());
}

#[tokio::test]
async fn what_was_typed_for_the_username_comes_back_escaped() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let answer = site
        .post(
            &mut browser,
            "/setup",
            "setup_code=TEST-CODE-0000-ABCD&username=%3Cscript%3Ealert(1)%3C%2Fscript%3E&password=x&password_again=y",
        )
        .await;
    assert!(!answer.body.contains("<script>alert"));
    assert!(answer.body.contains("&lt;script&gt;"));
}

#[tokio::test]
async fn set_up_is_over_once_an_admin_exists() {
    let site = Site::with_admin().await;
    let mut browser = Browser::default();

    let page = site.get(&mut browser, "/setup").await;
    assert_eq!(page.location(), "/login");

    // Sending the form anyway makes nothing.
    let form = format!(
        "setup_code=TEST-CODE-0000-ABCD&username=Eve&password={0}&password_again={0}",
        encoded(PASSWORD)
    );
    let answer = site.post(&mut browser, "/setup", &form).await;
    assert_eq!(answer.location(), "/login");
    assert!(browser.cookie.is_none());
    let eve = site
        .auth
        .start_login("Eve", PASSWORD, "192.168.1.20".parse().unwrap(), now())
        .await
        .unwrap();
    assert_eq!(eve, LoginOutcome::WrongUsernameOrPassword);
}

// ----- #497: the setup code -------------------------------------------------

fn setup_form(code: &str) -> String {
    format!(
        "setup_code={}&username=Sam&password={1}&password_again={1}",
        encoded(code),
        encoded(PASSWORD)
    )
}

#[tokio::test]
async fn setup_needs_the_code() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let answer = site.post(&mut browser, "/setup", &setup_form("")).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(
        answer.body.contains("That isn&#39;t the setup code")
            || answer.body.contains("That isn't the setup code"),
        "{}",
        answer.body
    );
    assert!(browser.cookie.is_none());
    // Not even sent at all.
    let none = site
        .post(
            &mut browser,
            "/setup",
            &format!(
                "username=Sam&password={0}&password_again={0}",
                PASSWORD.replace(' ', "+")
            ),
        )
        .await;
    assert_eq!(none.status, StatusCode::OK);
    assert!(site.auth.needs_first_admin().await.unwrap());
}

#[tokio::test]
async fn wrong_code_is_refused_and_counted() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    for _ in 0..5 {
        let answer = site
            .post(&mut browser, "/setup", &setup_form("WRONG-CODE-0000"))
            .await;
        assert_eq!(answer.status, StatusCode::OK);
    }
    // The sixth try from the same address waits, even with the right code.
    let sixth = site
        .post(&mut browser, "/setup", &setup_form(SETUP_CODE))
        .await;
    assert_eq!(
        sixth.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        sixth.body
    );
    assert!(site.auth.needs_first_admin().await.unwrap());
}

/// How many rows the guessing counts hold for subjects like `pattern`.
async fn failure_rows(site: &Site, pattern: &'static str) -> i64 {
    site.db
        .call(move |db| {
            db.query_row(
                "SELECT COUNT(*) FROM login_failures WHERE subject LIKE ?1",
                [pattern],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

/// A code Bottleship made can't be guessed (58 bits), so wrong ones count
/// against nobody: not the address, not the sign-in limit (#497 review).
#[tokio::test]
async fn wrong_tries_at_a_made_code_are_not_counted_at_all() {
    let site = Site::fresh().await;
    let made = site.auth.issue_setup_code(1, None).await.unwrap().unwrap();
    let mut browser = Browser::default();
    for _ in 0..12 {
        let answer = site
            .post(&mut browser, "/setup", &setup_form("WRONG-CODE-0000"))
            .await;
        assert_eq!(answer.status, StatusCode::OK);
    }
    assert_eq!(failure_rows(&site, "%").await, 0);
    let right = site
        .post(&mut browser, "/setup", &setup_form(&made.to_string()))
        .await;
    assert_eq!(right.status, StatusCode::SEE_OTHER, "{}", right.body);
}

/// With every visitor looking like one address, a stranger's failed sign-ins
/// use up that address's sign-in limit; the owner's setup code is not behind
/// that limit, for a made code or a chosen one.
#[tokio::test]
async fn failed_sign_ins_never_make_the_owner_wait_for_the_setup_code() {
    for made in [true, false] {
        let site = Site::fresh().await;
        let code = if made {
            site.auth
                .issue_setup_code(1, None)
                .await
                .unwrap()
                .unwrap()
                .to_string()
        } else {
            SETUP_CODE.to_string()
        };
        let address: SocketAddr = ADDRESS.parse().unwrap();
        for _ in 0..6 {
            site.auth
                .start_login("nobody", "a wrong password", address.ip(), now())
                .await
                .unwrap();
        }
        assert!(failure_rows(&site, "address:%").await >= 5);
        let mut browser = Browser::default();
        let right = site.post(&mut browser, "/setup", &setup_form(&code)).await;
        assert_eq!(
            right.status,
            StatusCode::SEE_OTHER,
            "made: {made}: {}",
            right.body
        );
    }
}

/// A chosen code (`BOTTLESHIP_SETUP_CODE`) counts its wrong tries on their own
/// count, not the sign-in one.
#[tokio::test]
async fn wrong_tries_at_a_chosen_code_have_their_own_count() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    for _ in 0..3 {
        site.post(&mut browser, "/setup", &setup_form("WRONG-CODE-0000"))
            .await;
    }
    assert_eq!(failure_rows(&site, "address:%").await, 0);
    assert_eq!(failure_rows(&site, "setup-code-address:%").await, 3);
}

#[tokio::test]
async fn right_code_makes_the_admin() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let made = site
        .post(&mut browser, "/setup", &setup_form(SETUP_CODE))
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    assert_eq!(made.location(), "/");
    assert!(!site.auth.needs_first_admin().await.unwrap());
}

#[tokio::test]
async fn code_is_forgiving_about_case_and_spaces() {
    for typed in [
        "test code 0000 abcd",
        "TESTCODE0000ABCD",
        " test-code-0000-abcd ",
    ] {
        let site = Site::fresh().await;
        let mut browser = Browser::default();
        let made = site.post(&mut browser, "/setup", &setup_form(typed)).await;
        assert_eq!(made.status, StatusCode::SEE_OTHER, "{typed}: {}", made.body);
    }
}

#[tokio::test]
async fn restart_makes_old_code_useless() {
    let site = Site::fresh().await;
    let first = site.auth.issue_setup_code(1, None).await.unwrap().unwrap();
    // The container restarts: a new code, the old one stops working.
    let second = site.auth.issue_setup_code(2, None).await.unwrap().unwrap();
    let mut browser = Browser::default();
    let old = site
        .post(&mut browser, "/setup", &setup_form(&first.to_string()))
        .await;
    assert_eq!(old.status, StatusCode::OK);
    assert!(site.auth.needs_first_admin().await.unwrap());
    // (A different address, so the wrong try above isn't in the way.)
    let new = site
        .post(&mut browser, "/setup", &setup_form(&second.to_string()))
        .await;
    assert_eq!(new.status, StatusCode::SEE_OTHER, "{}", new.body);
}

#[tokio::test]
async fn racing_setups_make_one_admin() {
    let site = Site::fresh().await;
    let (mut one, mut two) = (Browser::default(), Browser::default());
    let form = setup_form(SETUP_CODE);
    let (a, b) = tokio::join!(
        site.post(&mut one, "/setup", &form),
        site.post(&mut two, "/setup", &form)
    );
    let mut locations = [a.location().to_string(), b.location().to_string()];
    locations.sort();
    // One signed straight in; the other is told it is already set up.
    assert_eq!(locations, ["/".to_string(), "/login".to_string()]);
    let admins: i64 = site
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM accounts WHERE role = 'admin'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(admins, 1);
}

/// The 2026-12-08 review's attack: a visitor whose address looks private
/// (everything arrives from the container's gateway) and who uses a local
/// name, with no code, must not become the Admin.
#[tokio::test]
async fn private_address_with_local_host_and_no_code_is_refused() {
    let site = Site::fresh().await;
    let answer = site
        .raw(
            "10.0.2.100:40000",
            Method::POST,
            "/setup",
            &[
                ("host", "bottleship.lan"),
                ("content-type", "application/x-www-form-urlencoded"),
                ("sec-fetch-site", "same-origin"),
            ],
        )
        .await;
    assert_ne!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
    assert!(site.auth.needs_first_admin().await.unwrap());
}

#[tokio::test]
async fn setup_page_names_where_the_code_is() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let page = site.get(&mut browser, "/setup").await.body;
    for command in [
        "docker logs bottleship",
        "podman logs bottleship",
        "journalctl --user -u bottleship",
        "bottleship setup-code",
    ] {
        assert!(page.contains(command), "{command}");
    }
    assert!(page.contains("name=\"setup_code\""));
    assert!(page.contains("name=\"restore_setup_code\""));
}

#[tokio::test]
async fn setup_page_warns_about_port_forwarding() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let page = site.get(&mut browser, "/setup").await.body;
    assert!(
        page.contains("Never forward port 8585 on your router."),
        "{page}"
    );
    assert!(page.contains("notice-important"));
    assert!(page.contains("Go online"));
}

#[tokio::test]
async fn setup_code_is_never_shown_in_a_page() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let page = site.get(&mut browser, "/setup").await.body;
    let plain = SETUP_CODE.replace('-', "");
    assert!(!page.contains(SETUP_CODE) && !page.contains(&plain));
    let wrong = site
        .post(
            &mut browser,
            "/setup",
            &setup_form(SETUP_CODE).replace("password_again", "x"),
        )
        .await;
    assert!(!wrong.body.contains(SETUP_CODE) && !wrong.body.contains(&plain));
    let missing = site
        .post(&mut browser, "/setup", &setup_form("ZZZZ-ZZZZ-ZZZZ"))
        .await;
    assert!(!missing.body.contains(SETUP_CODE));
}

// ----- step 5: signing in and staying signed in ----------------------------

#[tokio::test]
async fn the_right_password_opens_the_admin_home() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let admin = site.get(&mut browser, "/admin").await;
    assert_eq!(admin.status, StatusCode::OK);

    // Someone already signed in who opens the sign-in page is sent on.
    let login = site.get(&mut browser, "/login").await;
    assert_eq!(login.location(), "/");
    // Signed in, the front door is Bottleship Home (the homepage plan,
    // 2026-11-17), not a redirect.
    let front = site.get(&mut browser, "/").await;
    assert_eq!(front.status, StatusCode::OK);
    assert!(front.headers.get("location").is_none());
}

/// #412: with `not-at-home`, Sam (password only, signed in from home while
/// Bottleship is offline) may open a page that needs two-factor; with the
/// default he may not. Settings says when the rule is on, and the activity
/// log records the change at start-up, once.
#[tokio::test]
async fn not_at_home_lets_a_password_only_admin_at_home_use_two_step_pages() {
    use bottleship::auth::SecondStepRule;
    for rule in [SecondStepRule::Required, SecondStepRule::NotAtHome] {
        let site = Site::fresh_with_rule(Default::default(), rule).await;
        site.auth
            .create_first_admin("Sam", PASSWORD, now())
            .await
            .unwrap();
        site.auth.note_second_step_rule(now()).await.unwrap();
        site.auth.note_second_step_rule(now()).await.unwrap();
        let mut browser = site.sam().await;
        let plugins = site.get(&mut browser, "/admin/plugins").await;
        let settings = site.get(&mut browser, "/admin").await;
        let activity = site.get(&mut browser, "/admin/activity").await;
        let notice = "admins signed in with a password alone";
        match rule {
            SecondStepRule::Required => {
                assert_eq!(plugins.status, StatusCode::FORBIDDEN, "{}", plugins.body);
                assert!(!settings.body.contains(notice));
                assert!(!activity.body.contains("BOTTLESHIP_SECOND_STEP"));
            }
            SecondStepRule::NotAtHome => {
                assert_eq!(plugins.status, StatusCode::OK, "{}", plugins.body);
                assert!(settings.body.contains(notice), "{}", settings.body);
                assert_eq!(
                    activity.body.matches("BOTTLESHIP_SECOND_STEP").count(),
                    1,
                    "{}",
                    activity.body
                );
            }
        }
    }
}

#[tokio::test]
async fn private_pages_say_sign_in_to_strangers() {
    let site = Site::with_admin().await;
    let mut stranger = Browser::default();
    for path in ["/admin", "/account"] {
        let answer = site.get(&mut stranger, path).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let front = site.get(&mut stranger, "/").await;
    assert_eq!(front.location(), "/login");
}

#[tokio::test]
async fn a_wrong_password_and_an_unknown_name_look_the_same() {
    let site = Site::with_admin().await;
    let mut browser = Browser::default();

    let wrong = site
        .post(&mut browser, "/login", "username=Sam&password=nope")
        .await;
    let unknown = site
        .post(&mut browser, "/login", "username=Nobody&password=nope")
        .await;
    for answer in [&wrong, &unknown] {
        assert_eq!(answer.status, StatusCode::OK);
        assert!(
            answer
                .body
                .contains("The username or password is not right")
        );
        assert!(title(&answer.body).starts_with("Error:"));
    }
    // Same page apart from the name that was typed.
    assert_eq!(
        wrong.body.replace("Sam", "NAME"),
        unknown.body.replace("Nobody", "NAME")
    );
    assert!(browser.cookie.is_none());
}

#[tokio::test]
async fn guessing_is_stopped_and_the_page_says_how_long_to_wait() {
    let site = Site::with_admin().await;
    let mut browser = Browser::default();
    for _ in 0..5 {
        site.post(&mut browser, "/login", "username=Sam&password=wrong")
            .await;
    }
    // Even the right password is refused for now.
    let blocked = site
        .post(
            &mut browser,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(blocked.body.contains("Too many wrong tries. Wait "));
    assert!(browser.cookie.is_none());
}

#[tokio::test]
async fn signing_out_ends_the_session_and_needs_a_form() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let copy_of_cookie = browser.clone();

    // A link can't sign anyone out: only a form can.
    let by_link = site.get(&mut browser, "/logout").await;
    assert_eq!(by_link.status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(browser.cookie.is_some());

    let out = site.post(&mut browser, "/logout", "").await;
    assert_eq!(out.status, StatusCode::SEE_OTHER);
    assert_eq!(out.location(), "/login?notice=signed_out");
    assert!(browser.cookie.is_none(), "the cookie is cleared");

    // The old cookie, if someone kept a copy, opens nothing.
    let mut stolen = copy_of_cookie;
    let answer = site.get(&mut stolen, "/admin").await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);

    let page = site.get(&mut browser, "/login?notice=signed_out").await;
    assert!(page.body.contains("You are signed out."));
}

#[tokio::test]
async fn the_sign_in_page_only_shows_messages_it_knows() {
    let site = Site::with_admin().await;
    let mut browser = Browser::default();
    let page = site
        .get(&mut browser, "/login?notice=%3Cscript%3E+You+won")
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("You won"));
    assert!(!without_shell_script(&page.body).contains("<script"));
    assert!(!page.body.contains("class=\"notice"));
}

#[tokio::test]
async fn signing_in_again_ends_the_browsers_old_session() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let old = browser.clone();
    let person = site.person_of(&browser).await;
    assert_eq!(
        site.auth.sessions_of(&person, now()).await.unwrap().len(),
        1
    );

    // A form sent while a cookie is present (the cookie of someone already
    // signed in, say) must not pile up sessions.
    let again = site
        .post(
            &mut browser,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(again.status, StatusCode::SEE_OTHER);
    assert_ne!(browser.token(), old.token());
    assert_eq!(
        site.auth.sessions_of(&person, now()).await.unwrap().len(),
        1
    );
    let mut old = old;
    assert_eq!(
        site.get(&mut old, "/admin").await.status,
        StatusCode::UNAUTHORIZED
    );
}

// ----- step 5: forms from other websites -----------------------------------

#[tokio::test]
async fn a_form_from_another_website_changes_nothing() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let person = site.person_of(&browser).await;

    let forged: [&[(&str, &str)]; 5] = [
        &[("sec-fetch-site", "cross-site")],
        &[("sec-fetch-site", "same-site")],
        &[("origin", "https://evil.example")],
        &[("origin", "null")],
        &[],
    ];
    for headers in forged {
        let answer = site
            .send(
                &mut browser,
                Method::POST,
                "/account/sign-out-everywhere",
                headers,
                String::new(),
            )
            .await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{headers:?}");
        assert_eq!(
            site.auth.sessions_of(&person, now()).await.unwrap().len(),
            1
        );
        assert!(browser.cookie.is_some());
    }

    // The same form from Bottleship's own page, by either header, works.
    let by_origin = site
        .send(
            &mut browser,
            Method::POST,
            "/account/sign-out-everywhere",
            &[("origin", "http://bottleship.lan:8585")],
            String::new(),
        )
        .await;
    assert_eq!(by_origin.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_forged_set_up_or_sign_in_form_is_refused_too() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let form = format!(
        "setup_code=TEST-CODE-0000-ABCD&username=Sam&password={0}&password_again={0}",
        encoded(PASSWORD)
    );
    let forged = site
        .send(
            &mut browser,
            Method::POST,
            "/setup",
            &[("sec-fetch-site", "cross-site")],
            form,
        )
        .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    assert!(site.auth.needs_first_admin().await.unwrap());

    let site = Site::with_admin().await;
    let forged_login = site
        .send(
            &mut browser,
            Method::POST,
            "/login",
            &[("origin", "https://evil.example")],
            format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(forged_login.status, StatusCode::FORBIDDEN);
    assert!(browser.cookie.is_none());
}

#[tokio::test]
async fn huge_forms_are_refused() {
    let site = Site::with_admin().await;
    let mut browser = Browser::default();
    let huge = format!("username=Sam&password={}", "a".repeat(100_000));
    let answer = site.post(&mut browser, "/login", &huge).await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
}

// ----- step 5: where you are signed in ---------------------------------------

#[tokio::test]
async fn the_account_page_lists_browsers_and_ends_the_others() {
    let site = Site::with_admin().await;
    let mut laptop = site.sam().await;
    let mut phone = site.sam().await;
    let person = site.person_of(&laptop).await;
    assert_eq!(
        site.auth.sessions_of(&person, now()).await.unwrap().len(),
        2
    );

    let page = site.get(&mut laptop, "/account").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body.matches("This browser").count(), 1);
    // One "Sign out" button for the other browser, and one for everywhere.
    assert_eq!(
        page.body
            .matches("action=\"/account/sign-out-one\"")
            .count(),
        1
    );
    assert!(page.body.contains("Sign out everywhere"));
    assert!(page.body.contains("<time datetime=\""));
    assert!(page.body.contains(" UTC"));

    // Ending the phone's session from the laptop.
    let phone_id = site
        .auth
        .session_id_of(phone.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap();
    let ended = site
        .post(
            &mut laptop,
            "/account/sign-out-one",
            &format!("session_id={phone_id}"),
        )
        .await;
    assert_eq!(ended.location(), "/account?notice=session_ended");
    assert_eq!(
        site.get(&mut phone, "/account").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        site.get(&mut laptop, "/account").await.status,
        StatusCode::OK
    );
    let notice = site.get(&mut laptop, ended.location()).await;
    assert!(notice.body.contains("That browser is signed out."));

    // Asking again, or for something that isn't there or isn't a number,
    // is harmless.
    for form in [
        format!("session_id={phone_id}"),
        "session_id=99999".to_string(),
    ] {
        let again = site.post(&mut laptop, "/account/sign-out-one", &form).await;
        assert_eq!(again.location(), "/account?notice=session_gone");
    }
    let odd = site
        .post(&mut laptop, "/account/sign-out-one", "session_id=abc")
        .await;
    assert_eq!(odd.location(), "/account");
}

/// 2026-11-12: after signing in you land on the page you were trying to
/// open. That holds for someone who must first choose their own password
/// too: the page they were going to waits for them.
#[tokio::test]
async fn choosing_your_own_password_first_still_lands_on_the_page_asked_for() {
    let site = Site::with_admin().await;
    let sam = site.sam().await;
    let Session::Admin(admin) = site
        .auth
        .session_for_token(sam.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected an admin");
    };
    site.auth
        .create_account(
            &admin,
            "Kim",
            PASSWORD,
            bottleship::auth::Role::Member,
            now(),
        )
        .await
        .unwrap();
    let mut kim = Browser::default();
    let signed_in = site
        .post(
            &mut kim,
            "/login",
            &format!("username=Kim&password={}&next=%2Fpages", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(signed_in.location(), "/pages");
    let sent = site.get(&mut kim, "/pages").await;
    assert_eq!(
        sent.location(),
        "/account?notice=choose_password&next=/pages"
    );
    let form = site.get(&mut kim, sent.location()).await;
    assert_eq!(hidden_value(&form.body, "next"), "/pages");
    let chosen = site
        .post(
            &mut kim,
            "/account/password",
            &format!(
                "current_password={}&new_password=kims+own+password&new_password_again=kims+own+password&next=%2Fpages",
                encoded(PASSWORD)
            ),
        )
        .await;
    assert_eq!(chosen.location(), "/pages");
    // Somewhere else is never a place to land.
    let mut again = Browser::default();
    site.post(
        &mut again,
        "/login",
        "username=Kim&password=kims+own+password",
    )
    .await;
    let changed = site
        .post(
            &mut again,
            "/account/password",
            "current_password=kims+own+password&new_password=kims+newer+password&new_password_again=kims+newer+password&next=%2F%2Fevil.example",
        )
        .await;
    assert_eq!(changed.location(), "/account?notice=password_changed");
}

/// #575: someone who must choose a password sees the form first on the
/// account page and open, however they got there: with no page to return to,
/// from the front door, and after a form that didn't go through. It asks for
/// the password they were given, not one they can't know.
#[tokio::test]
async fn a_person_who_must_choose_a_password_sees_the_form_open_and_first() {
    let site = Site::with_admin().await;
    let mut sam = site.sam().await;
    let Session::Admin(admin) = site
        .auth
        .session_for_token(sam.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected an admin");
    };
    site.auth
        .create_account(
            &admin,
            "Kim",
            PASSWORD,
            bottleship::auth::Role::Member,
            now(),
        )
        .await
        .unwrap();
    let mut kim = Browser::default();
    site.post(
        &mut kim,
        "/login",
        &format!("username=Kim&password={}", encoded(PASSWORD)),
    )
    .await;
    let open_form = |body: &str| {
        let form = body
            .find("<details class=\"add-form\" open")
            .expect("an open form");
        let new_box = body
            .find("name=\"new_password\"")
            .expect("the new password box");
        let details = body.find(">Details<").expect("the Details heading");
        assert!(form < new_box, "the box is inside the open form");
        assert!(new_box < details, "the form comes before Details");
        // Only this form: changing the email address further down asks for
        // the current password too.
        let asked = &body[form..details];
        assert!(asked.contains("The password you were given"));
        assert!(!asked.contains(">Current password<"));
        assert!(body.contains("Choose your own password before going on."));
    };
    // The front door sends them there with nothing to go back to.
    let from_home = site.get(&mut kim, "/").await;
    assert_eq!(from_home.location(), "/account?notice=choose_password");
    let page = site.get(&mut kim, from_home.location()).await;
    open_form(&page.body);
    // Opened plainly, with no notice in the address.
    open_form(&site.get(&mut kim, "/account").await.body);
    // A form that didn't go through puts the same page back.
    let differ = site
        .post(
            &mut kim,
            "/account/password",
            &format!(
                "current_password={}&new_password=one+long+password&new_password_again=another+one",
                encoded(PASSWORD)
            ),
        )
        .await;
    open_form(&differ.body);
    // Someone who need not choose keeps "Current password", and the form
    // stays below Details.
    let own = site.get(&mut sam, "/account").await;
    assert!(own.body.contains(">Current password<"));
    assert!(!own.body.contains("The password you were given"));
    assert!(
        !own.body
            .contains("Choose your own password before going on.")
    );
    let details = own.body.find(">Details<").unwrap();
    assert!(own.body.find("name=\"new_password\"").unwrap() > details);
}

#[tokio::test]
async fn one_person_cannot_end_another_persons_session() {
    let site = Site::with_admin().await;
    let sam = site.sam().await;
    let sam_session = site
        .auth
        .session_id_of(sam.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap();

    let sam_person = site.person_of(&sam).await;
    let admin = match site
        .auth
        .session_for_token(sam.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    {
        Session::Admin(admin) => admin,
        other => panic!("expected an admin, got {other:?}"),
    };
    site.auth
        .create_account(
            &admin,
            "Kim",
            PASSWORD,
            bottleship::auth::Role::Member,
            now(),
        )
        .await
        .unwrap();
    let mut kim = Browser::default();
    let signed_in = site
        .post(
            &mut kim,
            "/login",
            &format!("username=Kim&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(signed_in.status, StatusCode::SEE_OTHER);
    // An admin made Kim's account, so Kim chooses a password first.
    assert_eq!(
        site.get(&mut kim, "/").await.location(),
        "/account?notice=choose_password"
    );
    let chosen = site
        .post(
            &mut kim,
            "/account/password",
            &format!(
                "current_password={}&new_password=kims+own+password&new_password_again=kims+own+password",
                encoded(PASSWORD)
            ),
        )
        .await;
    assert_eq!(chosen.location(), "/account?notice=password_changed");
    // A member gets Bottleship Home too, never the admin home.
    assert_eq!(site.get(&mut kim, "/").await.status, StatusCode::OK);
    assert_eq!(
        site.get(&mut kim, "/admin").await.status,
        StatusCode::FORBIDDEN
    );

    let answer = site
        .post(
            &mut kim,
            "/account/sign-out-one",
            &format!("session_id={sam_session}"),
        )
        .await;
    assert_eq!(answer.location(), "/account?notice=session_gone");
    assert_eq!(
        site.auth
            .sessions_of(&sam_person, now())
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn signing_out_everywhere_signs_out_this_browser_too() {
    let site = Site::with_admin().await;
    let mut laptop = site.sam().await;
    let mut phone = site.sam().await;

    let answer = site
        .post(&mut laptop, "/account/sign-out-everywhere", "")
        .await;
    assert_eq!(answer.location(), "/login?notice=signed_out_everywhere");
    assert!(laptop.cookie.is_none());
    assert_eq!(
        site.get(&mut phone, "/admin").await.status,
        StatusCode::UNAUTHORIZED
    );
    let page = site.get(&mut laptop, answer.location()).await;
    assert!(page.body.contains("You are signed out on every browser."));
}

// ----- step 5: two-factor ---------------------------------------------------

#[tokio::test]
async fn setting_up_two_factor_leads_back_to_the_page_that_asked_for_it() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let locked = site.get(&mut browser, "/admin/plugins").await;
    let link = "/account?then=/admin/plugins#two-factor-heading";
    assert!(locked.body.contains(link), "{}", locked.body);
    let start = "/account/two-factor/start?then=/admin/plugins";
    let account = site
        .get(&mut browser, "/account?then=%2Fadmin%2Fplugins")
        .await;
    assert!(account.body.contains(start), "{}", account.body);
    // A wrong password doesn't lose the way back.
    let wrong = site
        .post(&mut browser, start, "two_factor_proof=not-this-one-at-all")
        .await;
    assert!(wrong.body.contains(start), "{}", wrong.body);
    let started = site
        .post(
            &mut browser,
            start,
            &format!("two_factor_proof={}", encoded(PASSWORD)),
        )
        .await;
    assert!(
        started.body.contains("value=\"/admin/plugins\""),
        "{}",
        started.body
    );
    let person = site.person_of(&browser).await;
    let details = site
        .auth
        .second_step_in_progress(&person, now())
        .await
        .unwrap()
        .expect("a set-up is waiting");
    let code = details.secret.code_at(now()).unwrap();
    let done = site
        .post(
            &mut browser,
            "/account/two-factor/confirm",
            &format!("code={code}&next=%2Fadmin%2Fplugins"),
        )
        .await;
    assert!(
        done.body
            .contains("class=\"button\" href=\"/admin/plugins\""),
        "{}",
        done.body
    );
    // The same sign-in opens the page: no signing in again.
    let page = site.get(&mut browser, "/admin/plugins").await;
    assert_eq!(page.status, StatusCode::OK);
}

#[tokio::test]
async fn setting_up_two_factor_never_leads_to_another_site() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    for bad in ["https%3A%2F%2Fevil.example", "%2F%2Fevil.example"] {
        let page = site
            .get(&mut browser, &format!("/account?then={bad}"))
            .await;
        assert!(!page.body.contains("/start?then="), "{bad}");
        assert!(!page.body.contains("href=\"//evil"), "{bad}");
    }
}

/// Walks the account page's set-up and returns Sam's secret and recovery codes.
async fn turn_on_two_factor(
    site: &Site,
    browser: &mut Browser,
) -> (bottleship::auth::TotpSecret, Vec<String>) {
    let started = site
        .post(
            browser,
            "/account/two-factor/start",
            &format!("two_factor_proof={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(started.status, StatusCode::OK);
    let person = site.person_of(browser).await;
    let details = site
        .auth
        .second_step_in_progress(&person, now())
        .await
        .unwrap()
        .expect("a set-up is waiting");
    // The page shows the key that is really stored, and a link for phones.
    assert_eq!(key_on(&started.body), details.secret.as_text());
    assert!(started.body.contains("href=\"otpauth://totp/"));

    let code = details.secret.code_at(now()).unwrap();
    let done = site
        .post(
            browser,
            "/account/two-factor/confirm",
            &format!("code={code}"),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(done.body.contains("Your recovery codes"));
    assert!(done.body.contains("only this once"));
    let codes: Vec<String> = done
        .body
        .split("<li><code>")
        .skip(1)
        .map(|part| part.split("</code>").next().unwrap().to_string())
        .collect();
    assert_eq!(codes.len(), bottleship::auth::RECOVERY_CODE_COUNT);
    (details.secret, codes)
}

#[tokio::test]
async fn a_wrong_first_code_keeps_the_same_key() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;

    let started = site
        .post(
            &mut browser,
            "/account/two-factor/start",
            &format!("two_factor_proof={}", encoded(PASSWORD)),
        )
        .await;
    let key = key_on(&started.body);

    for bad in ["code=000000", "code=", "code=abc"] {
        let answer = site
            .post(&mut browser, "/account/two-factor/confirm", bad)
            .await;
        assert_eq!(answer.status, StatusCode::OK);
        assert!(title(&answer.body).starts_with("Error:"));
        // The key already typed into the person's app must still be the one
        // on screen.
        assert_eq!(key_on(&answer.body), key, "{bad}");
    }
    let person = site.person_of(&browser).await;
    let account = site.auth.account_summary(&person).await.unwrap().unwrap();
    assert_eq!(account.second_step, bottleship::auth::SecondStep::NotSetUp);
}

#[tokio::test]
async fn starting_two_factor_requires_proof_and_confirming_rotates_the_session() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let old_token = browser.token().unwrap().to_string();
    let person = site.person_of(&browser).await;

    // Missing or wrong password is refused and leaves no pending setup.
    for body in ["", "two_factor_proof=wrong+password"] {
        let refused = site
            .post(&mut browser, "/account/two-factor/start", body)
            .await;
        assert_eq!(refused.status, StatusCode::OK);
        assert!(title(&refused.body).starts_with("Error:"));
        assert!(
            site.auth
                .second_step_in_progress(&person, now())
                .await
                .unwrap()
                .is_none(),
            "no setup should exist after refused start ({body})"
        );
    }

    // With the right password, setup starts and confirmation rotates the session cookie.
    let _ = turn_on_two_factor(&site, &mut browser).await;
    let new_token = browser.token().unwrap().to_string();
    assert_ne!(
        new_token, old_token,
        "confirming TOTP must rotate the session token"
    );

    // The old token is dead; the new token is a two-step admin session.
    assert!(
        site.auth
            .session_for_token(&old_token, now())
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        site.auth
            .session_for_token(&new_token, now())
            .await
            .unwrap(),
        Some(Session::TwoStepAdmin(_))
    ));
    let mut stolen = Browser {
        cookie: Some(format!("bottleship_session={old_token}")),
    };
    let kicked = site.get(&mut stolen, "/account").await;
    assert_eq!(kicked.status, StatusCode::UNAUTHORIZED);

    let ok = site.get(&mut browser, "/account").await;
    assert_eq!(ok.status, StatusCode::OK);
}

#[tokio::test]
async fn starting_two_factor_rate_limits_wrong_passwords() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;

    for _ in 0..5 {
        let answer = site
            .post(
                &mut browser,
                "/account/two-factor/start",
                "two_factor_proof=wrong+password",
            )
            .await;
        assert_eq!(answer.status, StatusCode::OK);
    }
    let limited = site
        .post(
            &mut browser,
            "/account/two-factor/start",
            "two_factor_proof=wrong+password",
        )
        .await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn with_two_factor_on_signing_in_needs_the_code() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let (secret, recovery) = turn_on_two_factor(&site, &mut browser).await;

    let mut fresh = Browser::default();
    let password_step = site
        .post(
            &mut fresh,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    // Right password, but no session yet: the code is still owed.
    assert_eq!(password_step.status, StatusCode::OK);
    assert!(fresh.cookie.is_none());
    assert_eq!(title(&password_step.body), "Enter your code – Bottleship");
    assert_eq!(
        site.get(&mut fresh, "/admin").await.status,
        StatusCode::UNAUTHORIZED
    );
    let pending = hidden_value(&password_step.body, "pending");

    // A wrong code: same page again, nothing granted.
    let wrong = site
        .post(
            &mut fresh,
            "/login/code",
            &format!("pending={pending}&code=000000"),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::OK);
    assert!(wrong.body.contains("That code is not right."));
    assert_eq!(hidden_value(&wrong.body, "pending"), pending);
    assert!(fresh.cookie.is_none());

    // The next code from the app (the current one was used at set-up).
    let code = secret.code_at(now() + 30).unwrap();
    let right = site
        .post(
            &mut fresh,
            "/login/code",
            &format!("pending={pending}&code={code}"),
        )
        .await;
    assert_eq!(right.status, StatusCode::SEE_OTHER, "{}", right.body);
    assert_eq!(right.location(), "/");
    assert_eq!(site.get(&mut fresh, "/admin").await.status, StatusCode::OK);

    // The half-finished sign-in can't be used a second time.
    let mut other = Browser::default();
    let replay = site
        .post(
            &mut other,
            "/login/code",
            &format!("pending={pending}&code={code}"),
        )
        .await;
    assert_eq!(replay.location(), "/login?notice=expired");
    assert!(other.cookie.is_none());

    // A recovery code works in place of an app code, once.
    let mut third = Browser::default();
    let step = site
        .post(
            &mut third,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    let pending = hidden_value(&step.body, "pending");
    let typed = recovery[0].to_lowercase();
    let used = site
        .post(
            &mut third,
            "/login/code",
            &format!("pending={pending}&code={typed}"),
        )
        .await;
    assert_eq!(used.status, StatusCode::SEE_OTHER, "{}", used.body);
    let mut fourth = Browser::default();
    let step = site
        .post(
            &mut fourth,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    let pending = hidden_value(&step.body, "pending");
    let twice = site
        .post(
            &mut fourth,
            "/login/code",
            &format!("pending={pending}&code={typed}"),
        )
        .await;
    assert_eq!(twice.status, StatusCode::OK);
    assert!(fourth.cookie.is_none());
}

#[tokio::test]
async fn turning_off_two_factor_asks_for_the_password_again() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    turn_on_two_factor(&site, &mut browser).await;

    let page = site.get(&mut browser, "/account").await;
    assert!(page.body.contains("Two-factor is on."));
    assert!(page.body.contains("action=\"/account/two-factor/remove\""));

    proves_it(&site).await;
    let wrong = site
        .post(
            &mut browser,
            "/account/two-factor/remove",
            "remove_password=not+it",
        )
        .await;
    assert_eq!(wrong.status, StatusCode::OK);
    assert!(wrong.body.contains("That password is not right"));
    assert!(title(&wrong.body).starts_with("Error:"));

    proves_it(&site).await;
    let right = site
        .post(
            &mut browser,
            "/account/two-factor/remove",
            &format!("remove_password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(right.location(), "/account?notice=two_factor_removed");
    let after = site.get(&mut browser, right.location()).await;
    assert!(after.body.contains("Two-factor is now off."));
}

/// An admin stopped at sign-in to set up two-factor (Bottleship is online) still
/// lands on the page they were opening once it is done (2026-11-12).
#[tokio::test]
async fn setting_up_two_factor_at_sign_in_still_lands_on_the_page_asked_for() {
    let (site, _key, _sam, admin) = gate_site().await;
    site.auth
        .create_account(
            &admin.as_admin(),
            "Alex",
            PASSWORD,
            bottleship::auth::Role::Admin,
            now(),
        )
        .await
        .unwrap();
    let mut alex = Browser::default();
    let step = site
        .post(
            &mut alex,
            "/login",
            &format!("username=Alex&password={}&next=%2Fpages", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(step.status, StatusCode::OK, "{}", step.body);
    assert_eq!(hidden_value(&step.body, "next"), "/pages");
    let pending = hidden_value(&step.body, "pending");
    let details = site
        .auth
        .second_step_in_progress_at_login(&pending, now())
        .await
        .unwrap()
        .expect("a set-up is waiting");
    let code = details.secret.code_at(now()).unwrap();
    let done = site
        .post(
            &mut alex,
            "/login/set-up",
            &format!("pending={pending}&code={code}&next=%2Fpages"),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(done.body.contains("Your recovery codes"));
    assert!(
        done.body.contains("href=\"/pages\""),
        "the way on goes to the page asked for: {}",
        done.body
    );
}

#[tokio::test]
async fn an_admin_cannot_turn_two_factor_off_once_bottleship_is_online() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let (secret, _) = turn_on_two_factor(&site, &mut browser).await;

    // Going online needs a sign-in that used a second step.
    let Session::TwoStepAdmin(admin) = site
        .auth
        .session_for_token(browser.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("setting up two-factor should upgrade the session");
    };
    site.go_online(&admin).await;
    assert_eq!(site.auth.exposure().await.unwrap(), Exposure::Online);

    // Online, the login cookie has a stricter name, so the home-network one
    // opens nothing any more.
    assert_eq!(
        site.get(&mut browser, "/admin").await.status,
        StatusCode::UNAUTHORIZED
    );

    // Sign in again, now with the code.
    let mut online = Browser::default();
    let step = site
        .post(
            &mut online,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    let pending = hidden_value(&step.body, "pending");
    let code = secret.code_at(now() + 30).unwrap();
    let done = site
        .post(
            &mut online,
            "/login/code",
            &format!("pending={pending}&code={code}"),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let cookie = done.cookies()[0];
    assert!(cookie.starts_with("__Host-bottleship_session="));
    assert!(cookie.contains("Secure"));
    assert!(!cookie.contains("Domain"));

    // The page explains why two-factor can't be turned off, and it stays on.
    proves_it(&site).await;
    let refused = site
        .post(
            &mut online,
            "/account/two-factor/remove",
            &format!("remove_password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert!(refused.body.contains("Bottleship is online"));
    let account = site.get(&mut online, "/account").await;
    assert!(account.body.contains("Two-factor is on."));
}

#[tokio::test]
async fn browsers_are_told_to_insist_on_https_only_once_online() {
    let site = Site::with_admin().await;
    let mut browser = Browser::default();
    let home = site.get(&mut browser, "/login").await;
    assert!(!home.headers.contains_key("strict-transport-security"));

    let mut sam = site.sam().await;
    turn_on_two_factor(&site, &mut sam).await;
    let Session::TwoStepAdmin(admin) = site
        .auth
        .session_for_token(sam.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a two-step admin");
    };
    site.go_online(&admin).await;
    let online = site.get(&mut browser, "/login").await;
    assert_eq!(
        online.headers["strict-transport-security"],
        "max-age=31536000"
    );
}

// ----- accessibility and safety of the new pages -----------------------------

/// The value of a hidden field.
fn hidden_value(html: &str, name: &str) -> String {
    let tag = tags(html, "input")
        .into_iter()
        .find(|tag| {
            attribute(tag, "type") == Some("hidden") && attribute(tag, "name") == Some(name)
        })
        .unwrap();
    attribute(tag, "value").unwrap().to_string()
}

#[tokio::test]
async fn every_box_on_the_new_pages_has_a_label_and_the_right_help() {
    let site = Site::fresh().await;
    let mut browser = Browser::default();
    let setup = site.get(&mut browser, "/setup").await.body;
    let pages_with_forms = {
        let site2 = Site::with_admin().await;
        let mut other = Browser::default();
        let login = site2.get(&mut other, "/login").await.body;
        let mut sam = site2.sam().await;
        let account = site2.get(&mut sam, "/account").await.body;
        [setup, login, account]
    };

    for html in &pages_with_forms {
        assert_eq!(tags(html, "h1").len(), 1);
        assert!(!without_shell_script(html).contains("<script"));
        assert!(!html.contains(" style=\""));
        for form in tags(html, "form") {
            assert_eq!(attribute(form, "method"), Some("post"));
            // Forms with boxes use the page's own problem list, not the
            // browser's pop-ups.
            if ["/setup", "/login"].contains(&attribute(form, "action").unwrap()) {
                assert!(form.contains(" novalidate"), "{form}");
            }
        }
        for input in tags(html, "input") {
            if attribute(input, "type") == Some("hidden") {
                continue;
            }
            // A tick box without an id has its words around it (the bell's
            // sound, #587) or names itself; nothing is filled in for it.
            if attribute(input, "type") == Some("checkbox") && attribute(input, "id").is_none() {
                let before = &html[..html.find(input).unwrap()];
                assert!(
                    before.rfind("<label") > before.rfind("</label>")
                        || attribute(input, "aria-label").is_some(),
                    "no label for {input}"
                );
                continue;
            }
            let id = attribute(input, "id").unwrap();
            assert!(
                html.contains(&format!("<label class=\"label\" for=\"{id}\">")),
                "no label for {id}"
            );
            // Browsers and password managers are told what each box is.
            assert!(attribute(input, "autocomplete").is_some(), "{id}");
            if attribute(input, "type") == Some("password") {
                assert!(
                    ["new-password", "current-password"]
                        .contains(&attribute(input, "autocomplete").unwrap())
                );
            }
        }
    }
}

#[tokio::test]
async fn every_page_is_marked_not_to_be_kept() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    for path in ["/login", "/account", "/admin", "/setup", "/"] {
        let answer = site.get(&mut browser, path).await;
        assert_eq!(
            answer.headers["cache-control"], "no-store",
            "{path} ({})",
            answer.status
        );
    }
    // Recovery codes in particular.
    let mut other = site.sam().await;
    let start = site
        .post(
            &mut other,
            "/account/two-factor/start",
            &format!("two_factor_proof={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(start.headers["cache-control"], "no-store");
    // The stylesheet keeps its own rule.
    let css = site.get(&mut browser, "/static/bottleship.css").await;
    assert_eq!(css.headers["cache-control"], "no-cache");
}

// ----- Connect to Caddy (step 11) --------------------------------------------

/// Sam, signed in with two-factor, and Bottleship online at example.com. Returns
/// Caddy's key.
async fn online_site() -> (Site, String) {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    turn_on_two_factor(&site, &mut browser).await;
    let Session::TwoStepAdmin(admin) = site
        .auth
        .session_for_token(browser.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a two-step admin");
    };
    site.go_online(&admin).await;
    let key = site.caddy.proxy_key().await.unwrap().unwrap();
    (site, key)
}

fn from_caddy<'a>(key: &'a str, extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut headers = vec![
        ("host", "example.com"),
        ("x-bottleship-proxy-key", key),
        ("x-bottleship-client-ip", "203.0.113.9"),
        ("x-bottleship-scheme", "https"),
    ];
    for (name, value) in extra {
        headers.retain(|(known, _)| known != name);
        headers.push((name, value));
    }
    headers
}

#[tokio::test]
async fn in_home_mode_a_visitor_from_caddy_is_told_bottleship_is_not_online_yet() {
    let site = Site::with_admin().await;
    let key = site.caddy.proxy_key().await.unwrap().unwrap();
    assert_eq!(site.caddy.last_seen(), None);
    let answer = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/login",
            &from_caddy(&key, &[]),
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert!(answer.body.contains("not online yet"), "{}", answer.body);
    // The Caddy page can now say Caddy passes visitors on.
    assert!(site.caddy.last_seen().is_some());
}

#[tokio::test]
async fn online_bottleship_answers_only_through_caddy_over_https_at_its_own_name() {
    let (site, key) = online_site().await;

    // Through Caddy, as it should be.
    let good = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/login",
            &from_caddy(&key, &[]),
        )
        .await;
    assert_eq!(good.status, StatusCode::OK, "{}", good.body);

    // Straight to Bottleship, from home or from outside: refused, with the way back.
    for peer in ["192.168.1.20:50000", "203.0.113.50:50000"] {
        let direct = site
            .raw(
                peer,
                Method::GET,
                "/login",
                &[("host", "bottleship.lan:8585")],
            )
            .await;
        assert_eq!(direct.status, StatusCode::FORBIDDEN, "{peer}");
        assert!(
            direct.body.contains("bottleship offline"),
            "{}",
            direct.body
        );
    }

    // The key is no use from the internet: only from where Caddy is.
    let stolen = site
        .raw(
            "203.0.113.50:50000",
            Method::GET,
            "/login",
            &from_caddy(&key, &[]),
        )
        .await;
    assert_eq!(stolen.status, StatusCode::FORBIDDEN);

    // Plain http through Caddy.
    let plain = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/login",
            &from_caddy(&key, &[("x-bottleship-scheme", "http")]),
        )
        .await;
    assert_eq!(plain.status, StatusCode::FORBIDDEN);
    assert!(plain.body.contains("https"));

    // A name Bottleship isn't (someone else's domain pointed at this Caddy).
    let other = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/login",
            &from_caddy(&key, &[("host", "evil.example")]),
        )
        .await;
    assert_eq!(other.status, StatusCode::MISDIRECTED_REQUEST);

    // The key without a visitor address: refused rather than guessed.
    let broken = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/login",
            &[
                ("host", "example.com"),
                ("x-bottleship-proxy-key", key.as_str()),
                ("x-bottleship-scheme", "https"),
            ],
        )
        .await;
    assert_eq!(broken.status, StatusCode::BAD_REQUEST);

    // A container health check on the server itself still works.
    let health = site
        .raw("127.0.0.1:50000", Method::GET, "/healthz", &[])
        .await;
    assert_eq!(health.status, StatusCode::OK);
    let outside = site
        .raw("203.0.113.50:50000", Method::GET, "/healthz", &[])
        .await;
    assert_eq!(outside.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn online_forms_must_come_from_the_https_page() {
    let (site, key) = online_site().await;
    let answer = site
        .raw(
            "127.0.0.1:40000",
            Method::POST,
            "/login",
            &from_caddy(&key, &[("origin", "http://example.com")]),
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert!(answer.body.contains("own pages"), "{}", answer.body);
}

#[tokio::test]
async fn online_wrong_passwords_stop_only_the_visitor_who_typed_them() {
    let (site, key) = online_site().await;
    for _ in 0..5 {
        site.sign_in_through_caddy(&key, "203.0.113.9", "wrong password!")
            .await;
    }
    let blocked = site
        .sign_in_through_caddy(&key, "203.0.113.9", PASSWORD)
        .await;
    assert!(
        blocked.body.contains("Too many wrong tries"),
        "{}",
        blocked.body
    );

    // Someone else, also arriving through Caddy, is not stopped.
    let other = site
        .sign_in_through_caddy(&key, "198.51.100.7", PASSWORD)
        .await;
    assert!(
        !other.body.contains("Too many wrong tries"),
        "{}",
        other.body
    );
    assert_eq!(other.status, StatusCode::OK, "the code page");
}

#[tokio::test]
async fn ipv6_wrong_passwords_count_against_the_whole_household_block() {
    let (site, key) = online_site().await;
    // One home, five different addresses in its /64.
    for n in 1..=5 {
        let address = format!("2001:db8:1:2::{n}");
        site.sign_in_through_caddy(&key, &address, "wrong password!")
            .await;
    }
    let same_home = site
        .sign_in_through_caddy(&key, "2001:db8:1:2:abcd::99", PASSWORD)
        .await;
    assert!(
        same_home.body.contains("Too many wrong tries"),
        "{}",
        same_home.body
    );
    let next_door = site
        .sign_in_through_caddy(&key, "2001:db8:1:3::1", PASSWORD)
        .await;
    assert!(!next_door.body.contains("Too many wrong tries"));
}

#[tokio::test]
async fn a_forged_forwarding_header_never_changes_who_is_counted() {
    let site = Site::with_admin().await;
    let mut browser = Browser::default();
    // Home-network mode, straight to Bottleship: X-Forwarded-For is refused as a
    // sign of a proxy, and X-Bottleship-* without the key is ignored.
    let forged = site
        .send(
            &mut browser,
            Method::GET,
            "/login",
            &[("x-bottleship-client-ip", "192.168.210.9")],
            String::new(),
        )
        .await;
    assert_eq!(forged.status, StatusCode::OK);
}

#[tokio::test]
async fn bottleship_offline_on_the_server_brings_back_the_home_network() {
    let (site, _key) = online_site().await;
    #[allow(clippy::disallowed_methods)]
    let changed = site
        .auth
        .go_home_network_from_server_shell(now())
        .await
        .unwrap();
    assert!(changed);
    assert_eq!(
        site.auth.exposure().await.unwrap(),
        Exposure::HomeNetworkOnly
    );
    let direct = site
        .raw(
            "192.168.1.20:50000",
            Method::GET,
            "/login",
            &[("host", "bottleship.lan:8585")],
        )
        .await;
    assert_eq!(direct.status, StatusCode::OK);
    // Running it again changes nothing.
    #[allow(clippy::disallowed_methods)]
    let again = site
        .auth
        .go_home_network_from_server_shell(now())
        .await
        .unwrap();
    assert!(!again);
}

// A pretend Caddy admin API on a socket file: answers every /load with
// `answer`, and keeps what it was sent.

struct FakeCaddy {
    _folder: TempDir,
    paths: bottleship::caddy::CaddyPaths,
    received: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl FakeCaddy {
    fn start(caddyfile: &str, answer: &'static str) -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let folder = tempfile::tempdir().unwrap();
        let bottleship_dir = folder.path().join("bottleship");
        std::fs::create_dir(&bottleship_dir).unwrap();
        let caddyfile_path = folder.path().join("Caddyfile");
        let caddyfile = caddyfile.replace("FOLDER", &bottleship_dir.display().to_string());
        std::fs::write(&caddyfile_path, caddyfile).unwrap();
        let socket = folder.path().join("admin.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = received.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = Vec::new();
                let mut buffer = [0u8; 65536];
                // Read until the body promised by Content-Length is in.
                loop {
                    let n = stream.read(&mut buffer).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&request).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length: usize = head
                            .lines()
                            .find_map(|line| line.strip_prefix("Content-Length: "))
                            .and_then(|n| n.parse().ok())
                            .unwrap_or(0);
                        if body.len() >= length {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&request).to_string();
                let reply = if text.starts_with("GET /config/") {
                    "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}"
                } else {
                    kept.lock().unwrap().push(text);
                    answer
                };
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        let paths = bottleship::caddy::CaddyPaths {
            folder: bottleship_dir,
            caddyfile: caddyfile_path,
            edit: false,
            admin: bottleship::caddy::AdminAddress::Unix(socket),
            upstream: "localhost:8585".to_string(),
            access_log: bottleship::config::DEFAULT_CADDY_ACCESS_LOG.to_string(),
        };
        Self {
            _folder: folder,
            paths,
            received,
        }
    }

    fn snippet(&self) -> Option<String> {
        std::fs::read_to_string(self.paths.folder.join("bottleship.caddy")).ok()
    }
}

const CADDYFILE: &str = "{\n\temail me@example.com\n}\nimport FOLDER/*.caddy\n\njellyfin.example.com {\n\treverse_proxy localhost:8096\n}\n";
const CADDY_OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
const CADDY_NO: &str = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: 52\r\n\r\n{\"error\":\"bottleship.caddy:3: unrecognized directive\"}";

/// As if a passkey had just confirmed it's Sam, for one high-risk change
/// (#514).
async fn proves_it(site: &Site) {
    site.db
        .call(|db| {
            db.execute(
                "UPDATE sessions SET passkey_proof_at = CAST(strftime('%s', 'now') AS INTEGER)",
                [],
            )
        })
        .await
        .unwrap();
}

/// #513: `bottleship caddy-connect`, as the setup script runs it.
#[expect(
    clippy::disallowed_methods,
    reason = "what the bottleship command on the server calls"
)]
async fn connect_from_shell(
    site: &Site,
    caddy: &FakeCaddy,
    domain: &str,
) -> Result<bottleship::caddy::SendOutcome, bottleship::caddy::DomainRefused> {
    bottleship::caddy::Caddy::new(site.db.clone(), caddy.paths.clone())
        .connect_from_server_shell(domain, true, now())
        .await
        .unwrap()
}

async fn setting(site: &Site, key: &'static str) -> Option<String> {
    site.db
        .call(move |db| {
            db.prepare("SELECT value FROM settings WHERE key = ?1")?
                .query_map([key], |row| row.get(0))?
                .next()
                .transpose()
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn caddy_connect_sends_and_is_logged() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let site = Site::fresh_with(caddy.paths.clone()).await;
    let sent = connect_from_shell(&site, &caddy, "Ship.Example.com").await;
    assert_eq!(sent, Ok(bottleship::caddy::SendOutcome::Sent));
    assert!(caddy.snippet().unwrap().contains("ship.example.com"));
    assert_eq!(caddy.received.lock().unwrap().len(), 1);
    assert_eq!(
        setting(&site, "caddy_front_proxy").await.as_deref(),
        Some("1")
    );
    let logged: Vec<(String, Option<i64>)> = site
        .db
        .call(|db| {
            db.prepare("SELECT event, actor_id FROM activity ORDER BY id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(logged.len(), 3, "{logged:?}");
    assert!(logged.iter().all(|(_, who)| who.is_none()));
    // Going online is left to the person.
    assert_ne!(setting(&site, "exposure").await.as_deref(), Some("online"));
}

#[tokio::test]
async fn caddy_connect_refused_while_online() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let site = Site::fresh_with(caddy.paths.clone()).await;
    site.db
        .call(|db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('exposure', 'online')
                 ON CONFLICT (key) DO UPDATE SET value = 'online'",
                [],
            )
        })
        .await
        .unwrap();
    let refused = connect_from_shell(&site, &caddy, "ship.example.com").await;
    assert_eq!(refused, Err(bottleship::caddy::DomainRefused::WhileOnline));
    assert!(caddy.snippet().is_none());
}

#[tokio::test]
async fn caddy_connect_puts_the_old_file_back_when_caddy_refuses() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_NO);
    let site = Site::fresh_with(caddy.paths.clone()).await;
    std::fs::write(caddy.paths.folder.join("bottleship.caddy"), "# old").unwrap();
    let refused = connect_from_shell(&site, &caddy, "ship.example.com").await;
    assert!(matches!(
        refused,
        Ok(bottleship::caddy::SendOutcome::Caddy(_))
    ));
    assert_eq!(caddy.snippet().as_deref(), Some("# old"));
}

#[tokio::test]
async fn has_admin_needs_two_factor() {
    let site = Site::fresh().await;
    let has = async || site.auth.has_admin_with_two_factor().await.unwrap();
    assert!(!has().await);
    site.auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    assert!(!has().await);
    let mut browser = site.sam().await;
    turn_on_two_factor(&site, &mut browser).await;
    assert!(has().await);
}

/// Sam with two-factor, on a site using `caddy`, with example.com chosen.
async fn caddy_site(caddy: &FakeCaddy) -> (Site, Browser) {
    let site = Site::fresh_with(caddy.paths.clone()).await;
    site.auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    let mut browser = site.sam().await;
    turn_on_two_factor(&site, &mut browser).await;
    let saved = site
        .post(
            &mut browser,
            "/admin/caddy/domain",
            "domain=https%3A%2F%2FExample.com%2F",
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    (site, browser)
}

/// A second site says "Not live yet" until the settings Caddy accepted hold its
/// domain, and the menu and its Site details page agree (#579).
#[tokio::test]
async fn a_second_site_is_live_once_caddy_has_its_domain() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let added = site
        .post(
            &mut browser,
            "/admin/sites/new",
            "name=Orchard&domain=orchard.example.org",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    // The menu (drawn on any settings page) and the site's own details.
    let menu = "/admin?site=2";
    let details = "/admin/site?site=2";
    for path in [menu, details] {
        let page = site.get(&mut browser, path).await;
        assert!(page.body.contains("Not live yet"), "{path}: {}", page.body);
    }
    let before = site.get(&mut browser, details).await;
    assert!(!before.body.contains(">Live<"), "{}", before.body);

    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    assert!(caddy.snippet().unwrap().contains("orchard.example.org {"));
    for path in [menu, details] {
        let page = site.get(&mut browser, path).await;
        assert!(!page.body.contains("Not live yet"), "{path}: {}", page.body);
    }
    let after = site.get(&mut browser, details).await;
    assert!(after.body.contains(">Live<"), "{}", after.body);
    assert!(!after.body.contains("point the address at this server"));
}

#[tokio::test]
async fn sending_writes_bottleships_file_and_reloads_caddy() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);

    let snippet = caddy.snippet().unwrap();
    assert!(snippet.contains("\nexample.com {\n"));
    let key = site.caddy.proxy_key().await.unwrap().unwrap();
    assert!(snippet.contains(&key));
    // Caddy was sent the owner's own Caddyfile, unchanged.
    let received = caddy.received.lock().unwrap().clone();
    assert_eq!(received.len(), 1);
    assert!(received[0].starts_with("POST /load HTTP/1.1"));
    assert!(
        received[0]
            .to_ascii_lowercase()
            .contains("content-type: text/caddyfile")
    );
    assert!(received[0].contains("jellyfin.example.com {"));

    let page = site.get(&mut browser, "/admin/caddy").await;
    assert!(
        page.body
            .contains("Caddy has Bottleship&#39;s settings for this web address")
            || page
                .body
                .contains("Caddy has Bottleship's settings for this web address"),
        "{}",
        page.body
    );
    // The existing app is listed (under Other apps and proxies), and the
    // key is never on the page.
    let more = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(more.body.contains("jellyfin.example.com"));
    assert!(more.body.contains("localhost:8096"));
    assert!(!more.body.contains(&key));
    assert!(!page.body.contains(&key));
    // Going online is now offered (on Set up).
    assert!(page.body.contains("action=\"/admin/caddy/online\""));
}

/// #632: behind the tunnel Caddy makes its own certificates. Changed while
/// online, or online before the tunnel is, that would shut everyone out.
#[tokio::test]
async fn caddys_own_certificates_never_meet_a_visitor_without_the_tunnel() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    let way = "/admin/cloudflare/online/way";
    let form = "name=example.com&caddy=https%3A%2F%2Fcaddy%3A443";
    let exposure = |value: &'static str| {
        site.db.call(move |db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('exposure', ?1)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [value],
            )
        })
    };

    // Online: refused, and Caddy keeps what it has.
    exposure("online").await.unwrap();
    let key = site.caddy.proxy_key().await.unwrap().unwrap();
    *site.through_caddy.lock().unwrap() = Some(key);
    proves_it(&site).await;
    // The same sign-in, under the name its cookie has online.
    let mut outside = Browser {
        cookie: browser
            .cookie
            .as_ref()
            .map(|cookie| ["__Host-", cookie].concat()),
    };
    let refused = site.post(&mut outside, way, form).await;
    assert_eq!(
        refused.location(),
        "/admin/cloudflare/online?step=2",
        "{}",
        refused.body
    );
    assert!(!caddy.snippet().unwrap().contains("tls internal"));

    // At home it is done, and the Proxy page then leaves going online to the
    // steps, which look at the tunnel first.
    exposure("home").await.unwrap();
    *site.through_caddy.lock().unwrap() = None;
    proves_it(&site).await;
    let done = site.post(&mut browser, way, form).await;
    assert_eq!(done.location(), "/admin/cloudflare/online", "{}", done.body);
    assert!(caddy.snippet().unwrap().contains("tls internal"));
    proves_it(&site).await;
    let online = site.post(&mut browser, "/admin/caddy/online", "").await;
    assert_eq!(
        online.location(),
        "/admin/cloudflare/online?notice=use_steps",
        "{}",
        online.body
    );
    assert_eq!(
        site.auth.exposure().await.unwrap(),
        Exposure::HomeNetworkOnly
    );
}

#[tokio::test]
async fn write_only_has_caddy_check_the_file_without_reloading() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let written = site.post(&mut browser, "/admin/caddy/write-only", "").await;
    assert_eq!(written.status, StatusCode::SEE_OTHER, "{}", written.body);
    assert_eq!(written.location(), "/admin/caddy?notice=written");
    assert!(caddy.snippet().unwrap().contains("\nexample.com {\n"));
    // Caddy was asked to check, never to load.
    let received = caddy.received.lock().unwrap().clone();
    assert_eq!(received.len(), 1);
    assert!(
        received[0].starts_with("POST /adapt HTTP/1.1"),
        "{}",
        received[0]
    );
    let page = site.get(&mut browser, "/admin/caddy?notice=written").await;
    assert!(page.body.contains("Restart Caddy now"), "{}", page.body);
    // Not "sent": going online waits for a visit through the restarted Caddy.
    proves_it(&site).await;
    let online = site.post(&mut browser, "/admin/caddy/online", "").await;
    assert!(online.body.contains("restarted Caddy"), "{}", online.body);
    assert!(!online.body.contains("<h1>Bottleship is online</h1>"));
    let log = site.get(&mut browser, "/admin/activity").await;
    assert!(log.body.contains("Caddy to be restarted"), "{}", log.body);
}

/// #209: a Co-Admin runs sites, so it may send the proxy's settings to Caddy
/// or only write them; the Admin is told. The rest of the proxy stays the
/// Admin's.
#[tokio::test]
async fn a_co_admin_can_send_to_caddy_and_the_admin_is_told() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, _sam) = caddy_site(&caddy).await;
    site.db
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
    let mut lee = Browser::default();
    let signed_in = site
        .post(
            &mut lee,
            "/login",
            &format!("username=Lee&password={}", PASSWORD.replace(' ', "+")),
        )
        .await;
    assert_eq!(
        signed_in.status,
        StatusCode::SEE_OTHER,
        "{}",
        signed_in.body
    );
    turn_on_two_factor(&site, &mut lee).await;

    let page = site.get(&mut lee, "/admin/caddy").await;
    assert!(page.body.contains("action=\"/admin/caddy/send\""));
    assert!(page.body.contains("action=\"/admin/caddy/write-only\""));

    let sent = site.post(&mut lee, "/admin/caddy/send", "").await;
    assert_eq!(sent.location(), "/admin/caddy?notice=sent", "{}", sent.body);
    let written = site.post(&mut lee, "/admin/caddy/write-only", "").await;
    assert_eq!(written.location(), "/admin/caddy?notice=written");
    let told: Vec<String> = site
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
            "Lee sent the settings to Caddy".to_string(),
            "Lee wrote the Caddy settings for a restart".to_string(),
        ]
    );

    // The key, and the rest of the proxy, are still the Admin's.
    for path in ["/admin/caddy/new-key", "/admin/caddy/offline"] {
        proves_it(&site).await;
        let refused = site.post(&mut lee, path, "").await;
        assert_eq!(
            refused.location(),
            "/admin/caddy?notice=owner_only",
            "{path}: {}",
            refused.body
        );
    }
}

#[tokio::test]
async fn write_only_puts_the_old_file_back_when_caddy_finds_a_problem() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_NO);
    let (site, mut browser) = caddy_site(&caddy).await;
    let refused = site.post(&mut browser, "/admin/caddy/write-only", "").await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(
        refused.body.contains("unrecognized directive"),
        "{}",
        refused.body
    );
    // No file was there before, so none is left: a restart can't trip on it.
    assert_eq!(caddy.snippet(), None);
}

#[tokio::test]
async fn when_caddy_refuses_the_old_file_is_put_back() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_NO);
    let (site, mut browser) = caddy_site(&caddy).await;

    // No file before: none after.
    let refused = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.body.contains("Caddy said no"), "{}", refused.body);
    assert!(refused.body.contains("unrecognized directive"));
    assert_eq!(caddy.snippet(), None);

    // An older file before: the same file after.
    let older = "# an older Bottleship file\n";
    std::fs::write(caddy.paths.folder.join("bottleship.caddy"), older).unwrap();
    site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(caddy.snippet().as_deref(), Some(older));
    // Not sent, so going online isn't offered.
    let page = site.get(&mut browser, "/admin/caddy").await;
    assert!(!page.body.contains("action=\"/admin/caddy/online\""));
}

#[tokio::test]
async fn nothing_is_written_without_the_import_line() {
    let caddy = FakeCaddy::start("example.com {\n\trespond hi\n}\n", CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let answer = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert!(answer.body.contains("find this line"), "{}", answer.body);
    assert_eq!(caddy.snippet(), None);
    assert!(caddy.received.lock().unwrap().is_empty());
}

/// #513: the setup command is offered until Caddy is connected.
#[tokio::test]
async fn the_proxy_page_offers_the_setup_command_until_connected() {
    let command = "bottleship setup-script &gt; setup.sh";
    let caddy = FakeCaddy::start("jellyfin.example.com {\n}\n", CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let page = site.get(&mut browser, "/admin/caddy").await;
    assert!(page.body.contains(command), "{}", page.body);
    assert!(page.body.contains("Set it up by hand"));
    // The steps are still there, for doing it by hand.
    assert!(page.body.contains("action=\"/admin/caddy/send\""));

    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let page = site.get(&mut browser, "/admin/caddy").await;
    assert!(!page.body.contains(command), "{}", page.body);
    assert!(page.body.contains("action=\"/admin/caddy/send\""));
}

/// Looking at Traefik's side changes nothing: Caddy stays the proxy.
#[tokio::test]
async fn traefiks_side_is_only_shown_until_it_is_used() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let page = site.get(&mut browser, "/admin/caddy?proxy=traefik").await;
    assert!(page.body.contains("action=\"/admin/caddy/traefik/look\""));
    assert!(!page.body.contains("action=\"/admin/caddy/send\""));
    // Without its settings folder there is nothing to use.
    let form = "api=http%3A%2F%2F127.0.0.1%3A1&name=&password=";
    let look = site
        .post(&mut browser, "/admin/caddy/traefik/look", form)
        .await;
    assert!(!look.body.contains("action=\"/admin/caddy/traefik/use\""));
    let page = site.get(&mut browser, "/admin/caddy").await;
    assert!(page.body.contains("action=\"/admin/caddy/send\""));
    assert!(!page.body.contains("Traefik doesn"), "{}", page.body);
}

/// Traefik once took the settings, and can't be asked now: online, nobody
/// could reach Bottleship any more.
#[tokio::test]
async fn going_online_waits_for_traefik_to_have_the_settings_as_they_are() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    // Caddy having them doesn't count while Traefik is in front.
    site.post(&mut browser, "/admin/caddy/send", "").await;
    site.db
        .call(|db| {
            db.execute(
                "INSERT INTO settings (key, value) VALUES ('traefik_on', '1')",
                [],
            )
        })
        .await
        .unwrap();
    let page = site.get(&mut browser, "/admin/caddy").await;
    assert!(!page.body.contains("action=\"/admin/caddy/online\""));
    proves_it(&site).await;
    let online = site.post(&mut browser, "/admin/caddy/online", "").await;
    assert!(
        online.body.contains("go online yet"),
        "{} {}",
        online.status,
        online.body
    );
    assert_eq!(
        site.auth.exposure().await.unwrap(),
        Exposure::HomeNetworkOnly
    );
}

/// #513: Caddy would refuse two sites at one address, so it says which.
#[tokio::test]
async fn send_says_when_the_address_is_taken() {
    let caddy = FakeCaddy::start(
        "import FOLDER/*.caddy\nexample.com {\n\treverse_proxy localhost:9000\n}\n",
        CADDY_OK,
    );
    let (site, mut browser) = caddy_site(&caddy).await;
    let answer = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert!(
        answer.body.contains("already has a site"),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("example.com → localhost:9000"));
    assert_eq!(caddy.snippet(), None);
    assert!(caddy.received.lock().unwrap().is_empty());
}

#[tokio::test]
async fn only_an_admin_who_used_two_factor_can_change_caddy_settings() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let site = Site::fresh_with(caddy.paths.clone()).await;
    site.auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    let mut browser = site.sam().await;
    let page = site.get(&mut browser, "/admin/caddy").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("signed in with two-factor"));
    assert!(!page.body.contains("action=\"/admin/caddy/send\""));
    let refused = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER);
    assert_eq!(caddy.snippet(), None);
}

#[tokio::test]
async fn nginx_and_traefik_settings_hold_the_key_on_their_own_page() {
    // An admin without two-factor gets a link-free note and a refusal.
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let site = Site::fresh_with(caddy.paths.clone()).await;
    site.auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    let mut browser = site.sam().await;
    let page = site.get(&mut browser, "/admin/caddy").await;
    assert!(!page.body.contains("href=\"/admin/caddy/other-proxies\""));
    let refused = site.get(&mut browser, "/admin/caddy/other-proxies").await;
    assert_ne!(refused.status, StatusCode::OK);

    // With two-factor: the Caddy page links to it and still never shows
    // the key; the page itself does, for nginx and Traefik alike.
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let page = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(page.body.contains("href=\"/admin/caddy/other-proxies\""));
    // The page itself holds only a button: the key comes on a POST, after
    // "Confirm it's you", and isn't kept (#209).
    let opened = site.get(&mut browser, "/admin/caddy/other-proxies").await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let key = site.caddy.proxy_key().await.unwrap().unwrap();
    assert!(!opened.body.contains(&key));
    let settings = site
        .post(&mut browser, "/admin/caddy/other-proxies", "")
        .await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.body);
    assert!(!page.body.contains(&key));
    let (nginx, traefik) = settings.body.split_once("Settings for Traefik").unwrap();
    assert!(nginx.contains(&key) && traefik.contains(&key));
    assert!(settings.body.contains("server_name example.com;"));
    assert!(
        settings
            .body
            .contains("X-Bottleship-Proxy: &quot;traefik&quot;")
            || settings.body.contains("X-Bottleship-Proxy: \"traefik\"")
    );
    // Nothing was sent to Caddy just by looking.
    assert_eq!(caddy.snippet(), None);
}

#[tokio::test]
async fn the_domain_must_be_a_name() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    for (typed, words) in [
        ("example.com+%7B", "letters, numbers, dots and hyphens"),
        ("192.168.1.5", "not a number"),
        ("bottleship", "with a dot in it"),
        ("", "Enter a web address"),
    ] {
        let answer = site
            .post(
                &mut browser,
                "/admin/caddy/domain",
                &format!("domain={typed}"),
            )
            .await;
        assert_eq!(answer.status, StatusCode::OK, "{typed}");
        assert!(answer.body.contains(words), "{typed}: {}", answer.body);
    }
}

/// Bottleship's own address may be a home name (`bottleship.lan`) for someone
/// who serves it with Caddy's own certificates and a home DNS. It is saved
/// with a warning, not refused, and the same name stays refused for a hosted
/// website, which Caddy would have to get a certificate for.
#[tokio::test]
async fn a_home_name_for_bottleship_is_saved_with_a_warning() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let saved = site
        .post(&mut browser, "/admin/caddy/domain", "domain=Bottleship.LAN")
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    assert_eq!(saved.location(), "/admin/caddy?notice=domain_saved_home");
    let page = site.get(&mut browser, saved.location()).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("only works on your home network"));
    assert!(page.body.contains("Never forward it from your router"));
    // It is what Bottleship's file is written for.
    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    assert!(caddy.snippet().unwrap().contains("\nbottleship.lan {\n"));
    // A public name still gets the plain notice.
    let public = site
        .post(&mut browser, "/admin/caddy/domain", "domain=example.org")
        .await;
    assert_eq!(public.location(), "/admin/caddy?notice=domain_saved");
}

#[tokio::test]
async fn the_domain_cannot_change_while_online() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    turn_on_two_factor(&site, &mut browser).await;
    let Session::TwoStepAdmin(admin) = site
        .auth
        .session_for_token(browser.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a two-step admin");
    };
    site.go_online(&admin).await;
    let from = "192.168.1.20".parse().unwrap();
    assert_eq!(
        site.caddy
            .set_domain(&admin, "other.example", from, now())
            .await
            .unwrap(),
        Err(bottleship::caddy::DomainRefused::WhileOnline)
    );
    // The same domain again is fine (nothing changes).
    assert_eq!(
        site.caddy
            .set_domain(&admin, "example.com", from, now())
            .await
            .unwrap(),
        Ok("example.com".to_string())
    );
}

#[tokio::test]
async fn a_caddyfile_too_long_to_read_whole_is_never_sent() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let mut long = std::fs::read_to_string(&caddy.paths.caddyfile).unwrap();
    long.push_str(&"# padding\n".repeat(120_000));
    std::fs::write(&caddy.paths.caddyfile, long).unwrap();
    let (site, mut browser) = caddy_site(&caddy).await;
    let answer = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert!(
        answer.body.contains("can&#39;t read your Caddyfile")
            || answer.body.contains("can't read your Caddyfile"),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("longer than 1 MB"));
    assert!(caddy.received.lock().unwrap().is_empty());
    assert_eq!(caddy.snippet(), None);
}

// ----- The login gate (step 12) -------------------------------------------------

/// Bottleship online at example.com, Sam (admin) signed in through Caddy with
/// two-factor in `browser`, and Robin, a member, with an account.
async fn gate_site() -> (Site, String, Browser, bottleship::auth::TwoStepAdminSession) {
    let site = Site::with_admin().await;
    let mut home = site.sam().await;
    let (secret, _) = turn_on_two_factor(&site, &mut home).await;
    let Session::TwoStepAdmin(admin) = site
        .auth
        .session_for_token(home.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a two-step admin");
    };
    site.auth
        .create_account(
            &admin.as_admin(),
            "Robin",
            PASSWORD,
            bottleship::auth::Role::Member,
            now(),
        )
        .await
        .unwrap();
    site.go_online(&admin).await;
    let key = site.caddy.proxy_key().await.unwrap().unwrap();
    let mut browser = Browser::default();
    let step = site
        .post(
            &mut browser,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    let pending = hidden_value(&step.body, "pending");
    let code = secret.code_at(now() + 30).unwrap();
    let done = site
        .post(
            &mut browser,
            "/login/code",
            &format!("pending={pending}&code={code}"),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    (site, key, browser, admin)
}

/// The admin starts the check from outside, and a phone opens the link
/// through Caddy from `visitor`. Returns the phone's page.
async fn check_from_outside(site: &Site, key: &str, admin: &mut Browser, visitor: &str) -> Answer {
    let started = site.post(admin, "/admin/caddy/outside-check", "").await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.body);
    let code = started
        .body
        .split("https://example.com/outside-check?code=")
        .nth(1)
        .expect("a link")
        .split('"')
        .next()
        .unwrap()
        .to_string();
    // The QR code says the same link.
    assert!(started.body.contains("<svg"));
    site.raw(
        "127.0.0.1:40000",
        Method::GET,
        &format!("/outside-check?code={code}"),
        &from_caddy(key, &[("x-bottleship-client-ip", visitor)]),
    )
    .await
}

/// Caddy asking Bottleship about a visit to `host`.
async fn ask_gate(
    site: &Site,
    key: &str,
    host: &str,
    visitor: &str,
    cookie: Option<&str>,
) -> Answer {
    let mut headers = vec![
        ("host", host),
        ("x-bottleship-proxy-key", key),
        ("x-bottleship-client-ip", visitor),
        ("x-bottleship-scheme", "https"),
        ("x-forwarded-method", "GET"),
        ("x-forwarded-uri", "/web/index.html?x=1"),
    ];
    if let Some(cookie) = cookie {
        headers.push(("cookie", cookie));
    }
    site.raw(
        "127.0.0.1:40000",
        Method::GET,
        "/.bottleship/gate",
        &headers,
    )
    .await
}

/// The page that moves on by itself (see `gate_continue`): where it goes.
fn moves_on_to(answer: &Answer) -> String {
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let refresh = answer.headers["refresh"].to_str().unwrap();
    let to = refresh
        .strip_prefix("0;url=")
        .unwrap_or_else(|| panic!("{refresh}"))
        .to_string();
    // In the page, `&` is written `&amp;`.
    let href = to.replace('&', "&amp;");
    assert!(
        answer.body.contains(&format!("href=\"{href}\"")),
        "{}",
        answer.body
    );
    assert_eq!(answer.headers["cache-control"], "no-store");
    to
}

/// The app's address starting a ticket for this browser, as Caddy passes
/// `/.bottleship/pass?begin=` on: the browser's value (`name=value`, from the
/// cookie it is given) and where on Bottleship it goes next.
async fn begin_at_app(site: &Site, key: &str, address: &str, query: &str) -> (String, String) {
    let begun = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            &format!("/.bottleship/pass?{query}"),
            &from_caddy(key, &[("host", address)]),
        )
        .await;
    assert_eq!(begun.status, StatusCode::SEE_OTHER, "{}", begun.body);
    let set = begun
        .cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("__Secure-bottleship_bind="))
        .expect("the browser's value")
        .to_string();
    // Only ever sent back to `/.bottleship/pass`, so the app never sees it.
    assert!(set.contains("Path=/.bottleship/pass;"), "{set}");
    assert!(set.contains("HttpOnly") && set.contains("Secure"), "{set}");
    let next = begun
        .location()
        .strip_prefix("https://example.com")
        .unwrap_or_else(|| panic!("{}", begun.location()))
        .to_string();
    assert!(next.starts_with("/gate/continue?bind="), "{next}");
    (set.split(';').next().unwrap().to_string(), next)
}

/// The one-time ticket this browser gets for the app at `address`: from
/// `/gate/continue`, by way of the app's address (which gives the browser
/// its value), and back. Also gives the value's cookie (`name=value`), which
/// the swap needs.
async fn ticket_for(
    site: &Site,
    key: &str,
    browser: &mut Browser,
    address: &str,
) -> (String, String) {
    let onward = site
        .get(
            browser,
            &format!("/gate/continue?to=https%3A%2F%2F{address}%2Fweb%2F"),
        )
        .await;
    // No mark yet: first to the app's address.
    assert_eq!(
        moves_on_to(&onward),
        format!("https://{address}/.bottleship/pass?begin=1&to=/web/")
    );
    let (bind, next) = begin_at_app(site, key, address, "begin=1&to=/web/").await;
    let back = site.get(browser, &next).await;
    let to = moves_on_to(&back);
    let ticket = to
        .strip_prefix(&format!("https://{address}/.bottleship/pass?ticket="))
        .unwrap_or_else(|| panic!("{to}"))
        .to_string();
    (ticket, bind)
}

/// The app's address swapping a ticket, as Caddy passes `/.bottleship/pass` on,
/// from a browser with this value's cookie (`name=value`, or none: "").
async fn swap_ticket(site: &Site, key: &str, address: &str, ticket: &str, bind: &str) -> Answer {
    let mut extra = vec![("host", address)];
    if !bind.is_empty() {
        extra.push(("cookie", bind));
    }
    site.raw(
        "127.0.0.1:40000",
        Method::GET,
        &format!("/.bottleship/pass?ticket={ticket}"),
        &from_caddy(key, &extra),
    )
    .await
}

/// A failed swap goes back to Bottleship for a ticket of the visitor's own
/// (2026-11-13: no dead end), and gives no pass.
fn sent_back_to_bottleship(answer: &Answer) {
    assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
    assert!(
        answer
            .location()
            .starts_with("https://example.com/gate/continue?bind="),
        "{}",
        answer.location()
    );
    assert!(
        !answer
            .cookies()
            .iter()
            .any(|cookie| cookie.starts_with("__Host-bottleship_app_pass=")),
        "no pass"
    );
}

/// The pass for the app at `address` this browser gets (`name=value`).
async fn app_pass_of(site: &Site, key: &str, browser: &mut Browser, address: &str) -> String {
    let (ticket, bind) = ticket_for(site, key, browser, address).await;
    let swapped = swap_ticket(site, key, address, &ticket, &bind).await;
    assert_eq!(swapped.status, StatusCode::SEE_OTHER, "{}", swapped.body);
    // Back to where the visitor was going in the app.
    assert_eq!(swapped.location(), "/web/");
    let set = swapped
        .cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("__Host-bottleship_app_pass="))
        .expect("an app pass")
        .to_string();
    // Only this app's address gets it back: no Domain.
    assert!(!set.contains("Domain"), "{set}");
    assert!(set.contains("HttpOnly") && set.contains("Secure"), "{set}");
    set.split(';').next().unwrap().to_string()
}

#[tokio::test]
async fn a_gated_app_on_a_second_site_opens_after_signing_in() {
    // #181: `/gate/continue` finds the app on whichever site has its
    // address, as the gate did, not only among the main site's apps.
    let (site, key, mut sam, _) = gate_site().await;
    let made = site
        .post(&mut sam, "/admin/sites/new", "name=Two&domain=two.org")
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    let two = made
        .location()
        .trim_start_matches("/admin/site?site=")
        .trim_end_matches("&notice=added")
        .to_string();
    let added = site
        .post(
            &mut sam,
            &format!("/admin/pages/subdomains/app/add?site={two}"),
            "name=Jellyfin&address=tv.two.org&upstream=localhost%3A8096&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let pass = app_pass_of(&site, &key, &mut sam, "tv.two.org").await;
    let answer = ask_gate(&site, &key, "tv.two.org", "203.0.113.9", Some(&pass)).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.headers["x-bottleship-user"], "Sam");
}

#[tokio::test]
async fn one_sign_in_opens_every_app_it_may_and_strangers_are_sent_to_sign_in() {
    let (site, key, mut sam, _) = gate_site().await;
    for (name, address) in [
        ("Jellyfin", "tv.example.com"),
        ("Sonarr", "sonarr.example.com"),
    ] {
        let added = site
            .post(
                &mut sam,
                "/admin/pages/subdomains/app/add",
                &format!(
                    "name={name}&address={address}&upstream=localhost%3A8096&access=signed_in"
                ),
            )
            .await;
        assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    }

    // A stranger: sent to Bottleship's sign-in, then back to the page they asked for.
    let stranger = ask_gate(&site, &key, "tv.example.com", "203.0.113.9", None).await;
    assert_eq!(stranger.status, StatusCode::FOUND);
    assert_eq!(
        stranger.location(),
        "https://example.com/gate/continue?to=https%3A//tv.example.com/web/index.html%3Fx%3D1"
    );

    // Sam's sign-in gets each app its own pass, which names Sam for the app.
    let tv = app_pass_of(&site, &key, &mut sam, "tv.example.com").await;
    let sonarr = app_pass_of(&site, &key, &mut sam, "sonarr.example.com").await;
    for (address, pass) in [("tv.example.com", &tv), ("sonarr.example.com", &sonarr)] {
        let answer = ask_gate(&site, &key, address, "203.0.113.9", Some(pass)).await;
        assert_eq!(answer.status, StatusCode::OK, "{address}: {}", answer.body);
        assert_eq!(answer.headers["x-bottleship-user"], "Sam");
        // Signed for this app (step 28), checkable with the public key.
        let signature = answer.headers["x-bottleship-user-signature"]
            .to_str()
            .unwrap()
            .to_string();
        let public = site
            .raw(
                "127.0.0.1:40000",
                Method::GET,
                "/.well-known/bottleship-user-key",
                &[
                    ("host", "example.com"),
                    ("x-bottleship-proxy-key", key.as_str()),
                    ("x-bottleship-client-ip", "203.0.113.9"),
                    ("x-bottleship-scheme", "https"),
                ],
            )
            .await;
        let public = public
            .body
            .trim()
            .strip_prefix("ed25519 ")
            .unwrap()
            .to_string();
        assert_eq!(
            bottleship::auth::identity::verify(&public, "Sam", address, &signature, now()),
            Ok(())
        );
        assert_eq!(
            bottleship::auth::identity::verify(&public, "Robin", address, &signature, now()),
            Err(bottleship::auth::identity::BadSignature::Forged)
        );
    }
    // A pass opens only its own app: Jellyfin's pass, sent to Sonarr (or
    // copied by Jellyfin), is a stranger's.
    let copied = ask_gate(&site, &key, "sonarr.example.com", "203.0.113.9", Some(&tv)).await;
    assert_eq!(copied.status, StatusCode::FOUND);

    // An address Bottleship doesn't know: the same trip to sign in as a stranger.
    let unknown = ask_gate(&site, &key, "other.example.com", "203.0.113.9", Some(&tv)).await;
    assert_eq!(unknown.status, StatusCode::FOUND);

    // A pass never opens Bottleship's own pages.
    let sneaky = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/admin",
            &from_caddy(&key, &[("cookie", tv.as_str())]),
        )
        .await;
    assert_eq!(sneaky.status, StatusCode::UNAUTHORIZED);

    // A ticket works once, and only at its own app's address. A failed
    // swap sends the visitor back through Bottleship, never to a dead end.
    let (ticket, bind) = ticket_for(&site, &key, &mut sam, "tv.example.com").await;
    sent_back_to_bottleship(&swap_ticket(&site, &key, "sonarr.example.com", &ticket, &bind).await);
    let (ticket, bind) = ticket_for(&site, &key, &mut sam, "tv.example.com").await;
    assert_eq!(
        swap_ticket(&site, &key, "tv.example.com", &ticket, &bind)
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    sent_back_to_bottleship(&swap_ticket(&site, &key, "tv.example.com", &ticket, &bind).await);
    // Not through Caddy: no pass.
    let (ticket, _) = ticket_for(&site, &key, &mut sam, "tv.example.com").await;
    let direct = site
        .raw(
            "203.0.113.9:40000",
            Method::GET,
            &format!("/.bottleship/pass?ticket={ticket}"),
            &[("host", "tv.example.com")],
        )
        .await;
    assert_ne!(direct.status, StatusCode::SEE_OTHER);
    assert!(direct.cookies().is_empty());

    // Only a gated app's address, over https.
    let elsewhere = site
        .get(&mut sam, "/gate/continue?to=https%3A%2F%2Fevil.example%2F")
        .await;
    assert_eq!(elsewhere.location(), "/");
    // A script on another site can't fetch a ticket in the background.
    let quietly = site
        .send(
            &mut sam,
            Method::GET,
            "/gate/continue?to=https%3A%2F%2Ftv.example.com%2F",
            &[("sec-fetch-mode", "cors")],
            String::new(),
        )
        .await;
    assert!(!quietly.body.contains("ticket="));

    // Signing out of Bottleship shuts every app.
    let out = site.post(&mut sam, "/logout", "").await;
    assert_eq!(out.status, StatusCode::SEE_OTHER, "{}", out.body);
    for (address, pass) in [("tv.example.com", &tv), ("sonarr.example.com", &sonarr)] {
        let after = ask_gate(&site, &key, address, "203.0.113.9", Some(pass)).await;
        assert_eq!(after.status, StatusCode::FOUND);
    }
}

#[tokio::test]
async fn a_phone_app_with_the_apps_own_api_key_gets_in() {
    let (site, key, mut sam, _) = gate_site().await;
    const SONARR_KEY: &str = "d722ed44963a4b48acae7034e5e1beff";
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            &format!(
                "name=Sonarr&address=sonarr.example.com&upstream=localhost%3A8989&access=admins&api_key={SONARR_KEY}"
            ),
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let list = site.get(&mut sam, "/admin/pages/subdomains").await;
    assert!(
        list.body.contains("Phone apps with its API key"),
        "{}",
        list.body
    );
    assert!(!list.body.contains(SONARR_KEY));
    let id = 1; // the first app on a fresh site
    let edit = site
        .get(&mut sam, &format!("/admin/pages/subdomains/app?id={id}"))
        .await;
    assert!(edit.body.contains("A key is saved"), "{}", edit.body);
    assert!(!edit.body.contains(SONARR_KEY));

    let ask = |extra: &'static [(&'static str, &'static str)]| {
        let site = &site;
        let key = key.clone();
        async move {
            let mut headers = vec![
                ("host", "sonarr.example.com"),
                ("x-bottleship-proxy-key", key.as_str()),
                ("x-bottleship-client-ip", "203.0.113.9"),
                ("x-bottleship-scheme", "https"),
                ("x-forwarded-method", "GET"),
                ("x-forwarded-uri", "/api/v3/system/status"),
            ];
            headers.extend_from_slice(extra);
            site.raw(
                "127.0.0.1:40000",
                Method::GET,
                "/.bottleship/gate",
                &headers,
            )
            .await
        }
    };
    // nzb360 with Sonarr's key: in, as nobody.
    let phone = ask(&[("x-api-key", SONARR_KEY)]).await;
    assert_eq!(phone.status, StatusCode::OK, "{}", phone.body);
    assert!(phone.headers.get("x-bottleship-user").is_none());
    // Without it, or with a wrong one: Bottleship's sign-in, never the app.
    for extra in [
        &[][..],
        &[("x-api-key", "0000000000000000000000000000beef")][..],
    ] {
        let answer = ask(extra).await;
        assert_eq!(answer.status, StatusCode::FOUND);
        assert!(
            answer
                .location()
                .starts_with("https://example.com/gate/continue")
        );
    }
    // The key in the web address is off by default (#197): it would end up
    // in logs and browser history.
    let feed = format!("/feed/v3/calendar/Sonarr.ics?apikey={SONARR_KEY}");
    let in_address = [("x-forwarded-uri", feed.as_str())];
    let ask_in_address = || {
        let site = &site;
        let key = key.clone();
        async move {
            site.raw(
                "127.0.0.1:40000",
                Method::GET,
                "/.bottleship/gate",
                &[
                    ("host", "sonarr.example.com"),
                    ("x-bottleship-proxy-key", key.as_str()),
                    ("x-bottleship-client-ip", "203.0.113.9"),
                    ("x-bottleship-scheme", "https"),
                    ("x-forwarded-method", "GET"),
                    in_address[0],
                ],
            )
            .await
        }
    };
    assert_eq!(ask_in_address().await.status, StatusCode::FOUND);
    let edit = site
        .get(&mut sam, &format!("/admin/pages/subdomains/app?id={id}"))
        .await;
    assert!(
        edit.body.contains("name=\"key_in_address\""),
        "{}",
        edit.body
    );
    // Turned on for this app, it lets the feed in (the saved key is kept).
    let turned_on = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app",
            &format!("id={id}&name=Sonarr&address=sonarr.example.com&upstream=localhost%3A8989&access=admins&key_in_address=1"),
        )
        .await;
    assert_eq!(
        turned_on.status,
        StatusCode::SEE_OTHER,
        "{}",
        turned_on.body
    );
    assert_eq!(ask_in_address().await.status, StatusCode::OK);

    // A guessed address Bottleship doesn't know: the same trip to sign in.
    let guessed = ask_gate(&site, &key, "guess.example.com", "203.0.113.9", None).await;
    assert_eq!(guessed.status, StatusCode::FOUND);
    assert!(
        guessed
            .location()
            .starts_with("https://example.com/gate/continue")
    );

    // Forgetting the key closes the door again.
    let forgot = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app",
            &format!("id={id}&name=Sonarr&address=sonarr.example.com&upstream=localhost%3A8989&access=admins&forget_api_key=1"),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::SEE_OTHER, "{}", forgot.body);
    let phone = ask(&[("x-api-key", SONARR_KEY)]).await;
    assert_eq!(phone.status, StatusCode::FOUND);
}

/// An app in maintenance (or the whole site) answers 503 "Back soon" to
/// everyone but admins (step 22, f16); entering an app is counted once a
/// day for each visitor (f17).
#[tokio::test]
async fn an_app_in_maintenance_says_back_soon_to_users_and_lets_admins_through() {
    let (site, key, mut sam, _) = gate_site().await;
    let address = "tv.example.com";
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Jellyfin&address=tv.example.com&upstream=localhost%3A8096&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);

    let mut robin = Browser::default();
    site.post(
        &mut robin,
        "/login",
        &format!("username=Robin&password={}", encoded(PASSWORD)),
    )
    .await;
    let chosen = site
        .post(
            &mut robin,
            "/account/password",
            &format!(
                "current_password={}&new_password=robins+own+password&new_password_again=robins+own+password",
                encoded(PASSWORD)
            ),
        )
        .await;
    assert_eq!(chosen.status, StatusCode::SEE_OTHER, "{}", chosen.body);
    let sams_pass = app_pass_of(&site, &key, &mut sam, address).await;
    let robins_pass = app_pass_of(&site, &key, &mut robin, address).await;
    // Both members have said Yes to being counted.
    let ids = site
        .db
        .read(|db| {
            db.prepare("SELECT id FROM accounts")?
                .query_map([], |row| row.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap();
    site.visits.load_counted(ids);
    for pass in [&sams_pass, &robins_pass] {
        let open = ask_gate(&site, &key, address, "203.0.113.9", Some(pass)).await;
        assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    }
    // Many requests, two visitors: counted as one entry each.
    for _ in 0..5 {
        ask_gate(&site, &key, address, "203.0.113.9", Some(&sams_pass)).await;
    }

    // Switched on for the app: Robin gets "Back soon" (503, with the
    // message and Retry-After), Sam goes through, a stranger still goes to
    // sign in first.
    let on = site
        .post(
            &mut sam,
            "/admin/maintenance",
            &format!(
                "place=app%3A1&message=Updating+Jellyfin&until={}",
                later_for_form(3600)
            ),
        )
        .await;
    assert_eq!(on.location(), "/admin/maintenance?notice=on", "{}", on.body);
    let shut = ask_gate(&site, &key, address, "203.0.113.9", Some(&robins_pass)).await;
    assert_eq!(
        shut.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        shut.body
    );
    assert!(shut.body.contains("Updating Jellyfin"));
    assert!(shut.body.contains("Back soon"));
    assert!(shut.headers.contains_key("retry-after"));
    assert!(shut.headers.get("x-bottleship-user").is_none());
    let through = ask_gate(&site, &key, address, "203.0.113.9", Some(&sams_pass)).await;
    assert_eq!(through.status, StatusCode::OK);
    assert_eq!(through.headers["x-bottleship-user"], "Sam");
    let stranger = ask_gate(&site, &key, address, "203.0.113.9", None).await;
    assert_eq!(stranger.status, StatusCode::FOUND);

    // Off for the app, then the whole site: the same.
    site.post(&mut sam, "/admin/maintenance/off", "place=app%3A1")
        .await;
    let open = ask_gate(&site, &key, address, "203.0.113.9", Some(&robins_pass)).await;
    assert_eq!(open.status, StatusCode::OK);
    let whole = site
        .post(&mut sam, "/admin/maintenance/site", "site_message=Moving")
        .await;
    assert_eq!(
        whole.location(),
        "/admin/maintenance?notice=on",
        "{}",
        whole.body
    );
    let shut = ask_gate(&site, &key, address, "203.0.113.9", Some(&robins_pass)).await;
    assert_eq!(shut.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(shut.body.contains("Moving"));
    // For nginx, whose auth_request only passes 401 and 403, the page
    // comes with 403.
    let mut nginx = vec![
        ("host", address),
        ("x-bottleship-proxy-key", key.as_str()),
        ("x-bottleship-client-ip", "203.0.113.9"),
        ("x-bottleship-scheme", "https"),
        ("x-bottleship-proxy", "nginx"),
        ("x-forwarded-method", "GET"),
        ("x-forwarded-uri", "/"),
    ];
    nginx.push(("cookie", robins_pass.as_str()));
    let nginx_answer = site
        .raw("127.0.0.1:40000", Method::GET, "/.bottleship/gate", &nginx)
        .await;
    assert_eq!(nginx_answer.status, StatusCode::FORBIDDEN);
    assert!(nginx_answer.body.contains("Back soon"));
    assert_eq!(
        ask_gate(&site, &key, address, "203.0.113.9", Some(&sams_pass))
            .await
            .status,
        StatusCode::OK
    );
    site.post(&mut sam, "/admin/maintenance/off", "place=site")
        .await;

    // Only the two entries were counted (Sam's and Robin's), not the
    // seven requests; the home-screen files and the refused ones aren't.
    let visits = site.get(&mut sam, "/admin/visits").await;
    assert_eq!(visits.status, StatusCode::OK, "{}", visits.body);
    assert!(
        visits.body.contains("App tv.example.com")
            && visits
                .body
                .contains("<span class=\"visit-number\">2</span>")
            && visits
                .body
                .contains("fp=app%3Atv.example.com&amp;fq=%2F\">/</a></th><td>2</td>"),
        "{}",
        visits.body
    );
}

/// A time `seconds` from now as a date box sends it (UTC, the default).
fn later_for_form(seconds: i64) -> String {
    let moment = jiff::Timestamp::from_second(now() + seconds).unwrap();
    jiff::fmt::strtime::format("%Y-%m-%dT%H%%3A%M", moment).unwrap()
}

#[tokio::test]
async fn an_app_open_to_everyone_needs_a_second_yes() {
    let (site, _key, mut sam, _) = gate_site().await;
    let form = "name=Router&address=router.example.com&upstream=192.168.1.1%3A80&access=everyone";
    // Without confirming: a warning, and nothing saved.
    let warned = site
        .post(&mut sam, "/admin/pages/subdomains/app/add", form)
        .await;
    assert_eq!(warned.status, StatusCode::OK, "{}", warned.body);
    assert!(
        warned.body.contains("Only its own login protects it"),
        "{}",
        warned.body
    );
    assert!(warned.body.contains("name=\"open_ok\" value=\"1\""));
    assert!(warned.body.contains("value=\"router.example.com\""));
    let list = site.get(&mut sam, "/admin/pages/subdomains").await;
    assert!(
        !list.body.contains("router.example.com</code>"),
        "{}",
        list.body
    );
    // With the second yes: saved, and marked in the table.
    let saved = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            &format!("{form}&open_ok=1"),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    let list = site.get(&mut sam, "/admin/pages/subdomains").await;
    assert!(list.body.contains("router.example.com"));
    assert!(
        list.body.contains("only its own login protects it"),
        "{}",
        list.body
    );
    // A gated app gets no warning and no marker.
    let gated = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Sonarr&address=sonarr.example.com&upstream=localhost%3A8989&access=signed_in",
        )
        .await;
    assert_eq!(gated.status, StatusCode::SEE_OTHER, "{}", gated.body);
    let list = site.get(&mut sam, "/admin/pages/subdomains").await;
    assert_eq!(
        list.body.matches("only its own login protects it").count(),
        1
    );
    // Renaming the app that is already open: saved at once, no second warning.
    let renamed = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app",
            "id=1&name=Home+router&address=router.example.com&upstream=192.168.1.1%3A80&access=everyone",
        )
        .await;
    assert_eq!(renamed.status, StatusCode::SEE_OTHER, "{}", renamed.body);
    let list = site.get(&mut sam, "/admin/pages/subdomains").await;
    assert!(list.body.contains("Home router"), "{}", list.body);
}

/// 2026-11-13: no online action without two-factor, Co-Admins included.
/// What an app points at goes into the proxy's settings, so an admin signed
/// in with only a password can look at the apps but not change them.
#[tokio::test]
async fn changing_apps_needs_an_admin_signed_in_with_two_factor() {
    let site = Site::with_admin().await;
    let mut sam = site.sam().await;
    let list = site
        .get(&mut sam, "/admin/pages/subdomains/new?kind=app")
        .await;
    assert_eq!(list.status, StatusCode::OK);
    assert!(
        list.body
            .contains("Only an admin who signed in with two-factor can add"),
        "{}",
        list.body
    );
    let refused = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Caddy&address=caddy.example.com&upstream=localhost%3A2019&access=signed_in",
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    let after = site.get(&mut sam, "/admin/pages/subdomains").await;
    assert!(
        !after.body.contains("caddy.example.com"),
        "nothing was added"
    );
    for (path, form) in [
        ("/admin/pages/subdomains/app", "id=1&name=x"),
        ("/admin/pages/subdomains/app/delete", "id=1"),
    ] {
        let refused = site.post(&mut sam, path, form).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }
}

/// Traefik names the app in `X-Forwarded-Host`. If a visitor's own copy of
/// that header got through beside Traefik's, the gate must not pick one and
/// judge the visit by it: a visitor could name an app open to everyone while
/// visiting a gated one.
#[tokio::test]
async fn the_gate_refuses_two_app_addresses_from_traefik() {
    let (site, key, mut sam, _) = gate_site().await;
    for form in [
        "name=Router&address=router.example.com&upstream=192.168.1.1%3A80&access=everyone&open_ok=1",
        "name=Sonarr&address=sonarr.example.com&upstream=localhost%3A8989&access=signed_in",
    ] {
        let saved = site
            .post(&mut sam, "/admin/pages/subdomains/app/add", form)
            .await;
        assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    }
    let ask = |hosts: &'static [&'static str]| {
        let site = &site;
        let key = &key;
        async move {
            let mut headers = vec![
                ("host", "example.com"),
                ("x-bottleship-proxy-key", key.as_str()),
                ("x-bottleship-proxy", "traefik"),
                ("cookie", "__Host-bottleship_app_pass=00ff; theirs=1"),
                ("x-real-ip", "203.0.113.9"),
                ("x-forwarded-proto", "https"),
                ("x-forwarded-method", "GET"),
                ("x-forwarded-uri", "/"),
            ];
            for host in hosts {
                headers.push(("x-forwarded-host", host));
            }
            site.raw(
                "127.0.0.1:40000",
                Method::GET,
                "/.bottleship/gate",
                &headers,
            )
            .await
        }
    };
    // One address each: the open app lets a stranger in, the gated one doesn't.
    let open = ask(&["router.example.com"]).await;
    assert_eq!(open.status, StatusCode::OK);
    // Traefik gives the app these cookies instead of the visitor's.
    assert_eq!(
        open.headers
            .get("cookie")
            .and_then(|kept| kept.to_str().ok()),
        Some("theirs=1")
    );
    assert_ne!(ask(&["sonarr.example.com"]).await.status, StatusCode::OK);
    // Both at once, the visitor's first: refused, not judged as the open app.
    let both = ask(&["router.example.com", "sonarr.example.com"]).await;
    assert_ne!(both.status, StatusCode::OK, "{}", both.body);
}

/// A sign-in link for an app only works in the browser that asked for it.
/// Sent to someone else, it would make them use the app as the sender
/// (security review, 2026-11-13; fix it). They are sent through Bottleship for
/// a link of their own instead.
#[tokio::test]
async fn an_app_sign_in_link_only_works_in_the_browser_that_asked_for_it() {
    let (site, key, mut sam, _) = gate_site().await;
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Sonarr&address=sonarr.example.com&upstream=localhost%3A8989&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let address = "sonarr.example.com";

    // Opened in a browser with no value at all: given one, and back once to
    // show it kept it; then on through Bottleship.
    let (ticket, _) = ticket_for(&site, &key, &mut sam, address).await;
    let probe = swap_ticket(&site, &key, address, &ticket, "").await;
    assert_eq!(probe.status, StatusCode::SEE_OTHER, "{}", probe.body);
    assert_eq!(probe.location(), "/.bottleship/pass?probe=1");
    let kept = probe
        .cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("__Secure-bottleship_bind="))
        .expect("a value for the browser")
        .split(';')
        .next()
        .unwrap()
        .to_string();
    assert!(
        !probe
            .cookies()
            .iter()
            .any(|cookie| cookie.starts_with("__Host-bottleship_app_pass=")),
        "no pass"
    );
    let onward = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/.bottleship/pass?probe=1",
            &from_caddy(&key, &[("host", address), ("cookie", &kept)]),
        )
        .await;
    sent_back_to_bottleship(&onward);
    // A browser that blocks the cookie is told so, instead of being sent
    // round for ever (dev-box, 2026-11-14).
    let told = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/.bottleship/pass?probe=1",
            &from_caddy(&key, &[("host", address)]),
        )
        .await;
    assert_eq!(told.status, StatusCode::FORBIDDEN, "{}", told.body);
    assert!(told.body.contains("blocked Bottleship"), "{}", told.body);
    // Opened in a browser with a value of its own.
    let (ticket, _) = ticket_for(&site, &key, &mut sam, address).await;
    let (robins, _) = begin_at_app(&site, &key, address, "begin=1&to=/").await;
    sent_back_to_bottleship(&swap_ticket(&site, &key, address, &ticket, &robins).await);
    // In Sam's own browser it works.
    let (ticket, sams) = ticket_for(&site, &key, &mut sam, address).await;
    let swapped = swap_ticket(&site, &key, address, &ticket, &sams).await;
    assert!(
        swapped
            .cookies()
            .iter()
            .any(|cookie| cookie.starts_with("__Host-bottleship_app_pass=")),
        "{:?}",
        swapped.cookies()
    );

    // Signed out, the mark is kept through Bottleship's sign-in.
    let mut stranger = Browser::default();
    let (_, next) = begin_at_app(&site, &key, address, "begin=1&to=/").await;
    let to_sign_in = site.get(&mut stranger, &next).await;
    assert!(
        to_sign_in.location().starts_with("/login?next=") && to_sign_in.location().contains("bind"),
        "{}",
        to_sign_in.location()
    );
}

/// A one-time link that comes back after it was used cancels the pass it
/// gave: it may have been copied (2026-11-14: best practice;
/// OAuth's rule for one-time codes, RFC 6749 4.1.2).
#[tokio::test]
async fn an_app_sign_in_link_used_twice_cancels_the_pass_it_gave() {
    let (site, key, mut sam, _) = gate_site().await;
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Sonarr&address=sonarr.example.com&upstream=localhost%3A8989&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let address = "sonarr.example.com";

    let (ticket, bind) = ticket_for(&site, &key, &mut sam, address).await;
    let swapped = swap_ticket(&site, &key, address, &ticket, &bind).await;
    let pass = swapped
        .cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("__Host-bottleship_app_pass="))
        .expect("an app pass")
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let inside = ask_gate(&site, &key, address, "203.0.113.9", Some(&pass)).await;
    assert_eq!(inside.status, StatusCode::OK, "{}", inside.body);

    // The same link again, even from the same browser: no new pass, back
    // through Bottleship, and the first pass stops working.
    sent_back_to_bottleship(&swap_ticket(&site, &key, address, &ticket, &bind).await);
    let after = ask_gate(&site, &key, address, "203.0.113.9", Some(&pass)).await;
    assert_eq!(after.status, StatusCode::FOUND, "{}", after.body);

    // A fresh link still works: going back through Bottleship gets the visitor in.
    let fresh = app_pass_of(&site, &key, &mut sam, address).await;
    let again = ask_gate(&site, &key, address, "203.0.113.9", Some(&fresh)).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
}

#[tokio::test]
async fn the_gate_follows_who_may_open_each_app_and_home_only() {
    let (site, key, mut sam, _) = gate_site().await;
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Admin+tools&address=tools.example.com&upstream=localhost%3A9000&access=admins",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    site.post(&mut sam, "/admin/pages/subdomains/app/add", "name=Router&address=router.example.com&upstream=192.168.1.1%3A80&access=everyone&home_only=1&open_ok=1")
        .await;

    // Robin signs in through Caddy (members need no two-factor).
    let mut robin = Browser::default();
    let signed = site
        .post(
            &mut robin,
            "/login",
            &format!("username=Robin&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(signed.status, StatusCode::SEE_OTHER, "{}", signed.body);
    let page = site.get(&mut robin, "/account").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    // An account an admin made chooses its own password first.
    let chosen = site
        .post(
            &mut robin,
            "/account/password",
            &format!(
                "current_password={}&new_password=robins+own+password&new_password_again=robins+own+password",
                encoded(PASSWORD)
            ),
        )
        .await;
    assert_eq!(chosen.status, StatusCode::SEE_OTHER, "{}", chosen.body);
    // Not allowed: told so at Bottleship's address, with no ticket (sending Robin
    // back would only bring Robin here again).
    let refused = site
        .get(
            &mut robin,
            "/gate/continue?to=https%3A%2F%2Ftools.example.com%2F",
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert!(
        refused.body.contains("doesn't have access"),
        "{}",
        refused.body
    );
    assert!(!refused.body.contains("ticket="));

    // Home only: refused from outside even for the admin, open at home.
    let away = site
        .get(
            &mut sam,
            "/gate/continue?to=https%3A%2F%2Frouter.example.com%2F",
        )
        .await;
    assert_eq!(away.status, StatusCode::FORBIDDEN, "{}", away.body);
    assert!(away.body.contains("home network"));
    let away = ask_gate(&site, &key, "router.example.com", "203.0.113.9", None).await;
    assert_eq!(away.status, StatusCode::FORBIDDEN);
    assert!(away.body.contains("home network"));
    // A home address through Caddy only counts once the check from outside
    // passed: until then, home-only stays shut (it could be anyone).
    let home = ask_gate(&site, &key, "router.example.com", "192.168.1.30", None).await;
    assert_eq!(home.status, StatusCode::FORBIDDEN);
    let phone = check_from_outside(&site, &key, &mut sam, "203.0.113.50").await;
    assert!(
        phone.body.contains("from outside your home network"),
        "{}",
        phone.body
    );
    let home = ask_gate(&site, &key, "router.example.com", "192.168.1.30", None).await;
    assert_eq!(home.status, StatusCode::OK);
    let away = ask_gate(&site, &key, "router.example.com", "203.0.113.9", None).await;
    assert_eq!(away.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn home_addresses_count_only_while_the_proxy_can_tell_home_from_outside() {
    let (site, key, mut sam, _) = gate_site().await;
    site.post(&mut sam, "/admin/pages/subdomains/app/add", "name=Router&address=router.example.com&upstream=192.168.1.1%3A80&access=everyone&home_only=1&open_ok=1")
        .await;
    let page = site.get(&mut sam, "/admin/caddy?tab=home").await;
    assert!(page.body.contains("Not checked yet"), "{}", page.body);

    // The check from outside arrives with a home address (the proxy hides
    // real addresses, or the phone was on Wi-Fi): not trusted.
    let phone = check_from_outside(&site, &key, &mut sam, "192.168.1.1").await;
    assert!(
        phone.body.contains("home-network address"),
        "{}",
        phone.body
    );
    let home = ask_gate(&site, &key, "router.example.com", "192.168.1.30", None).await;
    assert_eq!(home.status, StatusCode::FORBIDDEN);
    let page = site.get(&mut sam, "/admin/caddy?tab=home").await;
    assert!(
        page.body.contains("can't tell home from outside"),
        "{}",
        page.body
    );
    // The page lists what came through the proxy, the router address marked.
    assert!(page.body.contains("<code>192.168.1.1</code>"));

    // A link works once.
    let started = site.post(&mut sam, "/admin/caddy/outside-check", "").await;
    let link = started
        .body
        .split("https://example.com")
        .find(|part| part.starts_with("/outside-check?code="))
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    let first = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            &link,
            &from_caddy(&key, &[]),
        )
        .await;
    assert!(
        first.body.contains("from outside your home network"),
        "{}",
        first.body
    );
    let again = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            &link,
            &from_caddy(&key, &[]),
        )
        .await;
    assert!(again.body.contains("doesn't work"), "{}", again.body);
    // Not through the proxy: worthless, and changes nothing.
    let direct = site
        .raw(
            "192.168.1.30:40000",
            Method::GET,
            "/outside-check?code=00",
            &[("host", "example.com")],
        )
        .await;
    assert!(!direct.body.contains("from outside your home network"));

    // Trusted now. Turn on admin pages from home only.
    let saved = site
        .post(
            &mut sam,
            "/admin/caddy/admin-home-only",
            "admin_home_only=1",
        )
        .await;
    assert_eq!(saved.location(), "/admin/caddy?notice=admin_home_only");
    let home = ask_gate(&site, &key, "router.example.com", "192.168.1.30", None).await;
    assert_eq!(home.status, StatusCode::OK);

    // Then the proxy reports its own address as a visitor's: trust is
    // withdrawn at once, and admin-pages-from-home-only switched off, so it
    // can't lock the admins out of the page that restores trust.
    let itself = site
        .raw(
            "172.18.0.3:40000",
            Method::GET,
            "/healthz",
            &from_caddy(&key, &[("x-bottleship-client-ip", "172.18.0.3")]),
        )
        .await;
    assert_ne!(itself.status, StatusCode::BAD_REQUEST);
    let home = ask_gate(&site, &key, "router.example.com", "192.168.1.30", None).await;
    assert_eq!(home.status, StatusCode::FORBIDDEN);
    let page = site.get(&mut sam, "/admin/caddy?tab=home").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains("reported its own address"),
        "{}",
        page.body
    );
    assert!(
        !page
            .body
            .contains("name=\"admin_home_only\" value=\"1\" checked")
    );
}

#[tokio::test]
async fn the_gate_stays_shut_unless_asked_by_caddy_while_online() {
    let (site, key, mut sam, _) = gate_site().await;
    site.post(
        &mut sam,
        "/admin/pages/subdomains/app/add",
        "name=Jellyfin&address=tv.example.com&upstream=localhost%3A8096&access=everyone",
    )
    .await;
    // Straight to Bottleship, not through Caddy: no.
    let direct = site
        .raw(
            "192.168.1.20:50000",
            Method::GET,
            "/.bottleship/gate",
            &[("host", "tv.example.com")],
        )
        .await;
    assert_eq!(direct.status, StatusCode::FORBIDDEN);
    // Back in home-network mode: every app is shut, even one open to all.
    #[allow(clippy::disallowed_methods)]
    site.auth
        .go_home_network_from_server_shell(now())
        .await
        .unwrap();
    let home_mode = ask_gate(&site, &key, "tv.example.com", "203.0.113.9", None).await;
    assert_eq!(home_mode.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn admin_pages_can_be_kept_to_the_home_network() {
    let (site, key, mut sam, _) = gate_site().await;
    // Not before the check from outside has passed.
    let refused = site
        .post(
            &mut sam,
            "/admin/caddy/admin-home-only",
            "admin_home_only=1",
        )
        .await;
    assert_eq!(
        refused.location(),
        "/admin/caddy?notice=check_outside_first"
    );
    check_from_outside(&site, &key, &mut sam, "203.0.113.50").await;
    let saved = site
        .post(
            &mut sam,
            "/admin/caddy/admin-home-only",
            "admin_home_only=1",
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    let cookie = sam.cookie.clone().unwrap();
    // From outside (as Caddy reports it): refused, even with a forged
    // "I'm at home" header, which Caddy would have replaced anyway.
    let away = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/admin",
            &from_caddy(
                &key,
                &[
                    ("cookie", cookie.as_str()),
                    ("x-forwarded-for", "192.168.1.5"),
                    ("x-real-ip", "192.168.1.5"),
                ],
            ),
        )
        .await;
    assert_eq!(away.status, StatusCode::FORBIDDEN);
    assert!(away.body.contains("home network"));
    // The admins' views outside /admin too (#390).
    for path in [
        "/machines",
        "/machines/one?id=x",
        "/machines/usage",
        "/containers",
    ] {
        let away = site
            .raw(
                "127.0.0.1:40000",
                Method::GET,
                path,
                &from_caddy(&key, &[("cookie", cookie.as_str())]),
            )
            .await;
        assert_eq!(away.status, StatusCode::FORBIDDEN, "{path}");
    }
    // At home (Caddy reports a home address): open.
    let home = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/admin",
            &from_caddy(
                &key,
                &[
                    ("cookie", cookie.as_str()),
                    ("x-bottleship-client-ip", "192.168.1.5"),
                ],
            ),
        )
        .await;
    assert_eq!(home.status, StatusCode::OK, "{}", home.body);
    // Pages that aren't admin pages still open from outside. An admin's own
    // look is set there then, as Settings doesn't open; at home it is a link.
    let form = "action=\"/account/look\"";
    let link = "href=\"/admin/settings#look-heading\"";
    let away = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/account",
            &from_caddy(&key, &[("cookie", cookie.as_str())]),
        )
        .await;
    assert_eq!(away.status, StatusCode::OK);
    assert!(away.body.contains(form), "{}", away.body);
    assert!(!away.body.contains(link), "{}", away.body);
    let home = site
        .raw(
            "127.0.0.1:40000",
            Method::GET,
            "/account",
            &from_caddy(
                &key,
                &[
                    ("cookie", cookie.as_str()),
                    ("x-bottleship-client-ip", "192.168.1.5"),
                ],
            ),
        )
        .await;
    assert!(home.body.contains(link), "{}", home.body);
    assert!(!home.body.contains(form), "{}", home.body);
}

/// Bottleship's own script tags: `static/shell.js`, which only makes the top
/// bar's buttons instant, `static/arrive.js`, which passes a press on while a
/// page comes in, and the files of Default's globe behind a signed-in page.
/// Tests that look for scripts written by a visitor take exactly these out
/// first, once each. Any other `<script` still fails them.
fn without_shell_script(html: &str) -> String {
    let own = std::iter::once("/static/shell.js").chain(bottleship::web::assets::GLOBE_SCRIPTS);
    let html = html.replacen("<script src=\"/static/arrive.js\"></script>", "", 1);
    own.fold(html, |left, script| {
        left.replacen(&format!("<script src=\"{script}\" defer></script>"), "", 1)
    })
}

#[tokio::test]
async fn a_new_key_goes_to_caddy_and_the_old_one_works_for_two_minutes() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    let old = site.caddy.proxy_key().await.unwrap().unwrap();
    let page = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(page.body.contains("action=\"/admin/caddy/new-key\""));

    let asked_at = now();
    proves_it(&site).await;
    let made = site
        .post(&mut browser, "/admin/caddy/new-key", "how=reload")
        .await;
    let answered_at = now();
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    assert!(made.location().contains("new_key_sent"));
    let new = site.caddy.proxy_key().await.unwrap().unwrap();
    assert_ne!(new, old);
    let snippet = caddy.snippet().unwrap();
    assert!(snippet.contains(&new) && !snippet.contains(&old));
    let gate = site.caddy.gate_settings().await.unwrap();
    let (kept, until) = gate.previous_key.unwrap();
    assert_eq!(kept, old);
    // Two minutes from when the new key was made, whenever in the request
    // that was: a clock window, not a guess at how fast the runner is.
    assert!(
        (asked_at + 120..=answered_at + 120).contains(&until),
        "{until} not in {}..={}",
        asked_at + 120,
        answered_at + 120
    );
}

#[tokio::test]
async fn a_new_key_caddy_refuses_puts_the_old_key_back() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_NO);
    let (site, mut browser) = caddy_site(&caddy).await;
    let old = site.caddy.proxy_key().await.unwrap().unwrap();
    proves_it(&site).await;
    let refused = site
        .post(&mut browser, "/admin/caddy/new-key", "how=reload")
        .await;
    assert_eq!(refused.status, StatusCode::OK, "the page says why");
    assert!(
        refused.body.contains("unrecognized directive"),
        "{}",
        refused.body
    );
    assert_eq!(site.caddy.proxy_key().await.unwrap().unwrap(), old);
    assert_eq!(site.caddy.gate_settings().await.unwrap().previous_key, None);
}

#[tokio::test]
async fn a_new_key_written_for_a_restart_keeps_the_old_one_an_hour() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let old = site.caddy.proxy_key().await.unwrap().unwrap();
    proves_it(&site).await;
    let made = site
        .post(&mut browser, "/admin/caddy/new-key", "how=write")
        .await;
    assert!(made.location().contains("new_key_written"), "{}", made.body);
    let (kept, until) = site
        .caddy
        .gate_settings()
        .await
        .unwrap()
        .previous_key
        .unwrap();
    assert_eq!(kept, old);
    assert!((until - now() - 3600).abs() <= 2);
}

/// 2026-11-20: a subdomain is added from Pages with a name on its own
/// (`sonarr` becomes `sonarr.example.com`), and its page then lists, as
/// steps, what is still to be done by hand.
#[tokio::test]
async fn a_new_subdomain_takes_a_name_on_its_own_and_says_what_is_left() {
    let (site, _key, mut sam, _) = gate_site().await;
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Sonarr&address=sonarr&upstream=localhost%3A8989&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let to = added.location().to_string();
    assert!(
        to.starts_with("/admin/pages/subdomains/app?id=") && to.ends_with("&notice=added"),
        "{to}"
    );
    let page = site.get(&mut sam, &to).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains("value=\"sonarr.example.com\""),
        "{}",
        page.body
    );
    assert!(page.body.contains("left to do"), "{}", page.body);
    assert!(
        page.body
            .contains("Make a DNS record for sonarr.example.com")
    );
    assert!(page.body.contains("settings to Caddy"));
    // The list shows it as an app running on the server.
    let list = site.get(&mut sam, "/admin/pages/subdomains").await;
    assert!(list.body.contains("sonarr.example.com"));
    assert!(list.body.contains("An app running on your server"));
    // Saving again keeps the steps away.
    let shown = site
        .get(&mut sam, to.trim_end_matches("&notice=added"))
        .await;
    assert!(!shown.body.contains("left to do"));
}

/// #141: the gate takes a request as reading only when the proxy says so,
/// once. With no X-Forwarded-Method, or two, a stranger gets "sign in
/// first", never the redirect meant for reads; and the gate's own pages
/// carry the usual safety headers.
#[tokio::test]
async fn the_gate_trusts_one_forwarded_method_only() {
    let (site, key, mut sam, _) = gate_site().await;
    site.post(
        &mut sam,
        "/admin/pages/subdomains/app/add",
        "name=Jellyfin&address=tv.example.com&upstream=localhost%3A8096&access=signed_in",
    )
    .await;
    let base = [
        ("host", "tv.example.com"),
        ("x-bottleship-proxy-key", key.as_str()),
        ("x-bottleship-client-ip", "203.0.113.9"),
        ("x-bottleship-scheme", "https"),
        ("x-forwarded-uri", "/web/index.html"),
    ];
    let none = site
        .raw("127.0.0.1:40000", Method::GET, "/.bottleship/gate", &base)
        .await;
    let mut twice = base.to_vec();
    twice.push(("x-forwarded-method", "GET"));
    twice.push(("x-forwarded-method", "POST"));
    let doubled = site
        .raw("127.0.0.1:40000", Method::GET, "/.bottleship/gate", &twice)
        .await;
    for answer in [none, doubled] {
        assert_ne!(answer.status, StatusCode::FOUND, "{}", answer.body);
        assert_eq!(answer.headers["x-content-type-options"], "nosniff");
        assert_eq!(answer.headers["x-frame-options"], "DENY");
        assert_eq!(answer.headers["x-robots-tag"], "noindex");
    }
}

// ----- Time-limited access (#315) -------------------------------------------

/// The time runs out for Robin while his browser and his app pass are open.
async fn robin_runs_out(site: &Site) {
    site.db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET access_until = 1 WHERE username = 'Robin'",
                [],
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_ended_member_loses_an_app_behind_the_gate_at_once() {
    let (site, key, mut sam, _) = gate_site().await;
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Jellyfin&address=tv.example.com&upstream=localhost%3A8096&access=signed_in",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    // Robin has chosen his own password already.
    site.db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET must_change_password = 0 WHERE username = 'Robin'",
                [],
            )
        })
        .await
        .unwrap();
    let mut robin = Browser::default();
    let signed = site
        .post(
            &mut robin,
            "/login",
            &format!("username=Robin&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(signed.status, StatusCode::SEE_OTHER, "{}", signed.body);
    let pass = app_pass_of(&site, &key, &mut robin, "tv.example.com").await;
    let open = ask_gate(&site, &key, "tv.example.com", "203.0.113.9", Some(&pass)).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    assert_eq!(open.headers["x-bottleship-user"], "Robin");

    // The time runs out: the very next question is "no", with no job run.
    robin_runs_out(&site).await;
    let shut = ask_gate(&site, &key, "tv.example.com", "203.0.113.9", Some(&pass)).await;
    assert_eq!(shut.status, StatusCode::FOUND, "{}", shut.body);
    assert!(shut.headers.get("x-bottleship-user").is_none());
    let sessions: i64 = site
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE a.username = 'Robin'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(sessions, 0, "every session of the account is gone");

    // Bottleship's own pages are shut to the same browser.
    let account = site.get(&mut robin, "/account").await;
    assert_eq!(account.status, StatusCode::UNAUTHORIZED, "{}", account.body);

    // Signing in again says why, after the right password only.
    let mut again = Browser::default();
    let refused = site
        .post(
            &mut again,
            "/login",
            &format!("username=Robin&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(
        refused.body.contains("Your access has ended."),
        "{}",
        refused.body
    );
    let wrong = site
        .post(
            &mut again,
            "/login",
            "username=Robin&password=not+it+at+all",
        )
        .await;
    assert!(!wrong.body.contains("Your access has ended."));
    assert!(wrong.body.contains("not right"), "{}", wrong.body);

    // More time opens the app's door again, with the old pass's session gone:
    // a fresh sign-in is needed.
    site.db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET access_until = NULL WHERE username = 'Robin'",
                [],
            )
        })
        .await
        .unwrap();
    let mut robin = Browser::default();
    let signed = site
        .post(
            &mut robin,
            "/login",
            &format!("username=Robin&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(signed.status, StatusCode::SEE_OTHER, "{}", signed.body);
    let pass = app_pass_of(&site, &key, &mut robin, "tv.example.com").await;
    let open = ask_gate(&site, &key, "tv.example.com", "203.0.113.9", Some(&pass)).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
}

#[tokio::test]
async fn the_proxy_page_is_four_tabs_and_a_form_returns_to_its_tab() {
    let (site, _key, mut sam, _) = gate_site().await;
    // Each tab holds its own sections and none of the others'.
    let tabs = [
        ("/admin/caddy", "id=\"where-now\""),
        ("/admin/caddy?tab=home", "id=\"admin-home-only-heading\""),
        ("/admin/caddy?tab=checks", "id=\"edge-heading\""),
        ("/admin/caddy?tab=more", "id=\"existing-heading\""),
    ];
    for (path, mine) in tabs {
        let page = site.get(&mut sam, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.body.contains(mine), "{path}: {}", page.body);
        for (other, theirs) in tabs {
            if other != path {
                assert!(!page.body.contains(theirs), "{path} holds {other}'s part");
            }
        }
        assert!(
            page.body.contains(&format!(
                "href=\"{}\" aria-current=\"page\"",
                path.replace('&', "&amp;")
            )),
            "{path}: its tab is marked"
        );
    }
    // Pi-hole answers with a page, not a redirect: it shows on its own tab.
    let pihole = site.post(&mut sam, "/admin/caddy/pihole/send", "").await;
    assert!(
        pihole
            .body
            .contains("href=\"/admin/caddy?tab=more\" aria-current=\"page\""),
        "{}",
        pihole.body
    );
    // Saving on Home network comes back to Home network.
    let back = site
        .get(&mut sam, "/admin/caddy?notice=admin_home_only")
        .await;
    assert!(back.body.contains("id=\"admin-home-only-heading\""));
}

/// #417: the safety headers are on by default for Bottleship's own block,
/// and the Admin can switch them off and on again; each change is logged.
#[tokio::test]
async fn the_safety_headers_are_on_by_default_and_can_be_switched_off() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    assert!(site.caddy.security_headers_on().await.unwrap());
    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    assert!(
        caddy
            .snippet()
            .unwrap()
            .contains("?Strict-Transport-Security \"max-age=31536000\"")
    );
    let more = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(
        more.body.contains("action=\"/admin/caddy/safety-headers\""),
        "{}",
        more.body
    );
    let off = site
        .post(&mut browser, "/admin/caddy/safety-headers", "")
        .await;
    assert_eq!(
        off.location(),
        "/admin/caddy?notice=safety_headers&tab=more",
        "{}",
        off.body
    );
    assert!(!site.caddy.security_headers_on().await.unwrap());
    assert!(
        !caddy
            .snippet()
            .unwrap()
            .contains("Strict-Transport-Security")
    );
    let log = site.get(&mut browser, "/admin/activity").await;
    assert!(log.body.contains("caddy_security_headers"), "{}", log.body);
    site.post(
        &mut browser,
        "/admin/caddy/safety-headers",
        "safety_headers=1",
    )
    .await;
    assert!(site.caddy.security_headers_on().await.unwrap());
    assert!(
        caddy
            .snippet()
            .unwrap()
            .contains("?Cross-Origin-Opener-Policy")
    );
}

/// #421: behind a Cloudflare tunnel, the Admin names the tunnel's address
/// and Caddy then takes visitors' addresses from it, and only from it. An
/// address off the home network, or no address, is refused; each change is
/// logged; Off puts Caddy's own address back.
#[tokio::test]
async fn a_cloudflare_tunnel_is_trusted_only_at_a_home_address() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    assert!(caddy.snippet().unwrap().contains("Client-Ip {client_ip}"));
    let more = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(
        more.body.contains("action=\"/admin/caddy/tunnel\""),
        "{}",
        more.body
    );
    for (typed, notice) in [
        ("203.0.113.9", "tunnel_not_home"),
        ("0.0.0.0", "tunnel_not_home"),
        // A container network's gateway: others arrive with it too.
        ("10.89.0.1", "tunnel_shared"),
        ("10.0.0.5, 10.0.0.6", "tunnel_not_address"),
        ("", "tunnel_not_address"),
    ] {
        let refused = site
            .post(
                &mut browser,
                "/admin/caddy/tunnel",
                &format!(
                    "how=reload&tunnel_peer={}",
                    typed.replace(' ', "+").replace(',', "%2C")
                ),
            )
            .await;
        assert_eq!(
            refused.location(),
            format!("/admin/caddy?notice={notice}&tab=more"),
            "{typed}"
        );
        assert_eq!(site.caddy.tunnel_peer().await.unwrap(), None, "{typed}");
    }
    let on = site
        .post(
            &mut browser,
            "/admin/caddy/tunnel",
            "how=reload&tunnel_peer=+127.0.0.1+",
        )
        .await;
    assert_eq!(
        on.location(),
        "/admin/caddy?notice=tunnel&tab=more",
        "{}",
        on.body
    );
    assert_eq!(
        site.caddy.tunnel_peer().await.unwrap(),
        Some("127.0.0.1".parse().unwrap())
    );
    let snippet = caddy.snippet().unwrap();
    assert!(snippet.contains("~^127\\.0\\.0\\.1\\|"), "{snippet}");
    assert!(!snippet.contains("Client-Ip {client_ip}"));
    let page = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(
        page.body.contains("<code>127.0.0.1</code>"),
        "{}",
        page.body
    );
    let log = site.get(&mut browser, "/admin/activity").await;
    assert!(log.body.contains("caddy_tunnel_peer"), "{}", log.body);
    let off = site
        .post(
            &mut browser,
            "/admin/caddy/tunnel",
            "how=off&tunnel_peer=127.0.0.1",
        )
        .await;
    assert_eq!(off.location(), "/admin/caddy?notice=tunnel_off&tab=more");
    assert_eq!(site.caddy.tunnel_peer().await.unwrap(), None);
    assert!(caddy.snippet().unwrap().contains("Client-Ip {client_ip}"));
}

/// GeoMetrikks part 2: the access log is switched on only if Caddy takes it;
/// when Caddy refuses, nothing changes and Caddy's words are shown.
#[tokio::test]
async fn the_access_log_switch_stays_on_only_when_caddy_takes_it() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let more = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(
        more.body.contains("action=\"/admin/caddy/access-log\""),
        "{}",
        more.body
    );
    assert!(more.body.contains("/var/log/caddy/bottleship-access.log"));
    let on = site
        .post(&mut browser, "/admin/caddy/access-log", "access_log=1")
        .await;
    assert_eq!(
        on.location(),
        "/admin/caddy?notice=access_log&tab=more",
        "{}",
        on.body
    );
    assert!(site.caddy.access_log_on().await.unwrap());
    let snippet = caddy.snippet().unwrap();
    assert!(snippet.contains("output file /var/log/caddy/bottleship-access.log {"));
    assert!(snippet.contains("request>headers delete"));
    assert!(snippet.contains("\nexample.com {\n\timport bottleship_log\n"));
    let log = site.get(&mut browser, "/admin/activity").await;
    assert!(log.body.contains("caddy_access_log"), "{}", log.body);
    // Off again: the snippet stays, empty.
    site.post(&mut browser, "/admin/caddy/access-log", "").await;
    assert!(!site.caddy.access_log_on().await.unwrap());
    assert!(!caddy.snippet().unwrap().contains("output file"));

    // A Caddy that refuses (a folder it can't write): it stays off.
    let refusing = FakeCaddy::start(CADDYFILE, CADDY_NO);
    let (site, mut browser) = caddy_site(&refusing).await;
    let refused = site
        .post(&mut browser, "/admin/caddy/access-log", "access_log=1")
        .await;
    assert!(
        refused.body.contains("unrecognized directive"),
        "{}",
        refused.body
    );
    assert!(!site.caddy.access_log_on().await.unwrap());
}

/// Setup C, task 4: extra Caddy lines for Bottleship's own address. They
/// go first inside its block, only when Caddy takes them, and the activity
/// list says they changed without holding them.
#[tokio::test]
async fn extra_lines_for_the_own_address_go_into_its_block_and_stay_out_of_the_log() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    let more = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(
        more.body.contains("action=\"/admin/caddy/own-extra\""),
        "{}",
        more.body
    );
    let lines = "handle /.well-known/matrix/* {\n\trespond `{\"m.server\": \"matrix.example.com:443\"}` 200\n}";
    let saved = site
        .post(
            &mut browser,
            "/admin/caddy/own-extra",
            &format!("own_extra={}&how=reload", form_value(lines)),
        )
        .await;
    assert_eq!(
        saved.location(),
        "/admin/caddy?notice=own_extra&tab=more",
        "{}",
        saved.body
    );
    assert_eq!(site.caddy.own_extra().await.unwrap(), lines);
    let snippet = caddy.snippet().unwrap();
    let own = &snippet[snippet.find("\nexample.com {\n").unwrap()..];
    assert!(own.find(lines) < own.find("import bottleship_log"), "{own}");
    assert_eq!(caddy.received.lock().unwrap().len(), 1);
    // The box shows what is saved; the activity list says only that it changed.
    let again = site.get(&mut browser, "/admin/caddy?tab=more").await;
    assert!(
        again.body.contains("matrix.example.com:443"),
        "{}",
        again.body
    );
    let log = site.get(&mut browser, "/admin/activity").await;
    assert!(log.body.contains("caddy_own_extra"), "{}", log.body);
    assert!(!log.body.contains("matrix.example.com"), "{}", log.body);
    // Empty takes them away, and the file is as it was before.
    let cleared = site
        .post(
            &mut browser,
            "/admin/caddy/own-extra",
            "own_extra=&how=reload",
        )
        .await;
    assert_eq!(cleared.status, StatusCode::SEE_OTHER, "{}", cleared.body);
    assert_eq!(site.caddy.own_extra().await.unwrap(), "");
    assert!(!caddy.snippet().unwrap().contains("matrix"));
}

/// Lines that could leave Bottleship's block, or name the headers Bottleship
/// trusts, are refused without asking Caddy, and stay in the box.
#[tokio::test]
async fn unsafe_extra_lines_are_refused_before_caddy_is_asked_and_stay_in_the_box() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    for bad in [
        "respond /x 200\n}\nevil.example.com {\nrespond 200",
        "handle /x {\n\trespond 200",
        "header_up X-Bottleship-Proxy caddy",
    ] {
        let refused = site
            .post(
                &mut browser,
                "/admin/caddy/own-extra",
                &format!("own_extra={}&how=reload", form_value(bad)),
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{bad}: {}", refused.body);
        assert!(
            refused.body.contains("Nothing was changed"),
            "{}",
            refused.body
        );
        // What was typed is still there, escaped.
        let shown = bad.replace('>', "&gt;");
        assert!(refused.body.contains(&shown), "{bad}: {}", refused.body);
    }
    assert_eq!(site.caddy.own_extra().await.unwrap(), "");
    assert!(caddy.received.lock().unwrap().is_empty());
    assert!(caddy.snippet().is_none());
}

/// A Caddy that refuses: the old lines stay, the old file goes back, and
/// what was typed is still in the box with Caddy's words.
#[tokio::test]
async fn extra_lines_stay_only_when_caddy_takes_them() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_NO);
    let (site, mut browser) = caddy_site(&caddy).await;
    std::fs::write(caddy.paths.folder.join("bottleship.caddy"), "# old").unwrap();
    let refused = site
        .post(
            &mut browser,
            "/admin/caddy/own-extra",
            "own_extra=respond+%2Fping+%22pong%22+200&how=reload",
        )
        .await;
    assert!(
        refused.body.contains("unrecognized directive"),
        "{}",
        refused.body
    );
    assert!(refused.body.contains("respond /ping"), "{}", refused.body);
    assert_eq!(site.caddy.own_extra().await.unwrap(), "");
    assert_eq!(caddy.snippet().as_deref(), Some("# old"));
}

#[tokio::test]
async fn home_screen_icons_pass_signed_out_unless_the_app_turns_them_off() {
    // #499: an app's icons pass the gate signed out for "Add to home
    // screen", unless the admin turns that off for the app (a file server).
    let (site, key, mut sam, _) = gate_site().await;
    let added = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app/add",
            "name=Files&address=files.example.com&upstream=localhost%3A8080&access=admins&home_screen_icons=1",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let ask = |uri: &'static str| {
        let site = &site;
        let key = key.clone();
        async move {
            site.raw(
                "127.0.0.1:40000",
                Method::GET,
                "/.bottleship/gate",
                &[
                    ("host", "files.example.com"),
                    ("x-bottleship-proxy-key", key.as_str()),
                    ("x-bottleship-client-ip", "203.0.113.9"),
                    ("x-bottleship-scheme", "https"),
                    ("x-forwarded-method", "GET"),
                    ("x-forwarded-uri", uri),
                ],
            )
            .await
        }
    };
    // On (the default): the icon passes; someone's file named like one doesn't.
    assert_eq!(ask("/favicon-32x32.png").await.status, StatusCode::OK);
    assert_eq!(
        ask("/files/2025/icon-final.png").await.status,
        StatusCode::FOUND
    );
    let id = 1; // the first app on a fresh site
    let edit = site
        .get(&mut sam, &format!("/admin/pages/subdomains/app?id={id}"))
        .await;
    assert!(
        edit.body.contains("name=\"home_screen_icons\""),
        "{}",
        edit.body
    );
    // Off: even the real icon waits for sign-in.
    let turned_off = site
        .post(
            &mut sam,
            "/admin/pages/subdomains/app",
            &format!("id={id}&name=Files&address=files.example.com&upstream=localhost%3A8080&access=admins"),
        )
        .await;
    assert_eq!(
        turned_off.status,
        StatusCode::SEE_OTHER,
        "{}",
        turned_off.body
    );
    assert_eq!(ask("/favicon-32x32.png").await.status, StatusCode::FOUND);
}

// ----- the sign-in lockout (#498) --------------------------------------------

/// From outside, an admin with two-factor is never stopped by wrong
/// passwords: the page goes on to the code, for the right password and a
/// wrong one alike.
#[tokio::test]
async fn an_admin_with_two_factor_is_not_locked_out_by_wrong_passwords() {
    let (site, key) = online_site().await;
    let from = |number: u32| -> std::net::IpAddr {
        std::net::IpAddr::from([10, 8, (number / 250) as u8, (number % 250 + 1) as u8])
    };
    // A stranger sends wrong passwords from many addresses, up to the limit.
    for number in 0..bottleship::auth::limits().per_account.tries {
        site.auth
            .start_login("Sam", "a wrong password", from(number), now())
            .await
            .unwrap();
    }
    // The right password, and a wrong one, both reach the code page.
    let right = site
        .sign_in_through_caddy(&key, "198.51.100.7", PASSWORD)
        .await;
    assert_eq!(title(&right.body), "Enter your code – Bottleship");
    let wrong = site
        .sign_in_through_caddy(&key, "198.51.100.8", "not the password")
        .await;
    assert_eq!(title(&wrong.body), "Enter your code – Bottleship");
}

/// The page and status a visitor gets, with every form value blanked (the
/// pending-login token and the CSRF token differ on every try).
fn without_tokens(answer: &Answer) -> (StatusCode, String) {
    let mut out = String::new();
    let mut rest = answer.body.as_str();
    while let Some(at) = rest.find("value=\"") {
        out.push_str(&rest[..at + 7]);
        rest = &rest[at + 7..];
        match rest.find('"') {
            Some(end) => rest = &rest[end..],
            None => break,
        }
    }
    out.push_str(rest);
    (answer.status, out)
}

/// A password, then a code, as Caddy passes them on from `visitor`.
async fn code_try(site: &Site, key: &str, visitor: &str, password: &str, code: &str) -> Answer {
    let step = site.sign_in_through_caddy(key, visitor, password).await;
    let pending = hidden_value(&step.body, "pending");
    let mut request = Request::post("/login/code")
        .header("host", "example.com")
        .header("x-bottleship-proxy-key", key)
        .header("x-bottleship-client-ip", visitor)
        .header("x-bottleship-scheme", "https")
        .header("sec-fetch-site", "same-origin")
        .body(Body::from(format!("pending={pending}&code={code}")))
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let response = site.app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    Answer {
        status,
        headers,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

/// The wrong-code limit is silent (#498): a real sign-in (right password)
/// and a made-up one (wrong password, over the password limit) answer every
/// code try with the same status and page, before and after the limit, and
/// after it even the right code gets the wrong-code answer. Otherwise the
/// limit would tell a stranger when a guessed password was right.
#[tokio::test]
async fn the_wrong_code_limit_is_silent_and_looks_the_same_for_a_made_up_sign_in() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let (secret, _) = turn_on_two_factor(&site, &mut browser).await;
    let Session::TwoStepAdmin(admin) = site
        .auth
        .session_for_token(browser.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a two-step admin");
    };
    site.go_online(&admin).await;
    let key = site.caddy.proxy_key().await.unwrap().unwrap();
    let from = |number: u32| -> std::net::IpAddr {
        std::net::IpAddr::from([10, 8, (number / 250) as u8, (number % 250 + 1) as u8])
    };
    for number in 0..bottleship::auth::limits().per_account.tries {
        site.auth
            .start_login("Sam", "a wrong password", from(number), now())
            .await
            .unwrap();
    }
    let tries = 4;

    // Made up: a wrong password, then codes. The account's count never moves.
    let mut made_up = Vec::new();
    for number in 0..tries {
        let visitor = format!("198.51.100.{}", 10 + number);
        let answer = code_try(&site, &key, &visitor, "not the password", "000000").await;
        made_up.push(without_tokens(&answer));
    }
    // Real: the right password, then wrong codes into the wait (the third
    // starts it), and last of all the right code, still inside the wait.
    let mut real = Vec::new();
    for number in 0..tries {
        let visitor = format!("198.51.100.{}", 100 + number);
        let right = number == tries - 1;
        let code = if right {
            secret.code_at(now()).unwrap()
        } else {
            "000000".to_string()
        };
        let answer = code_try(&site, &key, &visitor, PASSWORD, &code).await;
        assert!(
            answer.headers.get("set-cookie").is_none(),
            "try {number} signed in: {}",
            answer.body
        );
        real.push(without_tokens(&answer));
    }
    assert_eq!(made_up, real);
    assert_eq!(real[0].0, StatusCode::OK, "{}", real[0].1);
    assert!(!real[0].1.contains("someone else may know"));
    // Told in the log once, on the third wrong code.
    let told: i64 = site
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity WHERE event = 'code_limit_reached'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(told, 1);
}

/// Online, with "Admin pages from home only" off, the overview and the Caddy
/// page suggest it (#498, hardening row 5).
#[tokio::test]
async fn online_with_admin_pages_from_home_off_the_admin_is_given_the_suggestion() {
    let site = Site::with_admin().await;
    let mut browser = site.sam().await;
    let (secret, _) = turn_on_two_factor(&site, &mut browser).await;
    let suggestion = "WireGuard or Tailscale";
    // Home-network mode: nothing to suggest.
    assert!(
        !site
            .get(&mut browser, "/admin")
            .await
            .body
            .contains(suggestion)
    );

    let Session::TwoStepAdmin(admin) = site
        .auth
        .session_for_token(browser.token().unwrap(), now())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a two-step admin");
    };
    site.go_online(&admin).await;
    let mut online = Browser::default();
    let step = site
        .post(
            &mut online,
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    let pending = hidden_value(&step.body, "pending");
    let code = secret.code_at(now() + 30).unwrap();
    let done = site
        .post(
            &mut online,
            "/login/code",
            &format!("pending={pending}&code={code}"),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);

    for page in ["/admin", "/admin/caddy"] {
        let shown = site.get(&mut online, page).await;
        assert!(shown.body.contains(suggestion), "{page}: {}", shown.body);
    }
    site.db
        .call(|db| {
            db.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('admin_home_only', '1')",
                [],
            )
        })
        .await
        .unwrap();
    for page in ["/admin", "/admin/caddy"] {
        let shown = site.get(&mut online, page).await;
        assert!(!shown.body.contains(suggestion), "{page}");
    }
}

/// 2026-12-09 (#498): the Admin can make sign-ins from home count like
/// any others. Off by default; saved, shown and logged.
#[tokio::test]
async fn strict_account_limits_can_be_turned_on() {
    let (site, _key, mut sam, _) = gate_site().await;
    assert!(!site.caddy.strict_account_limits().await.unwrap());
    let page = site.get(&mut sam, "/admin/caddy?tab=home").await;
    assert!(
        page.body.contains("id=\"strict-limits-heading\""),
        "{}",
        page.body
    );
    assert!(
        !page
            .body
            .contains("name=\"strict_account_limits\" value=\"1\" checked")
    );
    let saved = site
        .post(
            &mut sam,
            "/admin/caddy/strict-limits",
            "strict_account_limits=1",
        )
        .await;
    assert_eq!(saved.location(), "/admin/caddy?notice=strict_limits");
    assert!(site.caddy.strict_account_limits().await.unwrap());
    let page = site.get(&mut sam, "/admin/caddy?tab=home").await;
    assert!(
        page.body
            .contains("name=\"strict_account_limits\" value=\"1\" checked")
    );
    let logged: i64 = site
        .db
        .call(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity WHERE subject = 'strict_account_limits'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(logged, 1);
    // Off again.
    site.post(&mut sam, "/admin/caddy/strict-limits", "").await;
    assert!(!site.caddy.strict_account_limits().await.unwrap());
}

// ----- changing the Caddyfile (#515) -----------------------------------------

const CADDY_ADAPTS: &str = "HTTP/1.1 200 OK\r\nContent-Length: 13\r\n\r\n{\"result\":{}}";

/// The code of the change a preview page is about.
fn draft_code(page: &Answer) -> String {
    page.body
        .split("name=\"code\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("no preview: {}", page.body))
        .to_string()
}

async fn preview(site: &Site, browser: &mut Browser, form: &str) -> Answer {
    // The password every time: it shows some of the file.
    let form = format!("{form}&confirm_it_is_you={}", encoded(PASSWORD));
    site.post(browser, "/admin/caddy/file/preview", &form).await
}

/// Asks for a change, proves it's Sam, and saves.
async fn change(site: &Site, browser: &mut Browser, form: &str) -> Answer {
    let shown = preview(site, browser, form).await;
    let code = draft_code(&shown);
    proves_it(site).await;
    site.post(
        browser,
        "/admin/caddy/file/save",
        &format!("code={code}&how=reload"),
    )
    .await
}

#[tokio::test]
async fn the_caddyfile_is_only_changed_where_the_server_allows_it() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_ADAPTS);
    let before = std::fs::read_to_string(&caddy.paths.caddyfile).unwrap();
    let (site, mut browser) = caddy_site(&caddy).await;
    let page = site.get(&mut browser, "/admin/caddy/file").await;
    assert!(
        page.body.contains("BOTTLESHIP_CADDYFILE_EDIT=off"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("jellyfin.example.com"));
    for (path, form) in [
        ("/admin/caddy/file/text", ""),
        (
            "/admin/caddy/file/preview",
            "change=remove&address=jellyfin.example.com",
        ),
        ("/admin/caddy/file/preview", "change=text&text=hi"),
    ] {
        let form = format!("{form}&confirm_it_is_you={}", encoded(PASSWORD));
        let refused = site.post(&mut browser, path, &form).await;
        assert!(
            refused.body.contains("only reads your Caddyfile"),
            "{path}: {}",
            refused.body
        );
        assert!(!refused.body.contains("name=\"code\""), "{path}");
        assert!(!refused.body.contains("localhost:8096"), "{path}");
    }
    proves_it(&site).await;
    site.post(&mut browser, "/admin/caddy/file/save", "code=x")
        .await;
    assert_eq!(
        std::fs::read_to_string(&caddy.paths.caddyfile).unwrap(),
        before
    );
}

/// The value of a page's first `name="ticket"`.
fn ticket(page: &Answer) -> String {
    let rest = page.body.split("name=\"ticket\" value=\"").nth(1).unwrap();
    rest.split('"').next().unwrap().to_string()
}

#[tokio::test]
async fn a_caddyfiles_apps_come_into_the_menu_and_switch_to_bottleships_sign_in() {
    const ORGANIZR: &str = "\nsonarr.example.com {\n\tforward_auth organizr:80 {\n\t\turi /api/v2/auth/1\n\t}\n\treverse_proxy localhost:8989 {\n\t\theader_up X-Key hush-hush\n\t}\n}\n*.example.net {\n\trespond 404\n}\n";
    let mut caddy = FakeCaddy::start(&[CADDYFILE, ORGANIZR].concat(), CADDY_ADAPTS);
    caddy.paths.edit = true;
    let file = caddy.paths.caddyfile.clone();
    let before = std::fs::read_to_string(&file).unwrap();
    let (site, mut browser) = caddy_site(&caddy).await;

    let import = site.get(&mut browser, "/admin/import").await;
    assert!(import.body.contains("Your Caddyfile"), "{}", import.body);
    let list = site
        .post(&mut browser, "/admin/import/caddyfile/here", "")
        .await;
    for there in [
        "sonarr.example.com",
        "localhost:8989",
        "Organizr",
        "a wildcard with no app of its own",
    ] {
        assert!(list.body.contains(there), "{there}: {}", list.body);
    }
    // Nothing of the file but addresses, and nothing changed yet.
    assert!(!list.body.contains("hush-hush"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

    // Nothing ticked: asked again, with the list kept.
    let form = format!("ticket={}&into=menu", ticket(&list));
    let again = site
        .post(&mut browser, "/admin/import/caddyfile/confirm", &form)
        .await;
    assert!(again.body.contains("Tick at least one app."));
    let all = site
        .post(
            &mut browser,
            "/admin/import/caddyfile/tick",
            &format!("{form}&tick=all"),
        )
        .await;
    // Every app there is, ticked as the page has it.
    let ticks: String = all
        .body
        .split("name=\"add\" value=\"")
        .skip(1)
        .map(|rest| format!("&add={}", rest.split('"').next().unwrap()))
        .collect();
    let form = format!("{form}{ticks}");
    let done = site
        .post(&mut browser, "/admin/import/caddyfile/confirm", &form)
        .await;
    assert!(done.body.contains("added to the menu"), "{}", done.body);
    assert!(done.body.contains("value=\"sonarr.example.com\""));
    // The ticket is used up.
    let twice = site
        .post(&mut browser, "/admin/import/caddyfile/confirm", &form)
        .await;
    assert!(!twice.body.contains("added to the menu"));

    // Organizr's lines give way to Bottleship's, and nothing else changes.
    site.post(&mut browser, "/admin/caddy/send", "").await;
    let form = "change=switch&address=sonarr.example.com";
    let saved = change(&site, &mut browser, form).await;
    assert_eq!(saved.location(), "/admin/caddy/file?notice=saved");
    let organizrs = "\tforward_auth organizr:80 {\n\t\turi /api/v2/auth/1\n\t}\n";
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        before.replace(organizrs, "\timport bottleship_gate\n")
    );
}

/// A site's own main address is never an app by itself (0.0.5): the import skips it
/// and unticks one that looks like it, and adding it by hand says why not.
#[tokio::test]
async fn a_main_address_is_not_added_as_an_app_by_itself() {
    const SITES: &str = "\nexample.com {\n\treverse_proxy localhost:8001\n}\nsonarr.example.com {\n\treverse_proxy localhost:8989\n}\ncats.example.net {\n\treverse_proxy localhost:8002\n}\ndogs.example.net {\n\treverse_proxy localhost:8003\n}\ntv.dogs.example.net {\n\treverse_proxy localhost:8096\n}\nsolo.example.org {\n\treverse_proxy localhost:8004\n}\n";
    let mut caddy = FakeCaddy::start(&[CADDYFILE, SITES].concat(), CADDY_ADAPTS);
    caddy.paths.edit = true;
    let (site, mut browser) = caddy_site(&caddy).await;
    // A second site: cats.example.net is its main address (the main site's is example.com).
    let added = site
        .post(
            &mut browser,
            "/admin/sites/new",
            "name=Cats&domain=cats.example.net",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);

    let list = site
        .post(&mut browser, "/admin/import/caddyfile/here", "")
        .await;
    // Both main addresses are named and skipped; the one that only looks like a main
    // address says so.
    assert_eq!(list.body.matches("Skipped: main address of").count(), 2);
    assert!(list.body.contains("Skipped: main address of Cats"));
    assert_eq!(list.body.matches("Looks like a main address").count(), 1);
    assert!(list.body.contains("Add it as a site instead"));
    // What starts ticked: the ordinary ones only.
    let ticked_of = |page: &Answer| -> Vec<(String, bool)> {
        let mut rows: Vec<(String, bool)> = page
            .body
            .split("<tr")
            .filter(|row| row.contains("name=\"add\""))
            .map(|row| {
                let address = row
                    .split("<code>")
                    .nth(1)
                    .and_then(|rest| rest.split("</code>").next())
                    .unwrap()
                    .to_string();
                let tag = row.split("name=\"add\"").nth(1).unwrap();
                (address, tag.split('>').next().unwrap().contains(" checked"))
            })
            .collect();
        rows.sort();
        rows
    };
    let ticked = ticked_of(&list);
    let expected: Vec<(String, bool)> = [
        ("cats.example.net", false),
        ("dogs.example.net", false),
        ("example.com", false),
        ("jellyfin.example.com", true),
        ("solo.example.org", true),
        ("sonarr.example.com", true),
        ("tv.dogs.example.net", true),
    ]
    .map(|(address, on)| (address.to_string(), on))
    .to_vec();
    assert_eq!(ticked, expected, "{}", list.body);
    let form = format!("ticket={}&into=menu", ticket(&list));
    let all = site
        .post(
            &mut browser,
            "/admin/import/caddyfile/tick",
            &format!("{form}&tick=all"),
        )
        .await;
    assert_eq!(ticked_of(&all), ticked);
    // Ticking the lot by hand: a main address stays out whatever is sent; the one that only
    // looks like it goes in when the admin ticked it.
    let sent: String = (0..7).map(|index| format!("&add={index}")).collect();
    let done = site
        .post(
            &mut browser,
            "/admin/import/caddyfile/confirm",
            &format!("{form}{sent}"),
        )
        .await;
    assert!(
        done.body.contains("value=\"sonarr.example.com\""),
        "{}",
        done.body
    );
    assert!(
        done.body.contains("value=\"dogs.example.net\""),
        "{}",
        done.body
    );
    assert!(
        !done.body.contains("value=\"example.com\""),
        "{}",
        done.body
    );
    assert!(
        !done.body.contains("value=\"cats.example.net\""),
        "{}",
        done.body
    );

    // By hand: the exact main address of a site is refused with the reason, under it is fine.
    for main in ["example.com", "cats.example.net"] {
        let refused = site
            .post(
                &mut browser,
                "/admin/pages/subdomains/app/add",
                &format!("name=Home&address={main}&upstream=localhost%3A8080&access=admins"),
            )
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{main}: {}", refused.body);
        assert!(
            refused.body.contains("This is the main address of a site"),
            "{main}: {}",
            refused.body
        );
        assert!(refused.body.contains("add it as a site"), "{main}");
    }
    let under = site
        .post(
            &mut browser,
            "/admin/pages/subdomains/app/add",
            "name=Feed&address=feed.cats.example.net&upstream=localhost%3A8081&access=admins",
        )
        .await;
    assert_eq!(under.status, StatusCode::SEE_OTHER, "{}", under.body);
}

#[tokio::test]
async fn a_caddyfile_change_is_shown_confirmed_saved_and_undone() {
    let mut caddy = FakeCaddy::start(CADDYFILE, CADDY_ADAPTS);
    caddy.paths.edit = true;
    let file = caddy.paths.caddyfile.clone();
    let there = || std::fs::read_to_string(&file).unwrap();
    let before = there();
    let (site, mut browser) = caddy_site(&caddy).await;
    let form = "change=upstream&address=jellyfin.example.com&to=localhost%3A9999";

    // Its addresses can be changed too, but only to ones Caddy can serve.
    let page = site.get(&mut browser, "/admin/caddy/file").await;
    assert!(page.body.contains(">\njellyfin.example.com</textarea>"));
    assert!(page.body.contains(">Jellyfin<"), "{}", page.body);
    let renamed = "change=addresses&address=jellyfin.example.com&to=";
    let shown = preview(
        &site,
        &mut browser,
        &[renamed, "films.example.com%2C+www.films.example.com"].concat(),
    )
    .await;
    assert!(
        shown
            .body
            .contains("<ins>+ films.example.com, www.films.example.com {</ins>"),
        "{}",
        shown.body
    );
    let refused = preview(
        &site,
        &mut browser,
        &[renamed, "a.example.com%7Bx"].concat(),
    )
    .await;
    assert!(!refused.body.contains("name=\"code\""), "{}", refused.body);
    assert_eq!(there(), before);

    // Signed in a moment ago isn't enough to see any of the file.
    for (path, form) in [
        ("/admin/caddy/file/preview", form),
        ("/admin/caddy/file/text", ""),
    ] {
        let asked = site.post(&mut browser, path, form).await;
        assert!(asked.body.contains("name=\"confirm_it_is_you\""), "{path}");
        assert!(!asked.body.contains("localhost:8096"), "{path}");
    }
    let shown = preview(&site, &mut browser, form).await;
    assert!(
        shown
            .body
            .contains("<del>- \treverse_proxy localhost:8096</del>"),
        "{}",
        shown.body
    );
    assert!(
        shown
            .body
            .contains("<ins>+ \treverse_proxy localhost:9999</ins>")
    );
    assert_eq!(there(), before, "only shown");
    let save = format!("code={}&how=reload", draft_code(&shown));

    // Two-factor, every time.
    let asked = site
        .post(&mut browser, "/admin/caddy/file/save", &save)
        .await;
    assert!(
        asked.body.contains("name=\"confirm_code\""),
        "{}",
        asked.body
    );
    assert_eq!(there(), before);
    proves_it(&site).await;
    let saved = site
        .post(&mut browser, "/admin/caddy/file/save", &save)
        .await;
    assert_eq!(saved.location(), "/admin/caddy/file?notice=saved");
    let after = before.replace("localhost:8096", "localhost:9999");
    assert_eq!(there(), after);
    assert!(
        caddy
            .received
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .starts_with("POST /load"),
        "Caddy has it"
    );
    // A change is saved once.
    proves_it(&site).await;
    let again = site
        .post(&mut browser, "/admin/caddy/file/save", &save)
        .await;
    assert!(again.body.contains("waited too long"), "{}", again.body);

    let back = change(&site, &mut browser, "change=restore&id=1").await;
    assert_eq!(back.location(), "/admin/caddy/file?notice=saved");
    assert_eq!(there(), before);
}

#[tokio::test]
async fn a_site_goes_behind_the_sign_in_once_caddy_has_it() {
    let mut caddy = FakeCaddy::start(CADDYFILE, CADDY_ADAPTS);
    caddy.paths.edit = true;
    let file = caddy.paths.caddyfile.clone();
    let (site, mut browser) = caddy_site(&caddy).await;
    let form = "change=gate&address=jellyfin.example.com";
    let early = preview(&site, &mut browser, form).await;
    assert!(
        early.body.contains("sign-in isn't in Caddy yet"),
        "{}",
        early.body
    );
    let sent = site.post(&mut browser, "/admin/caddy/send", "").await;
    assert_eq!(sent.location(), "/admin/caddy?notice=sent", "{}", sent.body);
    let gated = change(&site, &mut browser, form).await;
    assert_eq!(gated.location(), "/admin/caddy/file?notice=saved");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("jellyfin.example.com {\n\timport bottleship_gate\n"));
}

#[tokio::test]
async fn edits_made_elsewhere_are_never_written_over() {
    let mut caddy = FakeCaddy::start(CADDYFILE, CADDY_ADAPTS);
    caddy.paths.edit = true;
    let file = caddy.paths.caddyfile.clone();
    let (site, mut browser) = caddy_site(&caddy).await;
    let opened = site
        .post(
            &mut browser,
            "/admin/caddy/file/text",
            &format!("confirm_it_is_you={}", encoded(PASSWORD)),
        )
        .await;
    let mark = opened
        .body
        .split("name=\"mark\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    let shown = preview(
        &site,
        &mut browser,
        "change=remove&address=jellyfin.example.com",
    )
    .await;
    let code = draft_code(&shown);

    let theirs = "theirs.example.com {\n}\n";
    std::fs::write(&file, theirs).unwrap();
    proves_it(&site).await;
    let refused = site
        .post(
            &mut browser,
            "/admin/caddy/file/save",
            &format!("code={code}"),
        )
        .await;
    assert!(
        refused.body.contains("changed while you were looking"),
        "{}",
        refused.body
    );
    // What was typed in the text box isn't lost.
    let typed = preview(
        &site,
        &mut browser,
        &format!("change=text&mark={mark}&text=mine.example.com"),
    )
    .await;
    assert!(typed.body.contains("changed while you were looking"));
    assert!(
        typed.body.contains("mine.example.com</textarea>"),
        "{}",
        typed.body
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    let kept: i64 = site
        .db
        .read(|db| {
            db.query_row("SELECT count(*) FROM caddyfile_backups", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(
        kept, 0,
        "nothing was saved, so there is nothing to go back to"
    );
}

#[tokio::test]
async fn a_site_never_points_at_caddys_own_controls() {
    let mut caddy = FakeCaddy::start(CADDYFILE, CADDY_ADAPTS);
    caddy.paths.edit = true;
    let (site, mut browser) = caddy_site(&caddy).await;
    for to in [
        "localhost:2019",
        "localhost%3A1%0A%7D%0Aevil.com+%7B",
        "a+b",
        "",
    ] {
        for form in [
            format!("change=add&new_address=new.example.com&to={to}"),
            format!("change=upstream&address=jellyfin.example.com&to={to}"),
        ] {
            let refused = preview(&site, &mut browser, &form).await;
            assert!(!refused.body.contains("name=\"code\""), "{form}");
        }
    }
    for address in ["a.com+%7B", "a.com%0Ab.com", "", "*"] {
        let form = format!("change=add&new_address={address}&to=localhost:1");
        let refused = preview(&site, &mut browser, &form).await;
        assert!(!refused.body.contains("name=\"code\""), "{form}");
    }
}

#[tokio::test]
async fn sites_in_caddy_are_added_once_for_admins_only() {
    let caddy = FakeCaddy::start(CADDYFILE, CADDY_OK);
    let (site, mut browser) = caddy_site(&caddy).await;
    // This pretend Caddy runs nothing.
    assert!(site.caddy.add_found(now()).await.unwrap().is_empty());
    let mut paths = caddy.paths.clone();
    paths.admin = bottleship::caddy::AdminAddress::Unix("/nowhere/admin.sock".into());
    let alone = bottleship::caddy::Caddy::new(site.db.clone(), paths);
    assert_eq!(
        alone.add_found(now()).await.unwrap(),
        ["jellyfin.example.com"]
    );
    // It waits for its icon like any app (0.0.7).
    let icons =
        bottleship::icons::Icons::for_tests(site.db.clone(), std::sync::Arc::new(|_: &str| None));
    assert!(icons.give_wanted().await.unwrap());
    assert!(!icons.give_wanted().await.unwrap());
    let page = site.get(&mut browser, "/admin/pages/subdomains").await;
    assert!(page.body.contains("Jellyfin"), "{}", page.body);
    let (shown_to, found): (String, bool) = site
        .db
        .call(|db| {
            db.query_row(
                "SELECT visibility, found_in_caddy FROM apps WHERE address = 'jellyfin.example.com'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!((shown_to.as_str(), found), ("admins", true));

    // Removed, it stays removed.
    site.db
        .call(|db| db.execute("DELETE FROM apps", []))
        .await
        .unwrap();
    assert!(alone.add_found(now()).await.unwrap().is_empty());

    // Off, nothing is added.
    let off = site.post(&mut browser, "/admin/caddy/found", "").await;
    assert_eq!(off.status, StatusCode::SEE_OTHER);
    site.db
        .call(|db| db.execute("DELETE FROM caddy_found", []))
        .await
        .unwrap();
    assert!(alone.add_found(now()).await.unwrap().is_empty());
}

/// A real Caddy, with nothing on the usual ports. For the tests that need
/// one: `cargo test --test sign_in real_caddy -- --ignored`.
struct RealCaddy {
    _folder: TempDir,
    paths: bottleship::caddy::CaddyPaths,
    process: std::process::Child,
    port: u16,
}

impl Drop for RealCaddy {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

impl RealCaddy {
    async fn start(sites: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let port = free_port();
        let socket = folder.path().join("admin.sock");
        let file = folder.path().join("Caddyfile");
        let dir = folder.path().join("bottleship");
        std::fs::create_dir(&dir).unwrap();
        let text = format!(
            "# Mine\n\n{{\n  admin unix/{}\n  http_port {port}\n  https_port {}\n  auto_https off\n}}\n{sites}",
            socket.display(),
            free_port()
        )
        .replace("PORT", &port.to_string());
        std::fs::write(&file, text).unwrap();
        let process = std::process::Command::new("caddy")
            .args(["run", "--adapter", "caddyfile", "--config"])
            .arg(&file)
            .env("XDG_DATA_HOME", folder.path())
            .env("XDG_CONFIG_HOME", folder.path())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let paths = bottleship::caddy::CaddyPaths {
            folder: dir,
            caddyfile: file,
            edit: true,
            admin: bottleship::caddy::AdminAddress::Unix(socket),
            ..Default::default()
        };
        let mut caddy = Self {
            _folder: folder,
            paths,
            process,
            port,
        };
        for _ in 0..100 {
            if bottleship::caddy::admin::ping(&caddy.paths.admin)
                .await
                .is_ok()
            {
                return caddy;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let _ = caddy.process.kill();
        panic!("Caddy didn't start");
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.paths.caddyfile).unwrap()
    }

    /// What a visitor to this site gets.
    fn visit(&self, host: &str) -> String {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    async fn site(&self) -> (Site, Browser) {
        let site = Site::fresh_with(self.paths.clone()).await;
        site.auth
            .create_first_admin("Sam", PASSWORD, now())
            .await
            .unwrap();
        let mut browser = site.sam().await;
        turn_on_two_factor(&site, &mut browser).await;
        (site, browser)
    }
}

const SITES: &str = "# Films\nhttp://sonarr.example.com:PORT {\n  respond   \"sonarr here\"\n}\n# More films\nhttp://radarr.example.com:PORT {\nrespond \"radarr here\" # hello\n}\n(note) {\nheader X-Note yes\n}\nhttp://a.example.com:PORT {\nimport note\nrespond \"a   here\"\n}\nhttp://*.example.com:PORT {\nrespond \"anything\"\n}\n";

#[tokio::test]
#[ignore = "needs Caddy installed"]
async fn real_caddy_reformats_and_organizes() {
    let caddy = RealCaddy::start(SITES).await;
    let (site, mut browser) = caddy.site().await;
    let works = || {
        assert!(caddy.visit("sonarr.example.com").contains("sonarr here"));
        assert!(caddy.visit("radarr.example.com").contains("radarr here"));
        assert!(caddy.visit("a.example.com").contains("a   here"));
        assert!(caddy.visit("a.example.com").contains("X-Note: yes"));
        assert!(caddy.visit("other.example.com").contains("anything"));
    };
    works();
    let done = change(&site, &mut browser, "change=reformat").await;
    assert_eq!(done.location(), "/admin/caddy/file?notice=saved");
    works();
    // Caddy's own formatter has nothing left to do.
    let formatted = std::process::Command::new("caddy")
        .arg("fmt")
        .arg(&caddy.paths.caddyfile)
        .output()
        .unwrap();
    // But for the blank line before the options, which stays as it was.
    assert_eq!(
        String::from_utf8_lossy(&formatted.stdout),
        caddy.text().replace("# Mine\n\n{", "# Mine\n{")
    );

    let shown = preview(&site, &mut browser, "change=organize").await;
    assert!(!shown.body.contains("stay in the order"), "{}", shown.body);
    let done = change(&site, &mut browser, "change=organize").await;
    assert_eq!(done.location(), "/admin/caddy/file?notice=saved");
    works();
    let text = caddy.text();
    let at = |part: &str| {
        text.find(part)
            .unwrap_or_else(|| panic!("no {part}: {text}"))
    };
    assert!(at("# Mine") < at("admin unix") && at("admin unix") < at("(note)"));
    assert!(at("(note)") < at("http://a.example.com"));
    assert!(
        at("# More films\nhttp://radarr") < at("# Films\nhttp://sonarr"),
        "{text}"
    );
    let again = preview(&site, &mut browser, "change=organize").await;
    assert!(again.body.contains("Nothing to change"), "{}", again.body);
}

#[tokio::test]
#[ignore = "needs Caddy installed"]
async fn real_caddy_is_never_broken_by_a_change() {
    let caddy = RealCaddy::start(SITES).await;
    let (site, mut browser) = caddy.site().await;
    let before = caddy.text();
    let mut typed = async |text: &str| {
        let mut form = form_urlencoded::Serializer::new(String::new());
        form.append_pair("change", "text");
        form.append_pair("mark", &bottleship::caddy::edit::mark(&caddy.text()));
        form.append_pair("text", text);
        preview(&site, &mut browser, &form.finish()).await
    };
    // What Caddy can't read.
    let bad = typed(&format!("{before}\nb.example.com {{\n\tnonsense\n}}\n")).await;
    assert!(bad.body.contains("Caddy can"), "{}", bad.body);
    assert!(bad.body.contains("nonsense"), "Caddy's words, and the text");
    assert!(!bad.body.contains("name=\"code\""));
    // Losing the way to undo.
    for text in [
        before.replace("admin unix/", "admin unix//elsewhere"),
        before.replace("  admin unix/", "  admin off\n  # "),
    ] {
        let lost = typed(&text).await;
        assert!(lost.body.contains("reaches Caddy"), "{}", lost.body);
    }

    // What Caddy can read but not run: a port something else has.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let clash =
        format!("{before}\nhttp://127.0.0.1:{port} {{\n\tbind 127.0.0.1\n\trespond hi\n}}\n");
    let shown = typed(&clash).await;
    let code = draft_code(&shown);
    proves_it(&site).await;
    let refused = site
        .post(
            &mut browser,
            "/admin/caddy/file/save",
            &format!("code={code}"),
        )
        .await;
    assert!(
        refused.body.contains("so your Caddyfile is unchanged"),
        "{}",
        refused.body
    );
    assert_eq!(caddy.text(), before, "put back");
    assert!(caddy.visit("sonarr.example.com").contains("sonarr here"));
}

#[tokio::test]
#[ignore = "needs Caddy installed"]
async fn real_caddy_sites_are_found_added_and_removed() {
    let caddy = RealCaddy::start(
        "http://tv.example.com:PORT {\n\treverse_proxy localhost:1\n}\nhttp://*.example.org:PORT {\n\t@one host one.example.org\n\thandle @one {\n\t\treverse_proxy localhost:1\n\t}\n\thandle {\n\t\tabort\n\t}\n}\nhttp://files.example.com:PORT {\n\troot * /tmp\n\tfile_server\n}\n",
    )
    .await;
    let (site, mut browser) = caddy.site().await;
    let mut found = site.caddy.add_found(now()).await.unwrap();
    found.sort();
    assert_eq!(
        found,
        ["files.example.com", "one.example.org", "tv.example.com"]
    );

    let added = change(
        &site,
        &mut browser,
        "change=add&new_address=new.example.com&to=localhost:2",
    )
    .await;
    assert_eq!(added.location(), "/admin/caddy/file?notice=saved");
    assert!(
        caddy
            .text()
            .ends_with("\n\nnew.example.com {\n\treverse_proxy localhost:2\n}\n")
    );
    let removed = change(&site, &mut browser, "change=remove&address=new.example.com").await;
    assert_eq!(removed.location(), "/admin/caddy/file?notice=saved");
    assert!(!caddy.text().contains("new.example.com"));
    let import = change(&site, &mut browser, "change=import").await;
    assert_eq!(import.location(), "/admin/caddy/file?notice=saved");
    assert!(caddy.text().contains(&caddy.paths.import_line()));
}

#[tokio::test]
async fn a_long_list_of_sign_ins_shows_the_newest_twenty_and_the_one_in_use() {
    let site = Site::with_admin().await;
    // The oldest sign-in is the browser in use: it would be cut off first.
    let mut laptop = site.sam().await;
    let mut others = Vec::new();
    for _ in 0..24 {
        others.push(site.sam().await);
    }

    let page = site.get(&mut laptop, "/account").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body.matches("This browser").count(), 1);
    // The 20 shown are this browser and 19 others, each with its own button.
    assert_eq!(
        page.body
            .matches("action=\"/account/sign-out-one\"")
            .count(),
        19
    );
    assert!(page.body.contains("Showing the newest 20 sign-ins."));
    assert!(page.body.contains("Show all 25"));
    assert!(
        page.body
            .contains("href=\"/account?sessions=all#sessions-heading\"")
    );
    // This browser is the first line.
    let list = page.body.find("id=\"sessions-heading\"").unwrap();
    let first = list + page.body[list..].find("<li>").unwrap();
    assert!(page.body[first..].find("This browser").unwrap() < 400);
    // Sign out everywhere stays where it was, after the list.
    assert!(page.body.contains("Sign out everywhere"));

    let all = site.get(&mut laptop, "/account?sessions=all").await;
    assert_eq!(all.body.matches("This browser").count(), 1);
    assert_eq!(
        all.body.matches("action=\"/account/sign-out-one\"").count(),
        24
    );
    assert!(!all.body.contains("Show all 25"));

    // A short list has no link at all.
    let quiet = Site::with_admin().await;
    let mut browser = quiet.sam().await;
    let short = quiet.get(&mut browser, "/account").await;
    assert!(!short.body.contains("Show all"));
}
