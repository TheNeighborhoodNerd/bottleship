//! Roadmap step 16 (Email, f14), from a browser's side: the Mail page,
//! presets, and a test email. A [`Mailbox`] stands in for the mail service.
//!
//! "Done when" (first half): a test email arrives through a preset.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use bottleship::auth::{Auth, LoginOutcome, SecretKey, SetUpConfirm, SetUpStart, TotpSecret};
use bottleship::config::Config;
use bottleship::mail::{Mail, Mailbox};
use bottleship::web::{AppState, now, router};
use http_body_util::BodyExt;
use tower::ServiceExt;

const HOST: &str = "bottleship.lan:8585";
const PASSWORD: &str = "correct horse battery";
const MAIL_PASSWORD: &str = "app-password-4821";

struct Answer {
    status: StatusCode,
    location: Option<String>,
    text: String,
}

struct Server {
    app: Router,
    mail: Mail,
    mailbox: Arc<Mailbox>,
    auth: Auth,
    db: bottleship::db::Db,
    events: bottleship::events::Events,
    cookie: Option<String>,
    /// The address the browser asks for (the `Host` header).
    host: String,
    _dir: tempfile::TempDir,
}

impl Server {
    async fn new(mailbox: Mailbox) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(dir.path());
        let db = bottleship::db::open(&config).await.unwrap();
        // These tests use the optional features; they start switched on (#301).
        db.call(|db| bottleship::features::Features::ALL.write(db))
            .await
            .unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let mailbox = Arc::new(mailbox);
        let mail = Mail::new(db.clone(), auth.mail_sealer(), mailbox.clone());
        let events = bottleship::events::Events::new(db.clone());
        tokio::spawn(bottleship::alerts::keep_alerting(
            events.clone(),
            db.clone(),
            auth.git_sealer(),
            mail.clone(),
        ));
        let app = router(AppState {
            traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
            backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
            caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
            mail: mail.clone(),
            jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
            plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
            oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
            visits: bottleship::visits::Visits::new(),
            updates: bottleship::updates::Updates::new(db.clone()),
            icons: bottleship::icons::Icons::new(db.clone()),
            events: events.clone(),
            library: None,
            themes: None,
            pictures: Default::default(),
            db: db.clone(),
            auth: auth.clone(),
            home_networks: Vec::new().into(),
        });
        Self {
            app,
            mail,
            mailbox,
            auth,
            db,
            events,
            cookie: None,
            host: HOST.to_string(),
            _dir: dir,
        }
    }

    async fn send(&mut self, method: Method, path: &str, form: &str) -> Answer {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", self.host.as_str())
            .header("sec-fetch-site", "same-origin")
            .header("content-type", "application/x-www-form-urlencoded");
        if let Some(cookie) = &self.cookie {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(form.to_string())).unwrap();
        let peer: SocketAddr = "192.168.1.20:50000".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        for set in headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            if set.starts_with("bottleship_session=") {
                self.cookie = (!set.contains("Max-Age=0"))
                    .then(|| set.split(';').next().unwrap().to_string());
            }
        }
        let location = headers
            .get("location")
            .map(|value| value.to_str().unwrap().to_string());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            location,
            text: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&mut self, path: &str) -> Answer {
        self.send(Method::GET, path, "").await
    }

    async fn post(&mut self, path: &str, form: &str) -> Answer {
        self.send(Method::POST, path, form).await
    }

    /// Sam, signed in. With two-factor if `secret` is given.
    async fn sign_in(&mut self, secret: Option<&TotpSecret>, at: i64) {
        let first = self
            .post(
                "/login",
                &format!("username=Sam&password={}", PASSWORD.replace(' ', "+")),
            )
            .await;
        let Some(secret) = secret else {
            assert_eq!(first.status, StatusCode::SEE_OTHER, "{}", first.text);
            return;
        };
        let pending = first
            .text
            .split("name=\"pending\" value=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .to_string();
        let code = secret.code_at(at).unwrap();
        let done = self
            .post("/login/code", &format!("pending={pending}&code={code}"))
            .await;
        assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.text);
    }

    /// Sam the Admin, with two-factor set up.
    async fn sam_with_two_factor(&self) -> TotpSecret {
        let auth = &self.auth;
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
        let SetUpConfirm::Done { .. } = auth
            .confirm_second_step(&done.token, &code, from, now())
            .await
            .unwrap()
        else {
            panic!("expected set-up to finish");
        };
        details.secret
    }

    /// Saves Outlook through the page.
    async fn save_outlook(&mut self) -> Answer {
        self.post(
            "/admin/mail",
            &format!(
                "preset=outlook&host=&port=&security=&username=sam%40example.com&password={MAIL_PASSWORD}&from_address=sam%40example.com&from_name=Sam%27s+Bottleship"
            ),
        )
        .await
    }
}

#[tokio::test]
async fn the_mail_page_needs_two_factor_to_change_anything() {
    let mut server = Server::new(Mailbox::default()).await;
    server
        .auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    server.sign_in(None, now()).await;

    let page = server.get("/admin/mail").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    assert!(
        page.text
            .contains("Only an admin who signed in with two-factor")
    );
    assert!(
        server
            .get("/admin")
            .await
            .text
            .contains("href=\"/admin/mail\"")
    );

    for (path, form) in [
        (
            "/admin/mail",
            "preset=outlook&username=a&password=b&from_address=a%40b.c",
        ),
        ("/admin/mail/test", "to=robin%40example.com"),
        ("/admin/mail/forget", ""),
    ] {
        assert_eq!(
            server.post(path, form).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    assert!(!server.mail.is_set_up().await.unwrap());
}

#[tokio::test]
async fn choosing_a_preset_fills_in_the_server() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;

    let page = server.get("/admin/mail?preset=outlook").await.text;
    assert!(page.contains("value=\"smtp-mail.outlook.com\""), "{page}");
    assert!(page.contains("value=\"587\""));
    // Saving with the server left blank takes the preset's.
    assert_eq!(
        server.save_outlook().await.location.as_deref(),
        Some("/admin/mail?notice=saved")
    );
    let settings = server.mail.settings().await.unwrap().unwrap();
    assert_eq!(
        (settings.host.as_str(), settings.port),
        ("smtp-mail.outlook.com", 587)
    );
}

#[tokio::test]
async fn a_test_email_arrives() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;

    let sent = server
        .post("/admin/mail/test", "to=robin%40example.com")
        .await;
    assert_eq!(
        sent.location.as_deref(),
        Some("/admin/mail?notice=test_sent"),
        "{}",
        sent.text
    );
    let messages = server.mailbox.sent();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].text.contains("robin@example.com"));
    assert!(messages[0].text.contains("Bottleship test email"));
    assert_eq!(messages[0].connection.host, "smtp-mail.outlook.com");
    assert_eq!(messages[0].connection.password, MAIL_PASSWORD);

    let log = server.get("/admin/activity").await.text;
    assert!(log.contains("Changed the mail settings"));
    assert!(log.contains("Sent a test email"));
    assert!(!log.contains(MAIL_PASSWORD));

    // Forgetting it: no settings, no password.
    assert_eq!(
        server
            .post("/admin/mail/forget", "")
            .await
            .location
            .as_deref(),
        Some("/admin/mail?notice=forgotten")
    );
    assert!(!server.mail.is_set_up().await.unwrap());
}

#[tokio::test]
async fn the_password_box_is_never_filled_in_again() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    // A saved service shows one line and an Edit link; the form opens from there.
    let page = server.get("/admin/mail?edit=1").await.text;
    assert!(!page.contains(MAIL_PASSWORD));
    assert!(page.contains("A password is saved"));
    // Saving again without one keeps the saved password.
    let again = server
        .post(
            "/admin/mail",
            "preset=outlook&host=&port=&security=&username=sam%40example.com&password=&from_address=sam%40example.com&from_name=",
        )
        .await;
    assert_eq!(
        again.location.as_deref(),
        Some("/admin/mail?notice=saved"),
        "{}",
        again.text
    );
    server
        .post("/admin/mail/test", "to=robin%40example.com")
        .await;
    assert_eq!(server.mailbox.sent()[0].connection.password, MAIL_PASSWORD);
}

#[tokio::test]
async fn the_first_save_needs_a_password_and_a_from_address() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    let refused = server
        .post(
            "/admin/mail",
            "preset=other&host=&port=587&security=starttls&username=sam&password=&from_address=not+an+address&from_name=",
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(
        refused.text.contains("Type the mail service&#39;s server")
            || refused.text.contains("Type the mail service's server"),
        "{}",
        refused.text
    );
    assert!(
        refused
            .text
            .contains("Type the password for the mail service")
    );
    assert!(refused.text.contains("not an email address"));
    assert!(!server.mail.is_set_up().await.unwrap());
}

#[tokio::test]
async fn a_failed_test_explains_itself() {
    let mut server = Server::new(Mailbox::failing(
        "535 5.7.8 Username and Password not accepted",
    ))
    .await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    let failed = server
        .post("/admin/mail/test", "to=robin%40example.com")
        .await;
    assert_eq!(
        failed.location.as_deref(),
        Some("/admin/mail?notice=test_failed")
    );
    let page = server.get("/admin/mail?notice=test_failed").await.text;
    assert!(
        page.contains("535 5.7.8 Username and Password not accepted"),
        "{page}"
    );
}

#[tokio::test]
async fn a_test_email_needs_an_address() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    let refused = server.post("/admin/mail/test", "to=nobody").await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.text.contains("not an email address"));
    assert!(server.mailbox.sent().is_empty());
}

/// Test emails count with invite emails, ten an hour (#390): a stolen admin
/// session can't send a stream of mail through the Admin's account.
#[tokio::test]
async fn test_emails_are_ten_an_hour() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    for _ in 0..10 {
        let sent = server
            .post("/admin/mail/test", "to=robin%40example.com")
            .await;
        assert_eq!(
            sent.location.as_deref(),
            Some("/admin/mail?notice=test_sent"),
            "{}",
            sent.text
        );
    }
    let refused = server
        .post("/admin/mail/test", "to=robin%40example.com")
        .await;
    assert_eq!(
        refused.location.as_deref(),
        Some("/admin/mail?notice=test_too_many")
    );
    assert_eq!(server.mailbox.sent().len(), 10);
}

/// The saved password never goes to a server it wasn't typed for (a review
/// of step 16): otherwise an admin could point Bottleship at a server of their own
/// and collect the mail password someone else typed.
#[tokio::test]
async fn changing_the_server_or_username_needs_the_password_again() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    for form in [
        "preset=other&host=mail.thief.example&port=587&security=starttls&username=sam%40example.com&password=&from_address=sam%40example.com&from_name=",
        "preset=outlook&host=smtp-mail.outlook.com&port=2525&security=starttls&username=sam%40example.com&password=&from_address=sam%40example.com&from_name=",
        "preset=outlook&host=smtp-mail.outlook.com&port=587&security=tls&username=sam%40example.com&password=&from_address=sam%40example.com&from_name=",
        "preset=outlook&host=smtp-mail.outlook.com&port=587&security=starttls&username=thief%40example.com&password=&from_address=sam%40example.com&from_name=",
    ] {
        let refused = server.post("/admin/mail", form).await;
        assert_eq!(refused.status, StatusCode::OK, "{form}");
        assert!(refused.text.contains("Type the password again"), "{form}");
    }
    let settings = server.mail.settings().await.unwrap().unwrap();
    assert_eq!(
        (settings.host.as_str(), settings.port),
        ("smtp-mail.outlook.com", 587)
    );
    assert_eq!(settings.username, "sam@example.com");
    // With the password typed again, it saves.
    let saved = server
        .post(
            "/admin/mail",
            &format!("preset=own&host=mail.example.org&port=587&security=starttls&username=sam&password={MAIL_PASSWORD}&from_address=sam%40example.com&from_name="),
        )
        .await;
    assert_eq!(
        saved.location.as_deref(),
        Some("/admin/mail?notice=saved"),
        "{}",
        saved.text
    );
}

// ----- email addresses on accounts (step 16, Task 3) ------------------------

/// The link in the last message sent, without the site part.
fn last_link(server: &Server, path: &str) -> String {
    let sent = server.mailbox.sent();
    let text = &sent.last().expect("a message").text;
    // Long lines in mail may be folded; join them back first.
    let joined = text.replace("=\r\n", "").replace("=3D", "=");
    let start = joined
        .find(path)
        .unwrap_or_else(|| panic!("no {path} link in: {joined}"));
    joined[start..]
        .split(|c: char| c.is_whitespace())
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_person_adds_their_address_and_confirms_it_by_the_emailed_link() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    // Bottleship learns its own address, which emailed links use.
    server.get("/admin").await;

    let page = server.get("/account").await.text;
    assert!(page.contains("No email address"), "{page}");
    let wrong = server
        .post(
            "/account/email",
            "email=sam%40example.com&email_password=nope",
        )
        .await;
    assert!(
        wrong.text.contains("That password is not right"),
        "{}",
        wrong.text
    );

    let saved = server
        .post(
            "/account/email",
            &format!(
                "email=sam%40example.com&email_password={}",
                PASSWORD.replace(' ', "+")
            ),
        )
        .await;
    assert_eq!(
        saved.location.as_deref(),
        Some("/account?notice=email_sent"),
        "{}",
        saved.text
    );
    let messages = server.mailbox.sent();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].text.contains("sam@example.com"));
    let link = last_link(&server, "/email/confirm?code=");
    assert!(
        server
            .get("/account")
            .await
            .text
            .contains("Waiting for you to open the link")
    );

    let confirmed = confirm_by_link(&mut server, &link).await;
    assert_eq!(confirmed.status, StatusCode::OK);
    assert!(
        confirmed.text.contains("Your email address is confirmed"),
        "{}",
        confirmed.text
    );
    assert!(server.get("/account").await.text.contains("Confirmed"));
    // Once only.
    assert!(
        confirm_by_link(&mut server, &link)
            .await
            .text
            .contains("This link doesn")
    );
}

#[tokio::test]
async fn without_mail_an_address_can_be_saved_but_waits() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    let saved = server
        .post(
            "/account/email",
            &format!(
                "email=sam%40example.com&email_password={}",
                PASSWORD.replace(' ', "+")
            ),
        )
        .await;
    assert_eq!(
        saved.location.as_deref(),
        Some("/account?notice=email_no_mail")
    );
    assert!(server.mailbox.sent().is_empty());
    assert!(
        server
            .get("/account?notice=email_no_mail")
            .await
            .text
            .contains("Bottleship can't send email yet")
    );
}

#[tokio::test]
async fn an_admin_sets_someones_address_and_it_is_sent_its_link() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    // Bottleship learns its own address, which emailed links use.
    server.get("/admin").await;
    let robin = {
        let from = "192.168.1.20".parse().unwrap();
        let LoginOutcome::CodeNeeded { pending } = server
            .auth
            .start_login("Sam", PASSWORD, from, now() + 90)
            .await
            .unwrap()
        else {
            panic!("expected a code step");
        };
        let code = secret.code_at(now() + 90).unwrap();
        let bottleship::auth::CodeOutcome::LoggedIn(done) = server
            .auth
            .finish_login_with_code(&pending, &code, from, now() + 90)
            .await
            .unwrap()
        else {
            panic!("expected Sam in");
        };
        let bottleship::auth::Session::TwoStepAdmin(admin) = done.session else {
            panic!("expected a two-step admin");
        };
        let bottleship::auth::NewAccountOutcome::Created(id) = server
            .auth
            .create_account(
                &admin.as_admin(),
                "Robin",
                PASSWORD,
                bottleship::auth::Role::Member,
                now(),
            )
            .await
            .unwrap()
        else {
            panic!("expected Robin");
        };
        id.get()
    };

    let users = server.get("/admin/users").await.text;
    assert!(
        users.contains(&format!("/admin/users/email?id={robin}")),
        "{users}"
    );
    let asked = server.get(&format!("/admin/users/email?id={robin}")).await;
    assert_eq!(asked.status, StatusCode::OK);
    // As if a passkey had just confirmed it's Sam (#514).
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE sessions SET passkey_proof_at = CAST(strftime('%s', 'now') AS INTEGER)",
                [],
            )
        })
        .await
        .unwrap();
    let saved = server
        .post(
            "/admin/users/email",
            &format!("id={robin}&email=robin%40example.com"),
        )
        .await;
    assert_eq!(
        saved.location.as_deref(),
        Some("/admin/users?notice=email_sent"),
        "{}",
        saved.text
    );
    assert!(server.mailbox.sent()[0].text.contains("robin@example.com"));
    let users = server.get("/admin/users").await.text;
    assert!(users.contains("robin@example.com"));
}

/// A link in an email must point at Bottleship's own address, never at whatever
/// address a visitor's request named (a review of step 16): otherwise a
/// stranger could have Bottleship email a real link that points at their site.
#[tokio::test]
async fn emailed_links_use_bottleships_own_address_not_the_visitors() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    // Sam opens the admin home: Bottleship learns its own address, bottleship.lan:8585.
    server.get("/admin").await;

    server.host = "attacker-pc.lan:8585".to_string();
    let answer = server
        .post(
            "/account/email",
            &format!(
                "email=sam%40example.com&email_password={}",
                PASSWORD.replace(' ', "+")
            ),
        )
        .await;
    let sent = server.mailbox.sent();
    assert_eq!(
        sent.len(),
        1,
        "a confirm link is still sent: {:?} {:?} {}",
        answer.status,
        answer.location,
        &answer.text[..answer.text.len().min(300)]
    );
    assert!(!sent[0].text.contains("attacker-pc"), "{}", sent[0].text);
    assert!(last_link(&server, "/email/confirm?code=").starts_with("/email/confirm"));
    assert!(
        sent[0]
            .text
            .contains("http://bottleship.lan:8585/email/confirm?code="),
        "{}",
        sent[0].text
    );
}

// ----- "Forgot your password?" (step 16, Task 4) ----------------------------

/// Mail is sent after the answer, in the background: wait for it.
async fn wait_for_mail(server: &Server, count: usize) {
    for _ in 0..100 {
        if server.mailbox.sent().len() >= count {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!(
        "expected {count} message(s), got {}",
        server.mailbox.sent().len()
    );
}

/// Sam with mail set up, Bottleship's address known, and a confirmed address.
async fn sam_with_confirmed_address(server: &mut Server) -> TotpSecret {
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    server.get("/admin").await;
    server
        .post(
            "/account/email",
            &format!(
                "email=sam%40example.com&email_password={}",
                PASSWORD.replace(' ', "+")
            ),
        )
        .await;
    let link = last_link(server, "/email/confirm?code=");
    assert!(
        confirm_by_link(server, &link)
            .await
            .text
            .contains("confirmed")
    );
    secret
}

#[tokio::test]
async fn a_person_resets_their_own_password_with_an_emailed_link() {
    let mut server = Server::new(Mailbox::default()).await;
    let sams_codes = sam_with_confirmed_address(&mut server).await;
    server.post("/logout", "").await;
    server.cookie = None;

    let sign_in = server.get("/login").await.text;
    assert!(sign_in.contains("href=\"/login/forgot\""));
    let forgot = server.get("/login/forgot").await.text;
    assert!(forgot.contains("Send me a link"), "{forgot}");

    let asked = server
        .post("/login/forgot/email", "email=SAM%40example.com")
        .await;
    assert_eq!(
        asked.location.as_deref(),
        Some("/login/forgot?notice=email_asked")
    );
    wait_for_mail(&server, 2).await;
    let link = last_link(&server, "/login/reset?code=");
    assert!(
        server.mailbox.sent()[1]
            .text
            .contains("Reset your Bottleship password")
    );

    // Opening the link changes nothing; the form does.
    let form = server.get(&link).await;
    assert_eq!(form.status, StatusCode::OK);
    assert_eq!(
        form.text.matches("autocomplete=\"new-password\"").count(),
        2
    );
    let code = link.trim_start_matches("/login/reset?code=");
    let new = "sam's brand new password";
    let done = server
        .post(
            "/login/reset",
            &format!(
                "code={code}&new_password={0}&new_password_again={0}",
                new.replace(' ', "+").replace('\'', "%27")
            ),
        )
        .await;
    assert_eq!(
        done.location.as_deref(),
        Some("/login?notice=password_reset"),
        "{}",
        done.text
    );

    // Signing in with the new password still asks for the two-factor code.
    let first = server
        .post(
            "/login",
            &format!(
                "username=Sam&password={}",
                new.replace(' ', "+").replace('\'', "%27")
            ),
        )
        .await;
    assert!(first.text.contains("name=\"pending\""), "{}", first.text);
    let _ = sams_codes;
    // The link was used up.
    assert!(server.get(&link).await.text.contains("This link doesn"));
}

#[tokio::test]
async fn an_unknown_address_gets_the_same_answer_and_no_mail() {
    let mut server = Server::new(Mailbox::default()).await;
    sam_with_confirmed_address(&mut server).await;
    let before = server.mailbox.sent().len();
    let asked = server
        .post("/login/forgot/email", "email=nobody%40example.com")
        .await;
    assert_eq!(
        asked.location.as_deref(),
        Some("/login/forgot?notice=email_asked")
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(server.mailbox.sent().len(), before);
}

#[tokio::test]
async fn without_mail_only_the_tell_an_admin_way_is_offered() {
    let mut server = Server::new(Mailbox::default()).await;
    server
        .auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    let page = server.get("/login/forgot").await.text;
    assert!(!page.contains("Send me a link"));
    assert!(page.contains("Tell an admin"));
}

#[tokio::test]
async fn telling_an_admin_shows_an_alert_they_can_act_on_or_dismiss() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    let told = server.post("/login/forgot/admin", "username=Sam").await;
    assert_eq!(
        told.location.as_deref(),
        Some("/login/forgot?notice=admin_told")
    );
    let unknown = server.post("/login/forgot/admin", "username=nobody").await;
    assert_eq!(unknown.location, told.location);

    server.sign_in(Some(&secret), now() + 30).await;
    let home = server.get("/admin").await.text;
    assert!(home.contains("Asking for a new password"), "{home}");
    assert!(home.contains("bottleship reset-password"));
    assert!(
        server
            .get("/admin/users")
            .await
            .text
            .contains("Asking for a new password")
    );
    let id = home
        .split("/admin/alerts/dismiss")
        .nth(1)
        .and_then(|rest| rest.split("name=\"id\" value=\"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    let dismissed = server
        .post("/admin/alerts/dismiss", &format!("id={id}"))
        .await;
    assert_eq!(dismissed.location.as_deref(), Some("/admin"));
    assert!(
        !server
            .get("/admin")
            .await
            .text
            .contains("Asking for a new password")
    );
}

/// Opens a confirm link the way a person does: the page, then its button.
async fn confirm_by_link(server: &mut Server, link: &str) -> Answer {
    let page = server.get(link).await;
    assert_eq!(page.status, StatusCode::OK);
    let code = link.split("code=").nth(1).unwrap().to_string();
    server.post("/email/confirm", &format!("code={code}")).await
}

/// A mail scanner opening the link (a GET) must not confirm the address.
#[tokio::test]
async fn opening_a_confirm_link_alone_confirms_nothing() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    server
        .post(
            "/account/email",
            &format!(
                "email=sam%40example.com&email_password={}",
                PASSWORD.replace(' ', "+")
            ),
        )
        .await;
    let link = last_link(&server, "/email/confirm?code=");
    let page = server.get(&link).await.text;
    assert!(page.contains("Confirm this address"), "{page}");
    assert!(
        server
            .get("/account")
            .await
            .text
            .contains("Waiting for you to open the link")
    );
    let done = confirm_by_link(&mut server, &link).await;
    assert!(
        done.text.contains("Your email address is confirmed"),
        "{}",
        done.text
    );
}

/// The address in emailed links is set on the Mail page, which needs
/// two-factor: an admin's browser naming another address can't move it.
#[tokio::test]
async fn visiting_with_another_address_does_not_move_emailed_links() {
    let mut server = Server::new(Mailbox::default()).await;
    sam_with_confirmed_address(&mut server).await;
    server.host = "attacker-pc.lan:8585".to_string();
    server.get("/admin").await;
    server.cookie = None;
    server
        .post("/login/forgot/email", "email=sam%40example.com")
        .await;
    wait_for_mail(&server, 2).await;
    let text = &server.mailbox.sent()[1].text;
    assert!(!text.contains("attacker-pc"), "{text}");
    assert!(
        text.contains("http://bottleship.lan:8585/login/reset?code="),
        "{text}"
    );
}

#[tokio::test]
async fn a_failing_mail_service_gives_the_same_answer_and_tells_the_admin() {
    let mut server = Server::new(Mailbox::default()).await;
    sam_with_confirmed_address(&mut server).await;
    // The service starts refusing.
    server
        .mailbox
        .set_failing(Some("421 service not available"));
    server.cookie = None;
    let asked = server
        .post("/login/forgot/email", "email=sam%40example.com")
        .await;
    assert_eq!(
        asked.location.as_deref(),
        Some("/login/forgot?notice=email_asked")
    );
    let mut problem = None;
    for _ in 0..100 {
        problem = server.mail.settings().await.unwrap().unwrap().last_problem;
        if problem.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(problem.unwrap_or_default().contains("421"));
}

#[tokio::test]
async fn an_alert_is_emailed_to_admins_with_a_confirmed_address() {
    let mut server = Server::new(Mailbox::default()).await;
    let sams_codes = sam_with_confirmed_address(&mut server).await;
    // Robin, made by Sam (signed in again with a code a little later).
    let from = "192.168.1.20".parse().unwrap();
    let at = now() + 120;
    let LoginOutcome::CodeNeeded { pending } = server
        .auth
        .start_login("Sam", PASSWORD, from, at)
        .await
        .unwrap()
    else {
        panic!("expected a code step");
    };
    let code = sams_codes.code_at(at).unwrap();
    let bottleship::auth::CodeOutcome::LoggedIn(done) = server
        .auth
        .finish_login_with_code(&pending, &code, from, at)
        .await
        .unwrap()
    else {
        panic!("expected Sam in");
    };
    let bottleship::auth::Session::TwoStepAdmin(admin) = done.session else {
        panic!("expected a two-step admin");
    };
    server
        .auth
        .create_account(
            &admin.as_admin(),
            "Robin",
            PASSWORD,
            bottleship::auth::Role::Member,
            now(),
        )
        .await
        .unwrap();
    server.cookie = None;
    let before = server.mailbox.sent().len();
    server.post("/login/forgot/admin", "username=robin").await;
    wait_for_mail(&server, before + 1).await;
    let text = &server.mailbox.sent()[before].text;
    assert!(
        text.contains("sam@example.com") && text.contains("Robin"),
        "{text}"
    );
}

// ----- invite emails (step 20, f47) -----------------------------------------

/// The code written on the "invite made" page, without its dashes.
fn shown_code(page: &str) -> String {
    let Some(found) = page.find("id=\"invite-code\">") else {
        panic!("no invite code on the page:\n{page}");
    };
    let start = found + "id=\"invite-code\">".len();
    page[start..][..page[start..].find('<').unwrap()].replace('-', "")
}

#[tokio::test]
async fn an_invite_can_be_emailed_with_its_link_and_code_and_the_address_is_not_kept() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    // Bottleship learns its own address, which the emailed link uses.
    server.get("/admin").await;

    let form = server.get("/admin/invites").await.text;
    assert!(form.contains("name=\"email\""));
    assert!(!form.contains("name=\"uses\""));

    let made = server
        .post("/admin/invites", "days=2&uses=5&email=robin%40example.com")
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.text);
    assert!(made.text.contains("The invite was emailed."));
    let code = shown_code(&made.text);
    assert_eq!(code.len(), 16);
    // The QR code is a picture of the link.
    assert!(made.text.contains("<svg class=\"qr-code\""));

    let sent = server.mailbox.sent();
    assert_eq!(sent.len(), 1);
    // The message is quoted-printable: undo its soft breaks and equals.
    let text = sent[0]
        .text
        .replace("=\r\n", "")
        .replace("=\n", "")
        .replace("=3D", "=");
    assert!(text.contains("robin@example.com"));
    assert!(
        text.contains(&format!("http://bottleship.lan:8585/join?code={code}")),
        "{text}"
    );
    let shown = format!("{}-{}", &code[..4], &code[4..8]);
    assert!(text.contains(&shown), "{text}");

    // The address is nowhere else: not on the page, not in the log.
    let waiting = server.get("/admin/invites").await.text;
    assert!(!waiting.contains("robin@example.com"));
    let log = server.get("/admin/activity").await.text;
    assert!(log.contains("Had an invite emailed"));
    assert!(!log.contains("robin@example.com"));
}

#[tokio::test]
async fn invite_emails_are_limited_to_ten_an_hour_and_the_invite_is_still_made() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    server.get("/admin").await;

    for turn in 0..10 {
        let made = server
            .post("/admin/invites", "days=1&uses=1&email=robin%40example.com")
            .await;
        assert!(made.text.contains("The invite was emailed."), "{turn}");
    }
    let eleventh = server
        .post("/admin/invites", "days=1&uses=1&email=robin%40example.com")
        .await;
    assert_eq!(eleventh.status, StatusCode::OK);
    assert!(eleventh.text.contains("id=\"invite-link\""));
    assert!(
        eleventh
            .text
            .contains("as many invite emails as it allows this hour")
    );
    assert_eq!(server.mailbox.sent().len(), 10);
}

#[tokio::test]
async fn a_bad_address_is_a_field_problem_and_makes_no_invite() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    let refused = server
        .post("/admin/invites", "days=1&uses=1&email=not+an+address")
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.text.contains("That is not an email address."));
    assert!(!refused.text.contains("id=\"invite-link\""));
    // What was typed is still in the boxes.
    assert!(refused.text.contains("value=\"not an address\""));
    let page = server.get("/admin/invites").await.text;
    assert!(page.contains("No links are waiting to be used."));
    assert!(server.mailbox.sent().is_empty());
}

#[tokio::test]
async fn without_mail_the_email_box_is_left_out_and_an_address_sent_anyway_is_ignored() {
    let mut server = Server::new(Mailbox::default()).await;
    server
        .auth
        .create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    server.sign_in(None, now()).await;
    assert!(
        !server
            .get("/admin/invites")
            .await
            .text
            .contains("name=\"email\"")
    );
    // Even if an address is sent anyway, nothing is sent and the invite is
    // still made.
    let made = server
        .post("/admin/invites", "days=1&uses=1&email=robin%40example.com")
        .await;
    assert!(made.text.contains("id=\"invite-link\""));
    assert!(!made.text.contains("the email did not go"));
    assert!(!made.text.contains("The invite was emailed."));
    assert!(server.mailbox.sent().is_empty());
}

#[tokio::test]
async fn a_failing_mail_service_still_leaves_the_invite_made() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    server.get("/admin").await;
    server.mailbox.set_failing(Some("the server said no"));
    let made = server
        .post("/admin/invites", "days=1&uses=1&email=robin%40example.com")
        .await;
    assert!(made.text.contains("id=\"invite-link\""));
    assert!(made.text.contains("the email did not go"));
    // Nothing was sent, so no "invite emailed" entry was made.
    let log = server.get("/admin/activity").await.text;
    assert!(!log.contains("Had an invite emailed"));
    assert!(log.contains("Made an invite link"));
}

#[tokio::test]
async fn the_invite_page_link_uses_the_configured_link_address_and_the_email_names_the_site() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    // Bottleship learns its own address from this visit.
    server.get("/admin").await;
    // The page is then opened at some other address (an IP: home-network
    // mode refuses unknown domain names).
    server.host = "192.168.104.99:9999".to_string();
    // The email's subject names the site.
    server
        .post("/admin/settings", "site_name=Robins+club&activity_days=90")
        .await;
    let made = server
        .post("/admin/invites", "days=1&uses=1&email=robin%40example.com")
        .await;
    let code = shown_code(&made.text);
    assert!(
        made.text.contains(&format!(
            "id=\"invite-link\">http://bottleship.lan:8585/join?code={code}"
        )),
        "{}",
        made.text
    );
    let sent = server.mailbox.sent();
    assert!(
        sent[0]
            .text
            .contains("Subject: You are invited to join Robins club")
    );
}

// ----- contact forms (step 33) ----------------------------------------------

/// A page open to everyone with a contact form; gives its number.
async fn contact_page(server: &Server, slug: &str, body: &str) -> i64 {
    let (slug, body) = (slug.to_string(), body.to_string());
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO pages (title, slug, body, position, visibility, created_at, updated_at)
                 VALUES ('Contact us', ?1, ?2, 9, 'everyone', 0, 0)",
                (&slug, &body),
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
        .unwrap()
}

/// A ticket for a form drawn `ago` seconds ago.
fn ticket(server: &Server, page: i64, ago: i64) -> String {
    server
        .auth
        .contact_tickets()
        .unwrap()
        .make(page, now() - ago)
}

fn form(page: i64, ticket: &str, message: &str, extra: &str) -> String {
    format!(
        "page={page}&ticket={ticket}&name=Kim&reply_to=kim%40example.com&message={}&website={extra}",
        message.replace(' ', "+")
    )
}

async fn stored(server: &Server) -> i64 {
    server
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM contact_messages", [], |r| r.get(0)))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_contact_form_keeps_messages_emails_admins_and_keeps_spam_out() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE accounts SET email = 'sam@example.com', email_confirmed = 1",
                [],
            )
        })
        .await
        .unwrap();
    let page = contact_page(
        &server,
        "contact",
        "Say hello.\n\n{{contact form}}\n\n{{contact form}}",
    )
    .await;
    let plain = contact_page(&server, "about", "No form here.").await;
    let sent_before = server.mailbox.sent().len();
    let back = Some("/p/contact?sent=1#contact");

    // The form is drawn once, with its hidden box.
    let shown = server.get("/p/contact").await;
    assert_eq!(
        shown.text.matches("action=\"/contact\"").count(),
        1,
        "{}",
        shown.text
    );
    assert!(shown.text.contains("name=\"website\""));
    assert!(shown.text.contains("name=\"ticket\""));

    // A message: kept, emailed (quoted), and the sender sees "sent".
    let good = ticket(&server, page, 10);
    let answer = server
        .post("/contact", &form(page, &good, "Hello there", ""))
        .await;
    assert_eq!(answer.location.as_deref(), back, "{}", answer.text);
    assert_eq!(stored(&server).await, 1);
    wait_for_mail(&server, sent_before + 1).await;
    let mail = server.mailbox.sent().last().unwrap().text.clone();
    assert!(mail.contains("Subject: New message on your site"), "{mail}");
    assert!(mail.contains("> Hello there"), "{mail}");
    assert!(mail.contains("> kim@example.com"), "{mail}");
    assert!(!mail.contains("Reply-To"), "{mail}");

    // The hidden box filled: "sent", held with the spam, not emailed.
    let mails = server.mailbox.sent().len();
    let answer = server
        .post(
            "/contact",
            &form(page, &good, "Buy now", "http%3A%2F%2Fspam"),
        )
        .await;
    assert_eq!(answer.location.as_deref(), back);
    assert_eq!(stored(&server).await, 2);

    // Too quick, forged, or for a page without a form.
    let fresh = ticket(&server, page, 0);
    let quick = server.post("/contact", &form(page, &fresh, "Hi", "")).await;
    assert!(quick.text.contains("very quick"), "{}", quick.text);
    let forged = server
        .post("/contact", &form(page, "1.abcdef", "Hi", ""))
        .await;
    assert!(forged.text.contains("open too long"), "{}", forged.text);
    let elsewhere = ticket(&server, plain, 10);
    let none = server
        .post("/contact", &form(plain, &elsewhere, "Hi", ""))
        .await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);
    // No message: asked for one, what was typed kept.
    let empty = server.post("/contact", &form(page, &good, " ", "")).await;
    assert!(empty.text.contains("Type a message"), "{}", empty.text);
    assert!(empty.text.contains("kim@example.com"), "{}", empty.text);
    // A reply address that could carry mailto extras is refused.
    let tricky = server
        .post(
            "/contact",
            &format!(
                "page={page}&ticket={good}&reply_to=x%3Fbcc%3Devil%2540e.test%40example.com&message=hi&website="
            ),
        )
        .await;
    assert!(
        tricky.text.contains("look like an email address"),
        "{}",
        tricky.text
    );
    assert_eq!(stored(&server).await, 2);

    // Many links: kept as likely spam, not emailed.
    let spam = "http://a http://b http://c http://d";
    server.post("/contact", &form(page, &good, spam, "")).await;
    assert_eq!(stored(&server).await, 3);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(server.mailbox.sent().len(), mails);
    let list = server.get("/admin/messages").await.text;
    assert!(list.contains("Hello there"), "{list}");
    assert!(list.contains("Likely spam"), "{list}");
    assert!(list.contains("href=\"mailto:kim@example.com\""), "{list}");

    // Five an hour from one address (spam and the trap count too).
    for n in 0..2 {
        let sent = server
            .post("/contact", &form(page, &good, &format!("Note {n}"), ""))
            .await;
        assert!(sent.location.is_some(), "{}", sent.text);
    }
    let over = server
        .post("/contact", &form(page, &good, "One more", ""))
        .await;
    assert!(over.text.contains("Too many messages"), "{}", over.text);
    assert_eq!(stored(&server).await, 5);

    // Deleting spam is logged and leaves the rest.
    let deleted = server
        .post("/admin/messages/delete", "do=delete-spam")
        .await;
    assert_eq!(
        deleted.location.as_deref(),
        Some("/admin/messages?notice=deleted"),
        "{}",
        deleted.text
    );
    assert_eq!(stored(&server).await, 3);
    assert!(
        server
            .get("/admin/activity")
            .await
            .text
            .contains("contact messages")
    );
}

#[tokio::test]
async fn a_contact_form_on_a_page_the_sender_may_not_see_refuses() {
    let mut server = Server::new(Mailbox::default()).await;
    let page = contact_page(&server, "inside", "{{contact form}}").await;
    for rule in [
        "visibility = 'signed_in'",
        "visibility = 'admins'",
        "draft = 1",
    ] {
        let sql = format!(
            "UPDATE pages SET visibility = 'everyone', draft = 0 WHERE id = {page};
             UPDATE pages SET {rule} WHERE id = {page};"
        );
        server
            .db
            .call(move |db| db.execute_batch(&sql))
            .await
            .unwrap();
        let good = ticket(&server, page, 10);
        let answer = server.post("/contact", &form(page, &good, "Hi", "")).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{rule}");
    }
    assert_eq!(stored(&server).await, 0);
}

#[tokio::test]
/// A busy day only stops the emails: real messages still go to the Inbox,
/// not to the spam (#189).
async fn past_the_days_total_messages_go_to_the_inbox_without_an_email() {
    let mut server = Server::new(Mailbox::default()).await;
    let page = contact_page(&server, "contact", "{{contact form}}").await;
    let at = now();
    // A day's worth of real messages already in (from many addresses).
    server
        .db
        .call(move |db| {
            for _ in 0..100 {
                db.execute(
                    "INSERT INTO contact_messages (page_id, page_title, body, received_at)
                     VALUES (?1, 'Contact', 'earlier', ?2)",
                    (page, at - 120),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let good = ticket(&server, page, 10);
    let answer = server
        .post("/contact", &form(page, &good, "Still here", ""))
        .await;
    assert_eq!(
        answer.location.as_deref(),
        Some("/p/contact?sent=1#contact"),
        "{}",
        answer.text
    );
    let (spam, emailed): (i64, i64) = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT spam, emailed FROM contact_messages WHERE body = 'Still here'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!((spam, emailed), (0, 0));
}

// ----- notifications (step 38) -----------------------------------------------

/// A pretend ntfy keeping what it is sent.
async fn pretend_ntfy() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0; 8192];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            kept.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buffer[..n]).to_string());
            let _ = tcp
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .await;
        }
    });
    (format!("127.0.0.1:{port}"), seen)
}

/// A made-up Matrix server: no encryption in the room unless asked, and
/// every message accepted.
async fn pretend_matrix(encrypted: bool) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0; 8192];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            let text = String::from_utf8_lossy(&buffer[..n]).to_string();
            let status = if text.starts_with("GET ") && !encrypted {
                "404 Not Found"
            } else {
                "200 OK"
            };
            kept.lock().unwrap().push(text);
            let _ = tcp
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    (format!("127.0.0.1:{port}"), seen)
}

async fn wait_until(check: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if check() {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    false
}

fn form_value(text: &str) -> String {
    text.replace(':', "%3A")
        .replace('/', "%2F")
        .replace('@', "%40")
}

#[tokio::test]
async fn alerts_go_to_ntfy_and_email_and_arent_repeated() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    server.save_outlook().await;
    let (ntfy, seen) = pretend_ntfy().await;
    for address in [
        format!("ntfy://{ntfy}/home"),
        "mailto:alerts@example.com".to_string(),
    ] {
        let added = server
            .post(
                "/admin/notifications/save",
                &format!(
                    "do=add&address={}&kind=admin_sign_in&kind=failed_sign_ins",
                    form_value(&address)
                ),
            )
            .await;
        assert_eq!(
            added.location.as_deref(),
            Some("/admin/notifications?notice=added"),
            "{}",
            added.text
        );
    }
    let page = server.get("/admin/notifications").await.text;
    assert!(page.contains(&format!("http://{ntfy}/home")), "{page}");
    assert!(page.contains("alerts@example.com"), "{page}");
    let bad = server
        .post(
            "/admin/notifications/save",
            "do=add&address=slack%3A%2F%2Fx%2Fy",
        )
        .await;
    assert!(
        bad.text.contains("isn't one Bottleship can send to"),
        "{}",
        bad.text
    );

    // A test to each.
    let mails = server.mailbox.sent().len();
    for id in [1, 2] {
        let tested = server
            .post("/admin/notifications/save", &format!("do=test&id={id}"))
            .await;
        assert_eq!(
            tested.location.as_deref(),
            Some("/admin/notifications?notice=test_sent"),
            "{}",
            tested.text
        );
    }
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|got| got.starts_with("POST /home ") && got.contains("Bottleship test"))
    );
    assert_eq!(server.mailbox.sent().len(), mails + 1);

    // An admin signing in from somewhere new: both places told, once.
    let (db, events) = (server.db.clone(), server.events.clone());
    db.call(|db| {
        bottleship::alerts::admin_signed_in(db, 1, "Sam", "203.0.113.50".parse().unwrap(), now())
    })
    .await
    .unwrap();
    events.deliver().await.unwrap();
    let told = {
        let seen = seen.clone();
        move || {
            seen.lock()
                .unwrap()
                .iter()
                .filter(|got| got.contains("somewhere new"))
                .count()
        }
    };
    assert!(wait_until(|| told() == 1).await);
    let mailbox = server.mailbox.clone();
    assert!(
        wait_until(|| mailbox
            .sent()
            .iter()
            .any(|m| m.text.contains("somewhere new")))
        .await
    );
    // The same again soon: no second alert.
    db.call(|db| {
        bottleship::events::record(
            db,
            bottleship::events::EventKind::AdminSignIn,
            "Sam from 203.0.113.50",
            now(),
        )
    })
    .await
    .unwrap();
    events.deliver().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(told(), 1);

    // Wrong passwords until the address is stopped: an alert.
    server.cookie = None;
    for _ in 0..5 {
        let _ = server
            .post("/login", "username=Sam&password=wrong+wrong+wrong")
            .await;
    }
    events.deliver().await.unwrap();
    let burst = seen.clone();
    assert!(
        wait_until(move || burst
            .lock()
            .unwrap()
            .iter()
            .any(|got| got.contains("Many wrong passwords")))
        .await
    );
}

#[tokio::test]
async fn a_flood_of_alerts_is_capped() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    let (ntfy, seen) = pretend_ntfy().await;
    server
        .post(
            "/admin/notifications/save",
            &format!(
                "do=add&address={}&kind=failed_sign_ins&kind=app_down&kind=co_admin_action",
                form_value(&format!("ntfy://{ntfy}/home"))
            ),
        )
        .await;
    let (db, events) = (server.db.clone(), server.events.clone());
    // Wrong passwords from a hundred addresses: one alert.
    db.call(|db| {
        for n in 0..100 {
            bottleship::events::record(
                db,
                bottleship::events::EventKind::FailedSignIns,
                &format!("2001:db8:{n:x}::/64"),
                now(),
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();
    events.deliver().await.unwrap();
    let count = |words: &'static str| {
        let seen = seen.clone();
        move || {
            seen.lock()
                .unwrap()
                .iter()
                .filter(|got| got.contains(words))
                .count()
        }
    };
    let wrong = count("Many wrong passwords");
    assert!(wait_until(|| wrong() == 1).await);
    // Forty different apps down: twenty alerts, the last says more wait.
    // The hour's last ten are kept for sign-in, Co-Admin and intrusion
    // alerts (#218).
    db.call(|db| {
        for n in 0..40 {
            bottleship::events::record(
                db,
                bottleship::events::EventKind::AppDown,
                &format!("App {n}"),
                now(),
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();
    events.deliver().await.unwrap();
    let down = count("App not answering");
    assert!(wait_until(|| down() == 19).await, "{}", down());
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(down(), 19);
    assert_eq!(count("held back")(), 1);
    // A Co-Admin alert still gets through: room is kept for it.
    let all = {
        let seen = seen.clone();
        move || seen.lock().unwrap().len()
    };
    let before = all();
    db.call(|db| {
        bottleship::events::record(
            db,
            bottleship::events::EventKind::CoAdminAction,
            "Lee changed something",
            now(),
        )
    })
    .await
    .unwrap();
    events.deliver().await.unwrap();
    assert!(wait_until(|| all() == before + 1).await, "{}", all());
}

/// A made-up Mastodon that answers every post with `status`.
async fn pretend_mastodon(status: u16) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut buffer = vec![0; 8192];
            let n = tcp.read(&mut buffer).await.unwrap_or(0);
            kept.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buffer[..n]).to_string());
            let _ = tcp
                .write_all(
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

#[tokio::test]
async fn a_notice_is_posted_on_mastodon_only_when_ticked_and_only_if_public() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    let end = jiff::Timestamp::from_second(now() + 2 * 86_400)
        .unwrap()
        .strftime("%Y-%m-%dT%H%%3A%M")
        .to_string();
    let page = server.get("/admin/announcements").await.text;
    assert!(
        !page.contains("Also post to Mastodon"),
        "not set up yet: no box"
    );

    // Setting it up: a wrong address is refused; the key is never shown again.
    let (open, seen) = pretend_mastodon(200).await;
    let bad = server
        .post(
            "/admin/announcements/mastodon",
            "do=save&address=http%3A%2F%2Fsocial.example.com&token=k",
        )
        .await;
    assert!(
        bad.text.contains("isn't a Mastodon server address"),
        "{}",
        bad.text
    );
    let saved = server
        .post(
            "/admin/announcements/mastodon",
            &format!("do=save&address={}&token=tok-secret", form_value(&open)),
        )
        .await;
    assert_eq!(
        saved.location.as_deref(),
        Some("/admin/announcements?notice=mastodon_saved"),
        "{}",
        saved.text
    );
    let page = server.get("/admin/announcements").await.text;
    assert!(page.contains("Also post to Mastodon"), "{page}");
    assert!(!page.contains("tok-secret"), "the key is never shown again");
    let tick = &page[page.find("id=\"mastodon\"").unwrap()..];
    let tick = &tick[..tick.find('>').unwrap()];
    assert!(!tick.contains("checked"), "off by default: {tick}");

    // Not ticked: nothing is posted.
    let plain = server
        .post(
            "/admin/announcements",
            &format!("message=Quiet&kind=information&who=everyone&end={end}"),
        )
        .await;
    assert_eq!(
        plain.location.as_deref(),
        Some("/admin/announcements?notice=made")
    );
    assert!(seen.lock().unwrap().is_empty());

    // Ticked but not for everyone: refused, and nothing is made or posted.
    let narrow = server
        .post(
            "/admin/announcements",
            &format!("message=Members&kind=information&who=signed_in&mastodon=1&end={end}"),
        )
        .await;
    assert!(narrow.text.contains("would be public"), "{}", narrow.text);
    assert!(seen.lock().unwrap().is_empty());

    // Ticked, for everyone: posted, with the key and an idempotency number.
    let sent = server
        .post(
            "/admin/announcements",
            &format!("message=Open%20late&kind=information&who=everyone&mastodon=1&end={end}"),
        )
        .await;
    assert_eq!(
        sent.location.as_deref(),
        Some("/admin/announcements?notice=posted")
    );
    let got = seen.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    let lower = got[0].to_ascii_lowercase();
    assert!(
        lower.contains("authorization: bearer tok-secret"),
        "{lower}"
    );
    assert!(
        lower.contains("idempotency-key: bottleship-announcement-"),
        "{lower}"
    );
    assert!(lower.contains("visibility=public"), "{lower}");

    // Mastodon refuses: the notice is still up, and the page says why.
    let (shut, _) = pretend_mastodon(401).await;
    server
        .post(
            "/admin/announcements/mastodon",
            &format!("do=save&address={}&token=old", form_value(&shut)),
        )
        .await;
    let refused = server
        .post(
            "/admin/announcements",
            &format!("message=Again&kind=information&who=everyone&mastodon=1&end={end}"),
        )
        .await;
    assert_eq!(
        refused.location.as_deref(),
        Some("/admin/announcements?notice=post_key")
    );
    let page = server
        .get("/admin/announcements?notice=post_key")
        .await
        .text;
    assert!(page.contains("Mastodon refused the key"), "{page}");
    assert!(page.contains("Again"), "the notice is up all the same");
    // Something made up in the address bar says nothing of its own.
    let made_up = server
        .get("/admin/announcements?notice=post_zzqxw")
        .await
        .text;
    assert!(!made_up.contains("The notice is up, but"));

    // Every step is in the activity log.
    let log = server.get("/admin/activity").await.text;
    for words in [
        "Posted a notice on Mastodon",
        "could not be posted on Mastodon",
        "Changed the Mastodon server for notices",
    ] {
        assert!(log.contains(words), "{words}: {log}");
    }

    // Forgetting it: the box goes, and the key with it.
    let gone = server
        .post("/admin/announcements/mastodon", "do=remove")
        .await;
    assert_eq!(
        gone.location.as_deref(),
        Some("/admin/announcements?notice=mastodon_removed")
    );
    let page = server.get("/admin/announcements").await.text;
    assert!(!page.contains("Also post to Mastodon"));
}

/// Quiet hours (2026-12-23): saved from Settings, Alerts, refused without a
/// day, and the maintenance times page points to them.
#[tokio::test]
async fn quiet_hours_are_set_on_the_alerts_page() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    let page = server.get("/admin/notifications").await.text;
    assert!(page.contains("Use quiet hours"), "{page}");
    let times = "quiet_from=22%3A15&quiet_until=06%3A45";
    let no_day = server
        .post(
            "/admin/notifications/save",
            &format!("do=quiet&quiet_on=1&{times}"),
        )
        .await;
    assert_eq!(
        no_day.location.as_deref(),
        Some("/admin/notifications?notice=quiet_refused"),
        "{}",
        no_day.text
    );
    let saved = server
        .post(
            "/admin/notifications/save",
            &format!("do=quiet&quiet_on=1&quiet_day=0&quiet_day=6&{times}"),
        )
        .await;
    assert_eq!(
        saved.location.as_deref(),
        Some("/admin/notifications?notice=saved"),
        "{}",
        saved.text
    );
    let page = server.get("/admin/notifications").await.text;
    assert!(
        page.contains("value=\"22:15\"") && page.contains("Until 06:45 is the next day."),
        "{page}"
    );
    let log = server.get("/admin/activity").await.text;
    assert!(
        log.contains("quiet hours: 22:15 to 06:45, Mon, Sun, urgent alerts held back too"),
        "{log}"
    );
    let maintenance = server.get("/admin/monitor/maintenance").await.text;
    assert!(maintenance.contains("/admin/notifications#quiet-hours"));
}

#[tokio::test]
async fn a_matrix_room_gets_a_test_and_an_encrypted_one_is_refused() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    // An open room: added, and the test arrives as plain words.
    let (open, seen) = pretend_matrix(false).await;
    let added = server
        .post(
            "/admin/notifications/save",
            &format!(
                "do=add&address={}&kind=admin_sign_in",
                form_value(&format!("matrix://syt_secret@{open}/!room:example.org"))
            ),
        )
        .await;
    assert_eq!(
        added.location.as_deref(),
        Some("/admin/notifications?notice=added"),
        "{}",
        added.text
    );
    let page = server.get("/admin/notifications").await.text;
    assert!(
        page.contains(&format!("http://{open}/!room:example.org")),
        "{page}"
    );
    assert!(!page.contains("syt_secret"), "the token is never shown");
    let tested = server
        .post("/admin/notifications/save", "do=test&id=1")
        .await;
    assert_eq!(
        tested.location.as_deref(),
        Some("/admin/notifications?notice=test_sent"),
        "{}",
        tested.text
    );
    assert!(seen.lock().unwrap().iter().any(|got| {
        got.starts_with("PUT /_matrix/client/v3/rooms/%21room%3Aexample.org/send/")
            && got.contains("Bottleship test")
            && got.contains("m.mentions")
    }));
    // An encrypted room: the test fails and the page says why.
    let (shut, _) = pretend_matrix(true).await;
    server
        .post(
            "/admin/notifications/save",
            &format!(
                "do=add&address={}&kind=admin_sign_in",
                form_value(&format!("matrix://syt_other@{shut}/!locked:example.org"))
            ),
        )
        .await;
    let failed = server
        .post("/admin/notifications/save", "do=test&id=2")
        .await;
    assert_eq!(
        failed.location.as_deref(),
        Some("/admin/notifications?notice=test_failed"),
        "{}",
        failed.text
    );
    let page = server.get("/admin/notifications").await.text;
    assert!(page.contains("encrypted"), "{page}");
}

#[tokio::test]
async fn a_place_can_be_tried_before_it_is_saved() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    // The page offers both: Add is first (Enter adds), the test beside it.
    let page = server.get("/admin/notifications").await.text;
    let (add, try_first) = (
        page.find(r#"name="do" value="add""#).unwrap(),
        page.find(r#"name="do" value="try""#).unwrap(),
    );
    assert!(add < try_first, "{page}");
    // An open room: the test arrives as plain words, the answer says where
    // it went (never with the token), the address stays in its box, and
    // nothing is saved.
    let (open, seen) = pretend_matrix(false).await;
    let typed = format!("matrix://syt_secret@{open}/!room:example.org");
    let tried = server
        .post(
            "/admin/notifications/save",
            &format!("do=try&address={}", form_value(&typed)),
        )
        .await;
    assert_eq!(tried.location, None, "{}", tried.text);
    assert!(tried.text.contains("The test went to"), "{}", tried.text);
    assert!(
        tried
            .text
            .contains(&format!("http://{open}/!room:example.org")),
        "{}",
        tried.text
    );
    assert!(
        tried.text.contains("syt_secret"),
        "the box keeps what was typed"
    );
    assert!(seen.lock().unwrap().iter().any(|got| {
        got.starts_with("PUT /_matrix/client/v3/rooms/%21room%3Aexample.org/send/")
            && got.contains("Bottleship test")
    }));
    let page = server.get("/admin/notifications").await.text;
    assert!(!page.contains(&open), "nothing was saved: {page}");
    // An encrypted room: the plain reason, nothing posted, nothing saved.
    let (shut, posted) = pretend_matrix(true).await;
    let typed = format!("matrix://syt_other@{shut}/!locked:example.org");
    let failed = server
        .post(
            "/admin/notifications/save",
            &format!("do=try&address={}", form_value(&typed)),
        )
        .await;
    assert_eq!(failed.location, None);
    assert!(failed.text.contains("couldn't be sent"), "{}", failed.text);
    assert!(failed.text.contains("encrypted"), "{}", failed.text);
    assert!(
        !posted
            .lock()
            .unwrap()
            .iter()
            .any(|got| got.starts_with("PUT") && got.contains("/send/")),
        "an encrypted room is never posted to"
    );
    // Something that is no address is said at the box, as Add says it.
    let odd = server
        .post("/admin/notifications/save", "do=try&address=nonsense")
        .await;
    assert_eq!(odd.location, None);
    assert!(!odd.text.contains("The test went to"), "{}", odd.text);
    let page = server.get("/admin/notifications").await.text;
    assert!(!page.contains(&shut), "nothing was saved: {page}");
}

/// Whether the Add form's box for a kind is ticked on a page.
fn add_box_ticked(page: &str, kind: &str) -> bool {
    let form = &page[page.find(r#"id="alerts-add""#).expect("the Add form")..];
    let at = form
        .find(&format!(r#"name="kind" value="{kind}""#))
        .unwrap_or_else(|| panic!("a box for {kind}"));
    let end = form[at..].find('>').expect("the end of the box");
    form[at..at + end].contains("checked")
}

#[tokio::test]
async fn the_add_form_keeps_the_kinds_as_they_were_ticked() {
    let mut server = Server::new(Mailbox::default()).await;
    let secret = server.sam_with_two_factor().await;
    server.sign_in(Some(&secret), now() + 30).await;
    // A fresh form has the usual kinds ticked.
    let fresh = server.get("/admin/notifications").await.text;
    assert!(add_box_ticked(&fresh, "report_new"), "{fresh}");
    // Untick one, tick only another: after a test, the boxes are as sent.
    let (open, _) = pretend_matrix(false).await;
    let typed = format!("matrix://syt_secret@{open}/!room:example.org");
    let tried = server
        .post(
            "/admin/notifications/save",
            &format!("do=try&address={}&kind=cert_expiring", form_value(&typed)),
        )
        .await;
    assert!(tried.text.contains("The test went to"), "{}", tried.text);
    assert!(!add_box_ticked(&tried.text, "report_new"), "{}", tried.text);
    assert!(
        add_box_ticked(&tried.text, "cert_expiring"),
        "{}",
        tried.text
    );
    // The answer sits in the form, above its buttons, and takes the focus.
    let form = &tried.text[tried.text.find(r#"id="alerts-add""#).unwrap()..];
    let (said, button) = (
        form.find("data-outcome").expect("the answer in the form"),
        form.find(r#"name="do" value="add""#).unwrap(),
    );
    assert!(said < button, "{form}");
    // An address that is no address: the same, for Try and for Add.
    for action in ["try", "add"] {
        let bad = server
            .post(
                "/admin/notifications/save",
                &format!("do={action}&address=nonsense&kind=cert_expiring"),
            )
            .await;
        assert_eq!(bad.location, None, "{action}");
        assert!(
            !add_box_ticked(&bad.text, "report_new"),
            "{action}: {}",
            bad.text
        );
        assert!(
            add_box_ticked(&bad.text, "cert_expiring"),
            "{action}: {}",
            bad.text
        );
    }
    // Nothing ticked at all stays nothing ticked (not the usual ones).
    let none = server
        .post("/admin/notifications/save", "do=try&address=nonsense")
        .await;
    assert!(!add_box_ticked(&none.text, "report_new"), "{}", none.text);
    // A reason never ends in two full stops.
    let (shut, _) = pretend_matrix(true).await;
    let typed = format!("matrix://syt_other@{shut}/!locked:example.org");
    let failed = server
        .post(
            "/admin/notifications/save",
            &format!("do=try&address={}", form_value(&typed)),
        )
        .await;
    assert!(failed.text.contains("couldn't be sent"), "{}", failed.text);
    assert!(!failed.text.contains("unprotected.."), "{}", failed.text);
}
