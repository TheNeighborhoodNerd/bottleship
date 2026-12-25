//! Roadmap step 14 (Backups), from a browser's side: the Backups page, a
//! backup downloaded from it, and that backup restored on a fresh Bottleship from
//! the first-run screen. Through Bottleship's real router.
//!
//! "Done when": a backup restored onto a fresh install brings back every
//! user, website, dashboard and setting, including the key file that locks
//! two-factor secrets. Signing in with two-factor afterwards is the proof.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, LoginOutcome, SecretKey, SetUpConfirm, SetUpStart, TotpSecret};
use bottleship::config::Config;
use bottleship::web::{AppState, now, router};
use http_body_util::BodyExt;
use tower::ServiceExt;

const HOST: &str = "bottleship.lan:8585";
const PASSWORD: &str = "correct horse battery";
const SETUP_CODE: &str = "TEST-CODE-0000-ABCD";
const PASSPHRASE: &str = "four words that never meet";
const BOUNDARY: &str = "bottleshiptestboundary";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    bytes: Vec<u8>,
}

impl Answer {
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
            headers,
            bytes,
        }
    }

    async fn get(&mut self, path: &str) -> Answer {
        self.send(Method::GET, path, "", Vec::new()).await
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

fn multipart(passphrase: &str, file: Option<&[u8]>) -> (String, Vec<u8>) {
    multipart_with_code(SETUP_CODE, passphrase, file)
}

/// The first-run restore form, with the setup code in its first box.
fn multipart_with_code(code: &str, passphrase: &str, file: Option<&[u8]>) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"restore_setup_code\"\r\n\r\n{code}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"passphrase\"\r\n\r\n{passphrase}\r\n"
        )
        .as_bytes(),
    );
    let (name, bytes) = match file {
        Some(bytes) => ("bottleship-backup.bottleship-backup", bytes),
        None => ("", &b""[..]),
    };
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"backup\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

#[tokio::test]
async fn changing_backups_or_downloading_one_needs_two_factor() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    server
        .auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    assert_eq!(
        server.sign_in(None, now()).await.status,
        StatusCode::SEE_OTHER
    );

    let page = server.get("/admin/backups").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.text()
            .contains("Only an admin who signed in with two-factor")
    );
    assert!(
        server
            .get("/admin")
            .await
            .text()
            .contains("href=\"/admin/backups\"")
    );

    for (path, form) in [
        (
            "/admin/backups/passphrase",
            "passphrase=a+long+enough+one&passphrase_again=a+long+enough+one",
        ),
        (
            "/admin/backups/schedule",
            "schedule=daily&time=03%3A00&website_files=yes",
        ),
        ("/admin/backups/download", "website_files=yes"),
    ] {
        let refused = server.post(path, form).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }
    let backups =
        bottleship::backup::Backups::new(server.db.clone(), server.auth.backup_sealer(), None);
    let settings = backups.settings().await.unwrap();
    assert!(!settings.has_passphrase && !settings.daily);
}

#[tokio::test]
async fn a_downloaded_backup_restores_on_a_fresh_bottleship_from_the_first_run_screen() {
    let old_dir = tempfile::tempdir().unwrap();
    let mut old = Server::on(old_dir.path()).await;
    let (secret, recovery) = sam_with_two_factor(&old).await;
    let signed_in = old.sign_in(Some(&secret), now() + 30).await;
    assert_eq!(
        signed_in.status,
        StatusCode::SEE_OTHER,
        "{}",
        signed_in.text()
    );

    // No passphrase yet: no download button, and the page says why.
    let page = old.get("/admin/backups").await.text();
    assert!(page.contains("No passphrase is set yet"));
    assert!(!page.contains("Back up and download"));
    assert!(page.contains("nobody can open the backups"));

    // The passphrase rules, then a good one.
    let short = old
        .post(
            "/admin/backups/passphrase",
            "passphrase=short&passphrase_again=short",
        )
        .await;
    assert!(short.text().contains("at least 12 characters"));
    let differ = old
        .post(
            "/admin/backups/passphrase",
            "passphrase=a+long+enough+one&passphrase_again=a+long+enough+two",
        )
        .await;
    assert!(differ.text().contains("The two passphrases are different"));
    let form = format!(
        "passphrase={0}&passphrase_again={0}",
        PASSPHRASE.replace(' ', "+")
    );
    let saved = old.post("/admin/backups/passphrase", &form).await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    assert!(
        old.get("/admin/backups?notice=passphrase_saved")
            .await
            .text()
            .contains("Passphrase saved.")
    );

    // A bad time is explained; a good schedule is kept.
    let bad = old
        .post(
            "/admin/backups/schedule",
            "schedule=daily&time=25%3A00&website_files=no",
        )
        .await;
    assert!(bad.text().contains("like 03:00"));
    // The schedule's form is always in view, so the problem sits beside it (#524).
    assert!(
        bad.text().contains("name=\"time\"") && !bad.text().contains("change-fold"),
        "{}",
        bad.text()
    );
    let good = old
        .post(
            "/admin/backups/schedule",
            "schedule=daily&time=04%3A30&website_files=no",
        )
        .await;
    assert_eq!(good.status, StatusCode::SEE_OTHER);
    let page = old.get("/admin/backups").await.text();
    assert!(page.contains("value=\"04:30\""));
    // The form shows what is saved: daily, at 04:30 (no folded summary).
    assert!(page.contains("value=\"daily\" checked"), "{page}");
    assert!(page.contains("same disk as Bottleship's data"));

    // Download.
    let download = old
        .post(
            "/admin/backups/download",
            &format!("website_files=yes&confirm_code={}", recovery[1]),
        )
        .await;
    assert_eq!(download.status, StatusCode::OK);
    let disposition = download.headers["content-disposition"].to_str().unwrap();
    assert!(disposition.starts_with("attachment; filename=\"bottleship-backup-"));
    assert!(disposition.ends_with(".bottleship-backup\""));
    assert_eq!(download.headers["cache-control"], "no-store");
    let backup = download.bytes;
    assert!(backup.starts_with(b"BTLSBK01"));
    // Each change, and the download, is in the activity log under Sam's
    // name; the passphrase itself is never written there.
    let log = old.get("/admin/activity").await.text();
    for event in [
        "Set the backup passphrase",
        "Changed the backup schedule",
        "Downloaded a backup",
    ] {
        assert!(log.contains(event), "{event}");
    }
    assert!(log.contains("04:30"));
    assert!(!log.contains(&PASSPHRASE.replace(' ', "+")) && !log.contains(PASSPHRASE));

    // Nothing is left behind in the data folder.
    let work = old_dir.path().join(bottleship::backup::make::WORK);
    assert!(!work.exists() || work.read_dir().unwrap().next().is_none());

    // A fresh Bottleship: the first-run screen offers a restore.
    let new_dir = tempfile::tempdir().unwrap();
    let mut new = Server::on(new_dir.path()).await;
    let setup = new.get("/setup").await.text();
    assert!(setup.contains("Or restore from a backup"));
    assert!(setup.contains("enctype=\"multipart/form-data\""));

    // A wrong passphrase: explained, nothing staged.
    let (kind, body) = multipart("not the passphrase", Some(&backup));
    let wrong = new.send(Method::POST, "/setup/restore", &kind, body).await;
    assert_eq!(wrong.status, StatusCode::OK);
    assert!(
        wrong.text().contains("The passphrase is wrong"),
        "{}",
        wrong.text()
    );
    assert!(!bottleship::backup::restore::is_staged(new_dir.path()));

    // No file, and a file that isn't a backup.
    let (kind, body) = multipart(PASSPHRASE, None);
    let none = new.send(Method::POST, "/setup/restore", &kind, body).await;
    assert!(none.text().contains("Choose a backup file"));
    let (kind, body) = multipart(PASSPHRASE, Some(b"PK\x03\x04 a zip, not a backup"));
    let zip = new.send(Method::POST, "/setup/restore", &kind, body).await;
    assert!(zip.text().contains("This file is not a Bottleship backup"));

    // The right passphrase.
    let (kind, body) = multipart(PASSPHRASE, Some(&backup));
    let done = new.send(Method::POST, "/setup/restore", &kind, body).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text());
    assert!(done.text().contains("The backup is checked and in place"));
    assert!(bottleship::backup::restore::is_staged(new_dir.path()));

    // Bottleship starts again (as `serve` does): the backup goes in place first.
    new.db.close().await;
    drop(new);
    bottleship::backup::restore::apply_staged(new_dir.path())
        .unwrap()
        .unwrap();
    let mut again = Server::on(new_dir.path()).await;
    // Once the database is open, the restore goes in the log (once).
    bottleship::backup::restore::log_restore(new_dir.path(), &again.auth, now())
        .await
        .unwrap();
    bottleship::backup::restore::log_restore(new_dir.path(), &again.auth, now())
        .await
        .unwrap();
    // Sam's two-factor still works: the key file came back. (A few minutes
    // on, since codes used before the backup stay used.)
    let later = now() + 300;
    let from = "192.168.1.20".parse().unwrap();
    let LoginOutcome::CodeNeeded { pending } = again
        .auth
        .start_login("Sam", PASSWORD, from, later)
        .await
        .unwrap()
    else {
        panic!("expected Sam to be asked for a code");
    };
    let code = secret.code_at(later).unwrap();
    let finished = again
        .auth
        .finish_login_with_code(&pending, &code, from, later)
        .await
        .unwrap();
    assert!(
        matches!(finished, bottleship::auth::CodeOutcome::LoggedIn(_)),
        "{finished:?}"
    );
    // In the browser, with one of the recovery codes from before.
    let first = again
        .post(
            "/login",
            &format!("username=Sam&password={}", PASSWORD.replace(' ', "+")),
        )
        .await
        .text();
    let pending = first
        .split("name=\"pending\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    let back = again
        .post(
            "/login/code",
            &format!("pending={pending}&code={}", recovery[0]),
        )
        .await;
    assert_eq!(back.status, StatusCode::SEE_OTHER, "{}", back.text());
    assert_eq!(again.get("/admin").await.status, StatusCode::OK);
    let log = again.get("/admin/activity").await.text();
    assert_eq!(log.matches("A backup was restored").count(), 1);
    // The schedule came back too.
    let page = again.get("/admin/backups").await.text();
    assert!(page.contains("value=\"04:30\""));
    assert!(page.contains("A passphrase is set."));
    // And the first-run screen is over.
    let (kind, body) = multipart(PASSPHRASE, Some(&backup));
    let over = again
        .send(Method::POST, "/setup/restore", &kind, body)
        .await;
    assert_eq!(over.status, StatusCode::SEE_OTHER);
    assert!(!bottleship::backup::restore::is_staged(new_dir.path()));
}

#[tokio::test]
async fn once_bottleship_has_an_admin_the_restore_form_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    server
        .auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    let (kind, body) = multipart(PASSPHRASE, Some(b"anything"));
    let refused = server
        .send(Method::POST, "/setup/restore", &kind, body)
        .await;
    assert_eq!(refused.status, StatusCode::SEE_OTHER);
    assert_eq!(refused.headers["location"], "/login");
    assert!(!bottleship::backup::restore::is_staged(dir.path()));
}

#[tokio::test]
async fn an_over_long_passphrase_is_refused_without_reading_it_all() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let huge = "x".repeat(bottleship::backup::lock::MAX_PASSPHRASE_BYTES + 1);
    let (kind, body) = multipart(&huge, Some(b"anything"));
    let refused = server
        .send(Method::POST, "/setup/restore", &kind, body)
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.text().contains("The passphrase is too long"));
    assert!(!bottleship::backup::restore::is_staged(dir.path()));
}

/// A restore that finished first wins over a first admin made just after:
/// the admin form doesn't make a second, competing install.
#[tokio::test]
async fn no_first_admin_is_made_once_a_restore_is_waiting() {
    let old_dir = tempfile::tempdir().unwrap();
    let mut old = Server::on(old_dir.path()).await;
    let (secret, recovery) = sam_with_two_factor(&old).await;
    old.sign_in(Some(&secret), now() + 30).await;
    let form = format!(
        "passphrase={0}&passphrase_again={0}",
        PASSPHRASE.replace(' ', "+")
    );
    old.post("/admin/backups/passphrase", &form).await;
    let backup = old
        .post(
            "/admin/backups/download",
            &format!("website_files=yes&confirm_code={}", recovery[1]),
        )
        .await
        .bytes;

    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let (kind, body) = multipart(PASSPHRASE, Some(&backup));
    let done = server
        .send(Method::POST, "/setup/restore", &kind, body)
        .await;
    assert!(done.text().contains("The backup is checked and in place"));

    let made = server
        .post(
            "/setup",
            &format!(
                "setup_code={SETUP_CODE}&username=Robin&password=another+long+one&password_again=another+long+one"
            ),
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER);
    assert_eq!(made.headers["location"], "/login");
    assert!(server.auth.needs_first_admin().await.unwrap());
    assert!(bottleship::backup::restore::is_staged(dir.path()));
}

/// Wrong passphrases on the first-run restore count against the address:
/// five in 15 minutes, then it waits, even with the right passphrase (#13).
#[tokio::test]
async fn wrong_passphrases_on_the_first_run_restore_are_limited() {
    let old_dir = tempfile::tempdir().unwrap();
    let old = Server::on(old_dir.path()).await;
    let backups = bottleship::backup::Backups::new(old.db.clone(), old.auth.backup_sealer(), None);
    backups.set_passphrase(PASSPHRASE.into()).await.unwrap();
    let download = backups.make_for_download(false, now()).await.unwrap();
    let backup = std::fs::read(&download.path).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mut new = Server::on(dir.path()).await;
    for _ in 0..5 {
        let (kind, body) = multipart("not the passphrase", Some(&backup));
        let wrong = new.send(Method::POST, "/setup/restore", &kind, body).await;
        assert_eq!(wrong.status, StatusCode::OK);
        assert!(wrong.text().contains("The passphrase is wrong"));
    }
    // Now even the right passphrase waits.
    let (kind, body) = multipart(PASSPHRASE, Some(&backup));
    let blocked = new.send(Method::POST, "/setup/restore", &kind, body).await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(!bottleship::backup::restore::is_staged(dir.path()));
}

#[tokio::test]
async fn restore_needs_the_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let (kind, body) = multipart_with_code("", PASSPHRASE, Some(b"anything"));
    let refused = server
        .send(Method::POST, "/setup/restore", &kind, body)
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(
        refused.text().contains("That isn&#39;t the setup code")
            || refused.text().contains("That isn't the setup code")
    );
    let (kind, body) = multipart_with_code("WRONG-CODE-0000", PASSPHRASE, Some(b"anything"));
    let refused = server
        .send(Method::POST, "/setup/restore", &kind, body)
        .await;
    assert!(refused.text().contains("setup code"));
    assert!(!bottleship::backup::restore::is_staged(dir.path()));
    // Wrong codes are counted: the sixth try waits, even with the right code.
    for _ in 0..4 {
        let (kind, body) = multipart_with_code("WRONG-CODE-0000", PASSPHRASE, Some(b"x"));
        server
            .send(Method::POST, "/setup/restore", &kind, body)
            .await;
    }
    let (kind, body) = multipart(PASSPHRASE, Some(b"x"));
    let waits = server
        .send(Method::POST, "/setup/restore", &kind, body)
        .await;
    assert_eq!(waits.status, StatusCode::TOO_MANY_REQUESTS);
}

/// A restore that fails (wrong passphrase) leaves the code for the next try;
/// a staged restore uses it up.
#[tokio::test]
async fn failed_restore_keeps_the_code() {
    let old_dir = tempfile::tempdir().unwrap();
    let old = Server::on(old_dir.path()).await;
    let backups = bottleship::backup::Backups::new(old.db.clone(), old.auth.backup_sealer(), None);
    backups.set_passphrase(PASSPHRASE.into()).await.unwrap();
    let download = backups.make_for_download(false, now()).await.unwrap();
    let backup = std::fs::read(&download.path).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mut new = Server::on(dir.path()).await;
    let (kind, body) = multipart("not the passphrase", Some(&backup));
    let wrong = new.send(Method::POST, "/setup/restore", &kind, body).await;
    assert!(wrong.text().contains("The passphrase is wrong"));
    // The code still works (typed loosely).
    let (kind, body) = multipart_with_code("test code 0000 abcd", PASSPHRASE, Some(&backup));
    let done = new.send(Method::POST, "/setup/restore", &kind, body).await;
    assert!(
        done.text().contains("The backup is checked and in place"),
        "{}",
        done.text()
    );
    assert!(bottleship::backup::restore::is_staged(dir.path()));
    // Used up now.
    let again = new
        .auth
        .check_setup_code(SETUP_CODE, "192.168.1.30".parse().unwrap(), now())
        .await
        .unwrap();
    assert_eq!(again, bottleship::auth::setup_code::Checked::Wrong);
}

// ----- #497 review: a stranger can't hold up the owner's set-up ---------------

/// A request whose body arrives in pieces, as the test chooses. Gives the
/// sender that feeds it, and the pending answer.
fn slow_request(
    app: &Router,
    path: &str,
    content_type: &str,
) -> (
    tokio::sync::mpsc::Sender<Result<Vec<u8>, std::io::Error>>,
    tokio::task::JoinHandle<StatusCode>,
) {
    let (feed, pieces) = tokio::sync::mpsc::channel(8);
    let stream = futures_util::stream::unfold(pieces, |mut pieces| async move {
        pieces.recv().await.map(|item| (item, pieces))
    });
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header("host", HOST)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", content_type)
        .body(Body::from_stream(stream))
        .unwrap();
    let peer: SocketAddr = "192.168.1.66:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let app = app.clone();
    let handle = tokio::spawn(async move { app.oneshot(request).await.unwrap().status() });
    (feed, handle)
}

fn field_start(name: &str) -> String {
    format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n")
}

fn owner_form() -> String {
    format!(
        "setup_code={SETUP_CODE}&username=Sam&password={0}&password_again={0}",
        PASSWORD.replace(' ', "+")
    )
}

/// A stranger whose restore body never gets as far as the code holds nothing:
/// the owner's set-up goes straight through.
#[tokio::test]
async fn a_restore_with_a_stalled_body_does_not_hold_up_the_owner() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let kind = format!("multipart/form-data; boundary={BOUNDARY}");
    let (feed, stranger) = slow_request(&server.app, "/setup/restore", &kind);
    // The code box opens and then nothing more arrives.
    feed.send(Ok(
        format!("{}WRO", field_start("restore_setup_code")).into_bytes()
    ))
    .await
    .unwrap();
    tokio::task::yield_now().await;

    let made = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        server.post("/setup", &owner_form()),
    )
    .await
    .expect("the owner's set-up must not wait for the stranger");
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.text());
    drop(feed);
    let _ = stranger.await;
}

/// A restore that has the right code and is still arriving is a restore under
/// way: set-up (and a second restore) are told so at once, never kept waiting.
#[tokio::test]
async fn a_restore_under_way_is_answered_at_once_not_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let kind = format!("multipart/form-data; boundary={BOUNDARY}");
    let (feed, restoring) = slow_request(&server.app, "/setup/restore", &kind);
    feed.send(Ok(format!(
        "{}{SETUP_CODE}\r\n{}half of a passphr",
        field_start("restore_setup_code"),
        field_start("passphrase")
    )
    .into_bytes()))
        .await
        .unwrap();
    // Let the restore take its turn.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    let told = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        server.post("/setup", &owner_form()),
    )
    .await
    .expect("set-up must not wait for a restore");
    assert_eq!(told.status, StatusCode::CONFLICT, "{}", told.text());
    assert!(told.text().contains("A restore is under way"));
    assert!(server.auth.needs_first_admin().await.unwrap());

    let (kind, body) = multipart(PASSPHRASE, Some(b"x"));
    let second = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        server.send(Method::POST, "/setup/restore", &kind, body),
    )
    .await
    .expect("a second restore must not wait either");
    assert!(second.text().contains("A restore is under way"));
    drop(feed);
    let _ = restoring.await;
}

/// The code is read under a time limit before anything else: a first box that
/// never finishes is answered "not the code" (see `CODE_READ_TIME`), and a
/// first box that is something else is wrong too.
#[tokio::test]
async fn a_restore_whose_first_box_is_not_the_code_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::on(dir.path()).await;
    let kind = format!("multipart/form-data; boundary={BOUNDARY}");
    let body = format!(
        "{}{PASSPHRASE}\r\n--{BOUNDARY}--\r\n",
        field_start("passphrase")
    );
    let refused = server
        .send(Method::POST, "/setup/restore", &kind, body.into_bytes())
        .await;
    assert!(refused.text().contains("setup code"), "{}", refused.text());
    assert!(!bottleship::backup::restore::is_staged(dir.path()));
}
