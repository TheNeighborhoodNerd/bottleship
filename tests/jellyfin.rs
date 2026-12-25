//! Roadmap step 17 (Log in with Jellyfin, f53): Jellyfin checks the
//! password, Bottleship trusts its answer; an account is made the first time
//! (2026-11-15), always as a User, linked by Jellyfin's Id, never by name.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use bottleship::auth::{
    AdminSession, Auth, JellyfinLogin, LoginOutcome, NewAccountOutcome, Rank, ResetAsked, Role,
    SecretKey, Session, SetUpConfirm, SetUpStart,
};
use bottleship::config::Config;
use bottleship::jellyfin::Jellyfin;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: i64 = 1_800_000_000;
const PASSWORD: &str = "correct horse battery";

fn home() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

/// Jellyfin's users: (id, name, password, admin). Shared, so a test can
/// rename someone.
type People = Arc<Mutex<Vec<(String, String, String, bool)>>>;

async fn fake_jellyfin(people: People) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 16384];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let line = request.lines().next().unwrap_or("").to_string();
            let (status, body) = if line.starts_with("POST /Users/AuthenticateByName ") {
                let found = people
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(_, name, pw, _)| {
                        request.contains(&format!("\"Username\":\"{}\"", name.to_lowercase()))
                            && request.contains(&format!("\"Pw\":\"{pw}\""))
                    })
                    .cloned();
                match found {
                    Some((id, name, _, admin)) => (
                        "200 OK",
                        format!(
                            r#"{{"User":{{"Name":"{name}","Id":"{id}","Policy":{{"IsAdministrator":{admin},"IsDisabled":false}}}},"AccessToken":"t"}}"#
                        ),
                    ),
                    None => ("401 Unauthorized", String::new()),
                }
            } else if line.starts_with("POST /Sessions/Logout ") {
                ("204 No Content", String::new())
            } else if line.starts_with("GET /System/Info/Public ") {
                (
                    "200 OK",
                    r#"{"ServerName":"Living room","Version":"10.10.7"}"#.to_string(),
                )
            } else if line.starts_with("GET /Users ") {
                if request.contains("Token=\"the-api-key\"") {
                    let list: Vec<String> = people
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(id, name, _, admin)| format!(
                            r#"{{"Name":"{name}","Id":"{id}","Policy":{{"IsAdministrator":{admin},"IsDisabled":false}}}}"#
                        ))
                        .collect();
                    ("200 OK", format!("[{}]", list.join(",")))
                } else {
                    ("401 Unauthorized", String::new())
                }
            } else {
                ("404 Not Found", String::new())
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    address
}

struct Install {
    db: bottleship::db::Db,
    auth: Auth,
    jellyfin: Jellyfin,
    people: People,
    sam: AdminSession,
    _folder: TempDir,
}

async fn install() -> Install {
    let folder = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    auth.create_first_admin("Sam", PASSWORD, NOW).await.unwrap();
    let sam = match auth
        .start_login("Sam", PASSWORD, home(), NOW)
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => match done.session {
            Session::Admin(admin) => admin,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let people: People = Arc::new(Mutex::new(vec![
        (
            "aaaa1111".into(),
            "Robin".into(),
            "robins jellyfin pw".into(),
            false,
        ),
        (
            "bbbb2222".into(),
            "Sam".into(),
            "sams jellyfin pw".into(),
            true,
        ),
        (
            "cccc3333".into(),
            "Kit".into(),
            "kits jellyfin pw".into(),
            true,
        ),
    ]));
    let address = fake_jellyfin(Arc::clone(&people)).await;
    let jellyfin = Jellyfin::new(db.clone(), auth.jellyfin_sealer());
    jellyfin.save(&address, None).await.unwrap();
    Install {
        db,
        auth,
        jellyfin,
        people,
        sam,
        _folder: folder,
    }
}

async fn jellyfin_login(install: &Install, name: &str, password: &str, at: i64) -> JellyfinLogin {
    install
        .auth
        .start_jellyfin_login(&install.jellyfin, name, password, home(), at)
        .await
        .unwrap()
}

fn signed_in(outcome: JellyfinLogin) -> bottleship::auth::LoggedIn {
    match outcome {
        JellyfinLogin::Login(LoginOutcome::LoggedIn(done)) => done,
        other => panic!("expected to be signed in, got {other:?}"),
    }
}

#[tokio::test]
async fn a_jellyfin_user_signs_in_and_gets_a_user_account_the_first_time() {
    let install = install().await;
    let first = signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await);
    assert!(matches!(first.session, Session::Member(_)));
    let listing = install.auth.accounts(&install.sam).await.unwrap();
    let robin = listing.iter().find(|a| a.username == "Robin").unwrap();
    assert_eq!(robin.rank, Rank::User);
    assert_eq!(robin.external, Some(bottleship::auth::Service::Jellyfin));
    // A second sign-in uses the same account.
    signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 10).await);
    assert_eq!(install.auth.accounts(&install.sam).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_jellyfin_admin_comes_in_as_a_user() {
    let install = install().await;
    signed_in(jellyfin_login(&install, "kit", "kits jellyfin pw", NOW).await);
    let listing = install.auth.accounts(&install.sam).await.unwrap();
    assert_eq!(
        listing.iter().find(|a| a.username == "Kit").unwrap().rank,
        Rank::User
    );
}

#[tokio::test]
async fn a_wrong_jellyfin_password_is_counted_like_any_other() {
    let install = install().await;
    let per_address = bottleship::auth::limits().per_address.tries;
    for n in 0..per_address {
        assert!(matches!(
            jellyfin_login(&install, "robin", "wrong", NOW + i64::from(n)).await,
            JellyfinLogin::Login(LoginOutcome::WrongUsernameOrPassword)
        ));
    }
    assert!(matches!(
        jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 10).await,
        JellyfinLogin::Login(LoginOutcome::TooManyTries { .. })
    ));
}

#[tokio::test]
async fn an_unreachable_jellyfin_says_so_and_counts_nothing() {
    let install = install().await;
    install
        .jellyfin
        .save("http://127.0.0.1:9", None)
        .await
        .unwrap();
    for n in 0..8 {
        assert_eq!(
            jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + n).await,
            JellyfinLogin::Unreachable
        );
    }
    // Sam's own password still works from the same address.
    assert!(matches!(
        install
            .auth
            .start_login("Sam", PASSWORD, home(), NOW + 20)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn a_jellyfin_name_already_used_by_a_bottleship_account_is_never_linked() {
    let install = install().await;
    // "Sam" is Bottleship's own Admin; Jellyfin also has a "Sam".
    assert_eq!(
        jellyfin_login(&install, "sam", "sams jellyfin pw", NOW).await,
        JellyfinLogin::NameTaken
    );
    // Sam's Bottleship account is untouched: still signs in with its own password.
    assert!(matches!(
        install
            .auth
            .start_login("Sam", PASSWORD, home(), NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn a_renamed_jellyfin_user_is_still_the_same_bottleship_account() {
    let install = install().await;
    signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await);
    install.people.lock().unwrap()[0].1 = "Robyn".into();
    signed_in(jellyfin_login(&install, "robyn", "robins jellyfin pw", NOW + 1).await);
    let listing = install.auth.accounts(&install.sam).await.unwrap();
    assert_eq!(listing.len(), 2, "no second account");
    // Bottleship's name for them isn't silently changed.
    assert!(listing.iter().any(|a| a.username == "Robin"));
}

#[tokio::test]
async fn a_jellyfin_account_cant_use_the_normal_form_or_an_email_reset() {
    let install = install().await;
    let robin = signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await);
    let session = match robin.session {
        Session::Member(member) => member,
        other => panic!("{other:?}"),
    };
    // No Bottleship password works for it, not even its Jellyfin one.
    for password in ["robins jellyfin pw", "", "!"] {
        assert!(matches!(
            install
                .auth
                .start_login("Robin", password, home(), NOW + 1)
                .await
                .unwrap(),
            LoginOutcome::WrongUsernameOrPassword | LoginOutcome::TooManyTries { .. }
        ));
    }
    // Its password is Jellyfin's to reset: no email link is ever made.
    let robin_id = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.username == "Robin")
        .unwrap()
        .id;
    let code = match install
        .auth
        .set_email_for(
            &install.sam,
            robin_id,
            Some("robin@example.com"),
            home(),
            NOW + 2,
        )
        .await
        .unwrap()
    {
        Ok(bottleship::auth::EmailChange::Saved { confirm_code, .. }) => confirm_code,
        other => panic!("expected the address saved, got {other:?}"),
    };
    // The address really is confirmed, so only the Jellyfin rule stops the link.
    assert_eq!(
        install.auth.confirm_email(&code, NOW + 3).await.unwrap(),
        bottleship::auth::EmailConfirmed::Yes
    );
    assert_eq!(
        install
            .auth
            .ask_for_reset(
                "robin@example.com",
                "192.168.113.1".parse().unwrap(),
                NOW + 4
            )
            .await
            .unwrap(),
        ResetAsked::Nothing
    );
    assert!(
        install
            .auth
            .account_summary(&session)
            .await
            .unwrap()
            .unwrap()
            .external
            .is_some()
    );
}

#[tokio::test]
async fn a_co_admin_from_jellyfin_still_needs_bottleships_two_factor() {
    let install = install().await;
    signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await);
    let id = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.username == "Robin")
        .unwrap()
        .id;
    install
        .auth
        .set_rank(&install.sam, id, Rank::CoAdmin, home(), NOW + 1)
        .await
        .unwrap();
    // Robin sets up two-factor (signed in again, now as an admin).
    let robin = signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 2).await);
    let member = match &robin.session {
        Session::Admin(admin) => admin.as_member(),
        other => panic!("{other:?}"),
    };
    let SetUpStart::Started(details) = install
        .auth
        .start_second_step(&member, NOW + 3)
        .await
        .unwrap()
    else {
        panic!("expected set-up");
    };
    let code = details.secret.code_at(NOW + 3).unwrap();
    assert!(matches!(
        install
            .auth
            .confirm_second_step(&robin.token, &code, home(), NOW + 3)
            .await
            .unwrap(),
        SetUpConfirm::Done { .. }
    ));
    // Now the Jellyfin password leads to Bottleship's code step.
    assert!(matches!(
        jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 60).await,
        JellyfinLogin::Login(LoginOutcome::CodeNeeded { .. })
    ));
    let _ = NewAccountOutcome::AlreadySetUp;
    let _ = Role::Member;
}

#[tokio::test]
async fn without_jellyfin_connected_nobody_signs_in_with_it() {
    let install = install().await;
    install.jellyfin.forget().await.unwrap();
    assert_eq!(
        jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await,
        JellyfinLogin::NotConnected
    );
}

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn a_jellyfin_password_is_never_reset_in_bottleship() {
    let install = install().await;
    signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await);
    let id = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.username == "Robin")
        .unwrap()
        .id;
    assert_eq!(
        install
            .auth
            .reset_password(&install.sam, id, home(), NOW + 1)
            .await
            .unwrap(),
        bottleship::auth::PasswordResetOutcome::External(bottleship::auth::Service::Jellyfin)
    );
    assert_eq!(
        install
            .auth
            .reset_password_from_server_shell("Robin", NOW + 2)
            .await
            .unwrap(),
        bottleship::auth::ServerReset::External(bottleship::auth::Service::Jellyfin)
    );
    // Still signs in with Jellyfin, and nothing must be changed.
    signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 3).await);
    assert!(!install.auth.must_change_password(id).await.unwrap());
}

// ----- from a browser's side ------------------------------------------------

async fn page(
    install: &Install,
    method: &str,
    path: &str,
    form: &str,
) -> (u16, String, Option<String>) {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let db = install.db.clone();
    let auth = install.auth.clone();
    let app = bottleship::web::router(bottleship::web::AppState {
        traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
        backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
        caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
        mail: bottleship::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            Arc::new(bottleship::mail::Mailbox::default()),
        ),
        jellyfin: install.jellyfin.clone(),
        plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
        oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits: bottleship::visits::Visits::new(),
        updates: bottleship::updates::Updates::new(db.clone()),
        icons: bottleship::icons::Icons::new(db.clone()),
        events: bottleship::events::Events::new(db.clone()),
        library: None,
        themes: None,
        pictures: Default::default(),
        db,
        auth,
        home_networks: Vec::new().into(),
    });
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header("host", "bottleship.lan:8585")
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(form.to_string()))
        .unwrap();
    let peer: std::net::SocketAddr = "192.168.1.20:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let response = app.oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let cookie = response
        .headers()
        .get("set-cookie")
        .map(|value| value.to_str().unwrap().to_string());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned(), cookie)
}

#[tokio::test]
async fn the_jellyfin_form_shows_only_while_jellyfin_is_connected() {
    let install = install().await;
    let (_, with, _) = page(&install, "GET", "/login", "").await;
    assert!(with.contains("action=\"/login/jellyfin\""), "{with}");
    assert!(with.contains("<label class=\"label\" for=\"jellyfin_username\">"));
    install.jellyfin.forget().await.unwrap();
    let (_, without, _) = page(&install, "GET", "/login", "").await;
    assert!(!without.contains("/login/jellyfin"));
    // The usual form is always there.
    assert!(without.contains("action=\"/login\""));
}

#[tokio::test]
async fn signing_in_with_jellyfin_after_it_was_disconnected_says_so() {
    let install = install().await;
    install.jellyfin.forget().await.unwrap();
    // The form was open before Jellyfin was disconnected: the answer is not a
    // silent bounce, the sign-in page tells them what happened.
    let (status, _, cookie) = page(
        &install,
        "POST",
        "/login/jellyfin",
        &form_for("robin", "robins jellyfin pw"),
    )
    .await;
    assert_eq!(status, 303);
    assert!(cookie.is_none());
    let (status, body, _) = page(&install, "GET", "/login?notice=jellyfin_off", "").await;
    assert_eq!(status, 200);
    assert!(
        body.contains("Signing in with Jellyfin is switched off"),
        "{body}"
    );
    assert!(body.contains("ask an admin"), "{body}");
}

#[tokio::test]
async fn signing_in_with_jellyfin_in_the_browser() {
    let install = install().await;
    let (status, _, cookie) = page(
        &install,
        "POST",
        "/login/jellyfin",
        &form_for("robin", "robins jellyfin pw"),
    )
    .await;
    assert_eq!(status, 303);
    assert!(cookie.unwrap().starts_with("bottleship_session="));
    let (status, body, _) = page(
        &install,
        "POST",
        "/login/jellyfin",
        &form_for("sam", "sams jellyfin pw"),
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("Ask an admin"), "{body}");
}

// ----- importing (f54) -------------------------------------------------------

#[tokio::test]
async fn importing_adds_every_jellyfin_user_as_a_user_and_reports_the_rest() {
    let install = install().await;
    let everyone = bottleship::jellyfin::users(
        &install.jellyfin.connection().await.unwrap().unwrap().0,
        "the-api-key",
    )
    .await
    .unwrap();
    let report = install
        .auth
        .import_jellyfin(&install.sam, &everyone, home(), NOW)
        .await
        .unwrap();
    // Robin and Kit are added; Jellyfin's "Sam" clashes with Bottleship's Admin.
    assert_eq!(report.added, ["Kit", "Robin"]);
    assert_eq!(report.name_taken, ["Sam"]);
    assert_eq!(report.already, 0);
    let listing = install.auth.accounts(&install.sam).await.unwrap();
    for name in ["Kit", "Robin"] {
        let account = listing.iter().find(|a| a.username == name).unwrap();
        assert_eq!(account.rank, Rank::User);
        assert_eq!(account.external, Some(bottleship::auth::Service::Jellyfin));
    }
    // No passwords copied: they sign in with Jellyfin, as themselves.
    signed_in(jellyfin_login(&install, "kit", "kits jellyfin pw", NOW + 1).await);
    assert_eq!(install.auth.accounts(&install.sam).await.unwrap().len(), 3);

    // Again: nothing new. Someone gone from Jellyfin is reported, not deleted.
    install
        .people
        .lock()
        .unwrap()
        .retain(|(_, name, _, _)| name != "Kit");
    let everyone = bottleship::jellyfin::users(
        &install.jellyfin.connection().await.unwrap().unwrap().0,
        "the-api-key",
    )
    .await
    .unwrap();
    let again = install
        .auth
        .import_jellyfin(&install.sam, &everyone, home(), NOW + 2)
        .await
        .unwrap();
    assert!(again.added.is_empty());
    assert_eq!(again.already, 1);
    assert_eq!(again.gone, ["Kit"]);
    assert_eq!(install.auth.accounts(&install.sam).await.unwrap().len(), 3);
}

#[tokio::test]
async fn an_account_bottleship_made_in_jellyfin_is_no_name_clash_when_importing() {
    let install = install().await;
    // Bottleship's own member "Bob Jones", and the lower-case account App
    // access made for him in Jellyfin (the id Jellyfin gave is on record).
    install
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, rank)
                    VALUES (50, 'Bob Jones', 'bob jones', 'h', 'member', 1, 'user');
                 INSERT INTO app_connections (id, name, kind, address, created_at)
                    VALUES (7, 'Movies', 'jellyfin', 'http://192.0.2.10:8096', 0);
                 INSERT INTO app_accounts (account_id, username, connection_id, app_id, made_at)
                    VALUES (50, 'bob jones', 7, 'DDDD-4444', 5);",
            )
        })
        .await
        .unwrap();
    install.people.lock().unwrap().push((
        "dddd4444".into(),
        "bob jones".into(),
        "bobs jellyfin pw".into(),
        false,
    ));
    let everyone = bottleship::jellyfin::users(
        &install.jellyfin.connection().await.unwrap().unwrap().0,
        "the-api-key",
    )
    .await
    .unwrap();
    let report = install
        .auth
        .import_jellyfin(&install.sam, &everyone, home(), NOW)
        .await
        .unwrap();
    // Not listed as a clash with his own account, and not added twice; the
    // account of the same name that nobody made (Sam) still is a clash.
    assert_eq!(report.name_taken, ["Sam"]);
    assert_eq!(report.added, ["Kit", "Robin"]);
    assert_eq!(report.already, 1);
    assert_eq!(
        rows(
            &install,
            "SELECT COUNT(*) FROM accounts WHERE username_key = 'bob jones'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn the_jellyfin_page_needs_two_factor_to_change_anything() {
    let install = install().await;
    let (_, _, cookie) = page(
        &install,
        "POST",
        "/login",
        "username=Sam&password=correct+horse+battery",
    )
    .await;
    let cookie = cookie.unwrap().split(';').next().unwrap().to_string();
    let with_cookie = |path: &'static str, method: &'static str, form: &'static str| {
        let install = &install;
        let cookie = cookie.clone();
        async move { page_as(install, method, path, form, &cookie).await }
    };
    let (status, body) = with_cookie("/admin/logins", "GET", "").await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("Only an admin who signed in with two-factor"),
        "{body}"
    );
    for path in [
        "/admin/jellyfin",
        "/admin/jellyfin/check",
        "/admin/jellyfin/import",
        "/admin/jellyfin/forget",
    ] {
        let (status, _) = with_cookie(path, "POST", "address=http%3A%2F%2Fx%3A1").await;
        assert_eq!(status, 403, "{path}");
    }
}

async fn page_as(
    install: &Install,
    method: &str,
    path: &str,
    form: &str,
    cookie: &str,
) -> (u16, String) {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let db = install.db.clone();
    let auth = install.auth.clone();
    let app = bottleship::web::router(bottleship::web::AppState {
        traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
        backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
        caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
        mail: bottleship::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            Arc::new(bottleship::mail::Mailbox::default()),
        ),
        jellyfin: install.jellyfin.clone(),
        plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
        oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits: bottleship::visits::Visits::new(),
        updates: bottleship::updates::Updates::new(db.clone()),
        icons: bottleship::icons::Icons::new(db.clone()),
        events: bottleship::events::Events::new(db.clone()),
        library: None,
        themes: None,
        pictures: Default::default(),
        db,
        auth,
        home_networks: Vec::new().into(),
    });
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header("host", "bottleship.lan:8585")
        .header("sec-fetch-site", "same-origin")
        .header("cookie", cookie)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(form.to_string()))
        .unwrap();
    let peer: std::net::SocketAddr = "192.168.1.20:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let response = app.oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

/// The Jellyfin sign-in form's fields, as a browser sends them.
fn form_for(name: &str, password: &str) -> String {
    format!(
        "jellyfin_username={name}&jellyfin_password={}",
        password.replace(' ', "+")
    )
}

// ----- from the reviews of step 17 -------------------------------------------

#[tokio::test]
async fn a_jellyfin_name_that_breaks_bottleships_rules_is_refused() {
    let install = install().await;
    install
        .people
        .lock()
        .unwrap()
        .push(("dddd4444".into(), "Robin ".into(), "pw".into(), false));
    install.people.lock().unwrap().push((
        "eeee5555".into(),
        "Rob\u{00A0}In".into(),
        "pw2".into(),
        false,
    ));
    // An ordinary space between words is fine from Jellyfin since
    // 2026-12-14 ("Rob In"); a look-alike space never is. (What is typed is
    // trimmed before Jellyfin sees it, so a trailing space only shows up
    // through import, below, where it is tidied away.)
    for (name, pw) in [("rob\u{00A0}in", "pw2")] {
        assert_eq!(
            jellyfin_login(&install, name, pw, NOW).await,
            JellyfinLogin::BadName,
            "{name:?}"
        );
    }
    let everyone: Vec<bottleship::jellyfin::JellyfinUser> = install
        .people
        .lock()
        .unwrap()
        .iter()
        .map(|(id, name, _, _)| bottleship::jellyfin::JellyfinUser {
            id: id.clone(),
            name: name.clone(),
            is_admin: false,
            disabled: false,
        })
        .collect();
    let report = install
        .auth
        .import_jellyfin(&install.sam, &everyone, home(), NOW)
        .await
        .unwrap();
    // "Robin " is tidied to "Robin"; only the look-alike space is refused.
    assert_eq!(report.bad_name.len(), 1, "{report:?}");
    assert!(
        install
            .auth
            .accounts(&install.sam)
            .await
            .unwrap()
            .iter()
            .all(|a| !a.username.ends_with(' '))
    );
}

#[tokio::test]
async fn jellyfin_guesses_count_against_the_name_too() {
    let install = install().await;
    let per_account = bottleship::auth::limits().per_account.tries;
    // One guess each from many addresses, all at Robin.
    for n in 0..per_account {
        let from = IpAddr::from([192, 168, 220 + ((n / 200) as u8), (n % 200) as u8 + 1]);
        install
            .auth
            .start_jellyfin_login(
                &install.jellyfin,
                "robin",
                "wrong",
                from,
                NOW + i64::from(n),
            )
            .await
            .unwrap();
    }
    let fresh = IpAddr::from([192, 168, 209, 9]);
    assert!(matches!(
        install
            .auth
            .start_jellyfin_login(
                &install.jellyfin,
                "robin",
                "robins jellyfin pw",
                fresh,
                NOW + 60
            )
            .await
            .unwrap(),
        JellyfinLogin::Login(LoginOutcome::TooManyTries { .. })
    ));
}

#[tokio::test]
async fn importing_signs_out_people_gone_from_jellyfin() {
    let install = install().await;
    let robin = signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await);
    install
        .people
        .lock()
        .unwrap()
        .retain(|(_, name, _, _)| name != "Robin");
    let everyone = bottleship::jellyfin::users(
        &install.jellyfin.connection().await.unwrap().unwrap().0,
        "the-api-key",
    )
    .await
    .unwrap();
    let report = install
        .auth
        .import_jellyfin(&install.sam, &everyone, home(), NOW + 1)
        .await
        .unwrap();
    assert_eq!(report.gone, ["Robin"]);
    assert_eq!(
        install
            .auth
            .session_for_token(&robin.token, NOW + 2)
            .await
            .unwrap(),
        None
    );
}

/// A Jellyfin that accepts and never answers: Bottleship gives up, and it isn't a
/// wrong try.
#[tokio::test]
async fn a_jellyfin_that_never_answers_times_out_and_counts_nothing() {
    let install = install().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            held.push(socket);
        }
    });
    install.jellyfin.save(&address, None).await.unwrap();
    assert_eq!(
        jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await,
        JellyfinLogin::Unreachable
    );
    assert!(matches!(
        install
            .auth
            .start_login("Sam", PASSWORD, home(), NOW + 20)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

#[tokio::test]
async fn a_huge_answer_from_jellyfin_is_refused() {
    let install = install().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 4096];
            let _ = socket.read(&mut buffer).await;
            let body = "x".repeat(3 * 1024 * 1024);
            let _ = socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    install.jellyfin.save(&address, None).await.unwrap();
    assert_eq!(
        jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await,
        JellyfinLogin::Unreachable
    );
}

#[tokio::test]
async fn a_jellyfin_user_isnt_asked_for_a_bottleship_password_on_the_account_page() {
    let install = install().await;
    let (_, _, cookie) = page(
        &install,
        "POST",
        "/login/jellyfin",
        &form_for("robin", "robins jellyfin pw"),
    )
    .await;
    let cookie = cookie.unwrap().split(';').next().unwrap().to_string();
    let (status, body) = page_as(&install, "GET", "/account", "", &cookie).await;
    assert_eq!(status, 200);
    assert!(!body.contains("name=\"email_password\""), "{body}");
    assert!(!body.contains("name=\"current_password\""));
    assert!(
        body.contains("Ask an admin to set your email address"),
        "{body}"
    );
}

/// #35 for Jellyfin: a household behind one address signing in at once.
/// Tries are counted before Jellyfin answers, so without a cap on tries in
/// flight the ones still waiting would make the address look like a guesser.
#[tokio::test]
async fn many_right_jellyfin_sign_ins_at_once_from_one_address_all_get_in() {
    let install = install().await;
    // The account exists first, so the burst only signs in.
    signed_in(jellyfin_login(&install, "robin", "robins jellyfin pw", NOW).await);
    let at_once = bottleship::auth::limits().per_address.tries as usize * 3;

    let mut sign_ins = tokio::task::JoinSet::new();
    for _ in 0..at_once {
        let (auth, jellyfin) = (install.auth.clone(), install.jellyfin.clone());
        sign_ins.spawn(async move {
            auth.start_jellyfin_login(&jellyfin, "robin", "robins jellyfin pw", home(), NOW)
                .await
        });
    }
    let mut refused = Vec::new();
    while let Some(outcome) = sign_ins.join_next().await {
        let outcome = outcome.unwrap().unwrap();
        if !matches!(outcome, JellyfinLogin::Login(LoginOutcome::LoggedIn(_))) {
            refused.push(outcome);
        }
    }
    assert!(
        refused.is_empty(),
        "{} of {at_once} were refused: {refused:?}",
        refused.len()
    );
}

/// The cap on tries in flight doesn't open a gap: wrong passwords sent at
/// once from one address still stop at the address's limit.
#[tokio::test]
async fn wrong_jellyfin_passwords_at_once_still_stop_at_the_limit() {
    let install = install().await;
    let allowed = bottleship::auth::limits().per_address.tries as usize;

    let mut tries = tokio::task::JoinSet::new();
    for n in 0..allowed * 3 {
        let (auth, jellyfin) = (install.auth.clone(), install.jellyfin.clone());
        tries.spawn(async move {
            auth.start_jellyfin_login(&jellyfin, &format!("guess{n}"), "wrong", home(), NOW)
                .await
        });
    }
    let mut asked = 0;
    while let Some(outcome) = tries.join_next().await {
        match outcome.unwrap().unwrap() {
            JellyfinLogin::Login(LoginOutcome::WrongUsernameOrPassword) => asked += 1,
            JellyfinLogin::Login(LoginOutcome::TooManyTries { .. }) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(asked, allowed, "wrong tries checked with Jellyfin");
}

// ----- time-limited access (#315) -------------------------------------------

async fn rows(install: &Install, sql: &'static str) -> i64 {
    install
        .db
        .call(move |db| db.query_row(sql, [], |row| row.get(0)))
        .await
        .unwrap()
}

/// Robin signs in with Jellyfin (making the account), then an admin locks it.
async fn robin_locked(install: &Install) -> bottleship::auth::LoggedIn {
    let first = signed_in(jellyfin_login(install, "robin", "robins jellyfin pw", NOW).await);
    let robin = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "Robin")
        .unwrap();
    assert_eq!(
        install
            .auth
            .change_access(
                &install.sam,
                robin.id,
                bottleship::auth::AccessAction::LockNow,
                home(),
                NOW + 5,
            )
            .await
            .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    first
}

#[tokio::test]
async fn an_ended_member_is_refused_with_jellyfin_only_after_jellyfin_vouches() {
    let install = install().await;
    let first = robin_locked(&install).await;
    // The sign-in that was open ended with the lock.
    assert_eq!(
        install
            .auth
            .session_for_token(&first.token, NOW + 6)
            .await
            .unwrap(),
        None
    );
    let sessions = rows(&install, "SELECT COUNT(*) FROM sessions").await;

    // Jellyfin vouches: refused, no session row, a line in the log.
    assert!(matches!(
        jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 10).await,
        JellyfinLogin::Login(LoginOutcome::AccessEnded)
    ));
    assert_eq!(
        rows(&install, "SELECT COUNT(*) FROM sessions").await,
        sessions
    );
    assert_eq!(
        rows(
            &install,
            "SELECT COUNT(*) FROM activity WHERE event = 'sign_in_refused_access_ended'"
        )
        .await,
        1
    );

    // Jellyfin does not vouch: the ordinary wrong answer, no hint of a lock.
    assert!(matches!(
        jellyfin_login(&install, "robin", "not the password", NOW + 11).await,
        JellyfinLogin::Login(LoginOutcome::WrongUsernameOrPassword)
    ));
    assert_eq!(
        rows(
            &install,
            "SELECT COUNT(*) FROM activity WHERE event = 'sign_in_refused_access_ended'"
        )
        .await,
        1
    );
    // Still one Robin: never a second account.
    assert_eq!(install.auth.accounts(&install.sam).await.unwrap().len(), 2);
}

#[tokio::test]
async fn the_refusal_after_jellyfin_vouches_has_the_plain_words() {
    let install = install().await;
    robin_locked(&install).await;
    let outcome = jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 10).await;
    assert_eq!(outcome, JellyfinLogin::Login(LoginOutcome::AccessEnded));
    assert!(
        bottleship::web::text::Text::AccessEnded
            .say(bottleship::web::text::Language::English)
            .starts_with("Your access has ended.")
    );
}

#[tokio::test]
async fn importing_from_jellyfin_never_unlocks_a_locked_account() {
    let install = install().await;
    robin_locked(&install).await;
    let everyone = bottleship::jellyfin::users(
        &install.jellyfin.connection().await.unwrap().unwrap().0,
        "the-api-key",
    )
    .await
    .unwrap();
    let report = install
        .auth
        .import_jellyfin(&install.sam, &everyone, home(), NOW + 20)
        .await
        .unwrap();
    // Robin was already there: counted as such, not touched.
    assert_eq!(report.already, 1);
    let robin = install
        .auth
        .accounts(&install.sam)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "Robin")
        .unwrap();
    assert!(robin.locked.is_some());
    assert!(matches!(
        jellyfin_login(&install, "robin", "robins jellyfin pw", NOW + 21).await,
        JellyfinLogin::Login(LoginOutcome::AccessEnded)
    ));
}

// The import buttons are on Users too (2026-12-06). The button
// shows on Users once Jellyfin has its API key, and posts to the same place.
#[tokio::test]
async fn the_users_page_has_the_jellyfin_import_button_once_it_can_be_used() {
    let install = install().await;
    let (_, _, cookie) = page(
        &install,
        "POST",
        "/login",
        "username=Sam&password=correct+horse+battery",
    )
    .await;
    let cookie = cookie.unwrap().split(';').next().unwrap().to_string();
    let button = "action=\"/admin/jellyfin/import\"";
    // Connected without a key: nothing to import with yet.
    let (status, without) = page_as(&install, "GET", "/admin/users", "", &cookie).await;
    assert_eq!(status, 200, "{without}");
    assert!(!without.contains(button), "{without}");
    let address = install.jellyfin.saved_address().await.unwrap().unwrap();
    install
        .jellyfin
        .save(&address, Some("the-api-key".to_string()))
        .await
        .unwrap();
    let (_, with) = page_as(&install, "GET", "/admin/users", "", &cookie).await;
    assert!(with.contains(button), "{with}");
    assert!(with.contains("Import users from Jellyfin"), "{with}");
}
