//! High-risk changes ask for a new two-factor code every time, or a passkey
//! (#514): a stolen password and a signed-in browser aren't enough.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use bottleship::auth::{Auth, LoginOutcome, SecretKey, SetUpConfirm, SetUpStart, TotpSecret};
use bottleship::config::Config;
use bottleship::web::{AppState, now, router};
use http_body_util::BodyExt;
use tower::ServiceExt;

const HOST: &str = "bottleship.lan:8585";
const PASSWORD: &str = "correct horse battery";
const SETUP_CODE: &str = "TEST-CODE-0000-ABCD";
const PASSPHRASE: &str = "four+words+that+never+meet";

struct Answer {
    status: StatusCode,
    location: String,
    bytes: Vec<u8>,
}

impl Answer {
    fn location(&self) -> &str {
        &self.location
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

/// A Bottleship on its own data folder, with a real key file (a backup takes it).
struct Server {
    app: Router,
    auth: Auth,
    db: bottleship::db::Db,
    cookie: Option<String>,
}

impl Server {
    async fn on(dir: &Path) -> Self {
        let config = Config::with_data_dir(dir);
        let db = bottleship::db::open(&config).await.unwrap();
        let auth = Auth::new(db.clone(), SecretKey::load_or_create(dir).unwrap());
        // #497: a fresh install has a setup code (none once there is an Admin).
        auth.issue_setup_code(now(), Some(SETUP_CODE.to_string()))
            .await
            .unwrap();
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
            caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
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
            db,
            cookie: None,
        }
    }

    async fn send(
        &mut self,
        method: Method,
        path: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> Answer {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", HOST)
            .header("sec-fetch-site", "same-origin");
        if !content_type.is_empty() {
            request = request.header("content-type", content_type);
        }
        if let Some(cookie) = &self.cookie {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(body)).unwrap();
        let peer: SocketAddr = "192.168.1.20:50000".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        for set in headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            if set.starts_with("bottleship_session=") {
                self.cookie = (!set.contains("Max-Age=0"))
                    .then(|| set.split(';').next().unwrap().to_string());
            }
        }
        Answer {
            status,
            location: headers
                .get("location")
                .map(|at| at.to_str().unwrap().to_string())
                .unwrap_or_default(),
            bytes,
        }
    }

    async fn post(&mut self, path: &str, form: &str) -> Answer {
        self.send(
            Method::POST,
            path,
            "application/x-www-form-urlencoded",
            form.as_bytes().to_vec(),
        )
        .await
    }

    async fn sign_in(&mut self, code: Option<&TotpSecret>, at: i64) -> Answer {
        let first = self
            .post(
                "/login",
                &format!("username=Sam&password={}", PASSWORD.replace(' ', "+")),
            )
            .await;
        let Some(secret) = code else {
            return first;
        };
        let page = first.text();
        let pending = page
            .split("name=\"pending\" value=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("no code step: {page}"))
            .to_string();
        let code = secret.code_at(at).unwrap();
        self.post("/login/code", &format!("pending={pending}&code={code}"))
            .await
    }
}

/// Sam, an admin, with two-factor set up (through Bottleship's own calls). Gives
/// Sam's secret and recovery codes.
async fn sam_with_two_factor(server: &Server) -> (TotpSecret, Vec<String>) {
    let auth = &server.auth;
    auth.create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    let from = "192.168.1.20".parse().unwrap();
    let LoginOutcome::LoggedIn(done) = auth
        .start_login("Sam", PASSWORD, from, now())
        .await
        .unwrap()
    else {
        panic!("expected Sam to be signed in");
    };
    let bottleship::auth::Session::Admin(admin) = &done.session else {
        panic!("expected an admin");
    };
    let SetUpStart::Started(details) = auth
        .start_second_step(&admin.as_member(), now())
        .await
        .unwrap()
    else {
        panic!("expected set-up to start");
    };
    let code = details.secret.code_at(now()).unwrap();
    let SetUpConfirm::Done { recovery_codes, .. } = auth
        .confirm_second_step(&done.token, &code, from, now())
        .await
        .unwrap()
    else {
        panic!("expected set-up to finish");
    };
    (details.secret, recovery_codes)
}

/// Sam, signed in with two-factor, with a backup passphrase set. Gives the
/// recovery codes: each is a good code the test can use at once.
async fn ready(server: &mut Server) -> Vec<String> {
    let (secret, codes) = sam_with_two_factor(server).await;
    let signed_in = server.sign_in(Some(&secret), now() + 30).await;
    assert_eq!(signed_in.status, StatusCode::SEE_OTHER);
    let form = format!("passphrase={PASSPHRASE}&passphrase_again={PASSPHRASE}");
    let saved = server.post("/admin/backups/passphrase", &form).await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.text());
    codes
}

/// The sign-in is long enough ago for the password to be asked again.
async fn an_hour_later(server: &Server) {
    run(server, "UPDATE sessions SET created_at = created_at - 3600").await;
}

async fn run(server: &Server, sql: &'static str) {
    server.db.call(move |db| db.execute(sql, [])).await.unwrap();
}

const DOWNLOAD: &str = "/admin/backups/download";

fn is_backup(answer: &Answer) -> bool {
    answer.status == StatusCode::OK && answer.bytes.starts_with(b"BTLSBK01")
}

#[tokio::test]
async fn a_code_is_asked_every_time_and_works_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let codes = ready(&mut server).await;

    // Just signed in, so no password; the code all the same.
    let asked = server.post(DOWNLOAD, "website_files=yes").await;
    assert!(!is_backup(&asked));
    let page = asked.text();
    assert!(page.contains("name=\"confirm_code\""), "{page}");
    assert!(!page.contains("name=\"confirm_it_is_you\""));
    assert!(page.contains("name=\"website_files\" value=\"yes\""));

    let wrong = server
        .post(DOWNLOAD, "website_files=yes&confirm_code=000000")
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);

    let good = format!("website_files=yes&confirm_code={}", codes[0]);
    assert!(is_backup(&server.post(DOWNLOAD, &good).await));
    // The same code again, and no code: neither.
    assert_eq!(
        server.post(DOWNLOAD, &good).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(!is_backup(
        &server.post(DOWNLOAD, "website_files=yes").await
    ));
}

#[tokio::test]
async fn later_it_asks_for_the_password_too_and_a_wrong_one_uses_up_no_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let codes = ready(&mut server).await;
    an_hour_later(&server).await;

    let page = server.post(DOWNLOAD, "website_files=yes").await.text();
    assert!(page.contains("name=\"confirm_code\"") && page.contains("name=\"confirm_it_is_you\""));

    let code = &codes[0];
    let wrong = server
        .post(
            DOWNLOAD,
            &format!("confirm_it_is_you=nope&confirm_code={code}"),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    // A code can't make up for a missing password.
    let no_password = server.post(DOWNLOAD, &format!("confirm_code={code}")).await;
    assert!(!is_backup(&no_password));

    let password = PASSWORD.replace(' ', "+");
    let right = server
        .post(
            DOWNLOAD,
            &format!("confirm_it_is_you={password}&confirm_code={code}"),
        )
        .await;
    assert!(is_backup(&right), "{}", right.text());
}

#[tokio::test]
async fn wrong_codes_run_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let codes = ready(&mut server).await;
    for _ in 0..3 {
        server.post(DOWNLOAD, "confirm_code=000000").await;
    }
    let right = server
        .post(DOWNLOAD, &format!("confirm_code={}", codes[0]))
        .await;
    assert_eq!(right.status, StatusCode::UNAUTHORIZED);
    assert!(!is_backup(&right));
}

#[tokio::test]
async fn a_passkey_counts_for_one_change_and_not_for_long() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    ready(&mut server).await;

    // A passkey used for an ordinary change is no proof for this one.
    run(
        &server,
        "UPDATE sessions SET confirmed_at = strftime('%s', 'now')",
    )
    .await;
    assert!(!is_backup(&server.post(DOWNLOAD, "").await));

    run(
        &server,
        "UPDATE sessions SET passkey_proof_at = strftime('%s', 'now') - 180",
    )
    .await;
    assert!(!is_backup(&server.post(DOWNLOAD, "").await), "too old");

    run(
        &server,
        "UPDATE sessions SET passkey_proof_at = CAST(strftime('%s', 'now') AS INTEGER)",
    )
    .await;
    assert!(is_backup(&server.post(DOWNLOAD, "").await));
    assert!(!is_backup(&server.post(DOWNLOAD, "").await), "used up");
}

#[tokio::test]
async fn a_password_alone_cannot_swap_the_second_step_for_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let codes = ready(&mut server).await;
    let password = PASSWORD.replace(' ', "+");

    // Turning codes off.
    let off = server
        .post(
            "/account/two-factor/remove",
            &format!("remove_password={password}"),
        )
        .await;
    assert!(
        off.text().contains("name=\"confirm_code\""),
        "{}",
        off.text()
    );

    // Adding a passkey.
    let passkey = format!("passkey_name=Mine&passkey_proof={password}");
    let refused = server.post("/account/passkeys/start", &passkey).await;
    assert!(
        refused.text().contains("That code is not right"),
        "{}",
        refused.text()
    );
    let allowed = server
        .post(
            "/account/passkeys/start",
            &format!("{passkey}&passkey_code={}", codes[0]),
        )
        .await;
    assert!(
        !allowed.text().contains("That code is not right"),
        "{}",
        allowed.text()
    );
}

#[tokio::test]
async fn making_a_co_admin_asks_but_an_ordinary_rank_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let codes = ready(&mut server).await;
    let robin =
        "username=Robin&password=another+long+password&password_again=another+long+password";

    let asked = server
        .post("/admin/users/new", &format!("{robin}&rank=co_admin"))
        .await;
    assert!(
        asked.text().contains("name=\"confirm_code\""),
        "{}",
        asked.text()
    );
    let made = server
        .post("/admin/users/new", &format!("{robin}&rank=user"))
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.text());

    let id: i64 = server
        .db
        .call(|db| {
            db.query_row(
                "SELECT id FROM accounts WHERE username = 'Robin'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    let form = format!("id={id}&rank=co_admin");

    let asked = server.post("/admin/users", &form).await.text();
    assert!(asked.contains("name=\"confirm_code\""), "{asked}");
    let raised = server
        .post("/admin/users", &format!("{form}&confirm_code={}", codes[0]))
        .await;
    assert_eq!(raised.status, StatusCode::SEE_OTHER);
    assert_eq!(raised.location(), "/admin/users?notice=saved");
    // Saving the row again raises nobody.
    let again = server.post("/admin/users", &form).await;
    assert_eq!(again.status, StatusCode::SEE_OTHER);
}
