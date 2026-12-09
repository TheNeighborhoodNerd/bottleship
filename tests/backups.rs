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
            visits: bottleship::visits::Visits::new(),
            updates: bottleship::updates::Updates::new(db.clone()),
            icons: bottleship::icons::Icons::new(db.clone()),
            caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
            events: bottleship::events::Events::new(db.clone()),
            library: None,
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
    let mut body = Vec::new();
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
    // The schedule's form opens to show the problem (design critique).
    assert!(
        bad.text().contains("<details class=\"change-fold\" open>"),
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
    // Folded, it says what is saved.
    assert!(page.contains("Every day at 04:30"), "{page}");
    assert!(page.contains("same disk as Bottleship's data"));

    // Download.
    let download = old
        .post("/admin/backups/download", "website_files=yes")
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
    let (secret, _) = sam_with_two_factor(&old).await;
    old.sign_in(Some(&secret), now() + 30).await;
    let form = format!(
        "passphrase={0}&passphrase_again={0}",
        PASSPHRASE.replace(' ', "+")
    );
    old.post("/admin/backups/passphrase", &form).await;
    let backup = old
        .post("/admin/backups/download", "website_files=yes")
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
            "username=Robin&password=another+long+one&password_again=another+long+one",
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
