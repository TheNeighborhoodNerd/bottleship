#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Body;
use axum::http::HeaderValue;
use tower::ServiceExt;

use super::*;
use crate::auth::{AdminSession, LoginOutcome, SecretKey};
use crate::config::Config;

async fn admin_page(who: AdminSession) -> String {
    format!("admin {}", who.account_id().get())
}

async fn where_from(
    axum::Extension(ClientAddress(address)): axum::Extension<ClientAddress>,
) -> String {
    address.to_string()
}

async fn test_state() -> (AppState, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = crate::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let state = AppState {
        traefik: crate::traefik::Traefik::for_tests(db.clone(), &auth),
        backups: crate::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
        mail: crate::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            std::sync::Arc::new(crate::mail::Mailbox::default()),
        ),
        jellyfin: crate::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
        plex: crate::plex::Plex::new(db.clone(), auth.plex_sealer()),
        oidc: crate::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits: crate::visits::Visits::new(),
        updates: crate::updates::Updates::new(db.clone()),
        icons: crate::icons::Icons::new(db.clone()),
        caddy: crate::caddy::Caddy::new(db.clone(), Default::default()),
        events: crate::events::Events::new(db.clone()),
        library: None,
        themes: None,
        pictures: Default::default(),
        db,
        auth,
        home_networks: Vec::new().into(),
    };
    (state, folder)
}

#[tokio::test]
async fn a_login_cookie_opens_an_admin_page_and_nothing_else_does() {
    let (state, _folder) = test_state().await;
    let auth = state.auth.clone();
    let app = behind_the_gate(
        Routes::new()
            .admin_get("/admin", admin_page)
            .public_get("/where", where_from),
        state,
    );

    auth.create_first_admin("Sam", "correct horse battery", now())
        .await
        .unwrap();
    let LoginOutcome::LoggedIn(done) = auth
        .start_login(
            "Sam",
            "correct horse battery",
            "192.168.1.20".parse().unwrap(),
            now(),
        )
        .await
        .unwrap()
    else {
        panic!("expected to be logged in");
    };

    let request = |cookie: Option<String>, path: &str| {
        let mut request = Request::get(path).body(Body::empty()).unwrap();
        let peer: SocketAddr = "192.168.1.20:50000".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        if let Some(cookie) = cookie {
            request
                .headers_mut()
                .insert(COOKIE, HeaderValue::from_str(&cookie).unwrap());
        }
        request
    };
    let status = async |cookie: Option<String>| {
        app.clone()
            .oneshot(request(cookie, "/admin"))
            .await
            .unwrap()
            .status()
    };

    assert_eq!(status(None).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        status(Some("bottleship_session=made-up".to_string())).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status(Some(format!("bottleship_session={}", done.token))).await,
        StatusCode::OK
    );
    // The online cookie name is not accepted in home-network mode.
    assert_eq!(
        status(Some(format!("__Host-bottleship_session={}", done.token))).await,
        StatusCode::UNAUTHORIZED
    );

    // After logging out, the same cookie opens nothing.
    auth.log_out(&done.token).await.unwrap();
    assert_eq!(
        status(Some(format!("bottleship_session={}", done.token))).await,
        StatusCode::UNAUTHORIZED
    );

    // Pages are told the connection's real address.
    let response = app.clone().oneshot(request(None, "/where")).await.unwrap();
    let body = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(&body[..], b"192.168.1.20");
}

fn cookies(values: &[&'static str]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for value in values {
        headers.append(COOKIE, HeaderValue::from_static(value));
    }
    headers
}

#[test]
fn the_login_cookie_is_found_among_others() {
    let headers = cookies(&["theme=dark; bottleship_session=abc123; other=1"]);
    assert_eq!(
        session_token(&headers, Exposure::HomeNetworkOnly),
        Some("abc123".to_string())
    );
    assert_eq!(
        session_token(&cookies(&[]), Exposure::HomeNetworkOnly),
        None
    );
    assert_eq!(
        session_token(
            &cookies(&["bottleship_session="]),
            Exposure::HomeNetworkOnly
        ),
        None
    );
}

#[test]
fn each_mode_only_accepts_its_own_cookie_name() {
    let headers = cookies(&["bottleship_session=plain; __Host-bottleship_session=strict"]);
    assert_eq!(
        session_token(&headers, Exposure::HomeNetworkOnly),
        Some("plain".to_string())
    );
    assert_eq!(
        session_token(&headers, Exposure::Online),
        Some("strict".to_string())
    );
    // Online, the plain-named cookie alone logs nobody in.
    assert_eq!(
        session_token(&cookies(&["bottleship_session=plain"]), Exposure::Online),
        None
    );
}

#[test]
fn two_login_cookies_are_trusted_less_than_one() {
    for headers in [
        cookies(&["bottleship_session=one; bottleship_session=two"]),
        cookies(&["bottleship_session=one", "bottleship_session=two"]),
    ] {
        assert_eq!(session_token(&headers, Exposure::HomeNetworkOnly), None);
    }
}

#[test]
fn the_cookie_is_locked_down_as_far_as_each_mode_allows() {
    let home = session_cookie(Exposure::HomeNetworkOnly, "abc");
    assert!(home.starts_with("bottleship_session=abc; "));
    assert!(home.contains("HttpOnly"));
    assert!(home.contains("SameSite=Lax"));
    assert!(!home.contains("Secure"));

    let online = session_cookie(Exposure::Online, "abc");
    assert!(online.starts_with("__Host-bottleship_session=abc; "));
    assert!(online.contains("Path=/;"));
    assert!(online.contains("HttpOnly"));
    assert!(online.contains("SameSite=Lax"));
    assert!(online.ends_with("; Secure"));
    // `__Host-` cookies must not name a domain.
    assert!(!online.contains("Domain"));

    for exposure in [Exposure::HomeNetworkOnly, Exposure::Online] {
        assert!(clear_session_cookie(exposure).contains("Max-Age=0"));
    }
}

/// How long what must not wait for the writer may take in the two tests below.
/// They hold the writer until this is over, so what does wait never gets
/// through, however long this is: it only allows for a slow, busy computer.
const WRITER_HELD: std::time::Duration = std::time::Duration::from_secs(30);

#[tokio::test]
async fn service_reads_and_healthz_do_not_wait_for_the_writer() {
    let (state, _folder) = test_state().await;
    state
        .jellyfin
        .save("http://jellyfin.lan:8096", Some("key-123".into()))
        .await
        .unwrap();
    let existing_client_id = state.plex.client_id().await.unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let writer = state.db.clone();
    let slow_write = tokio::spawn(async move {
        writer
            .call(move |connection| {
                connection.execute(
                    "INSERT INTO settings (key, value) VALUES ('slow-test', '1')",
                    [],
                )?;
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
    });
    entered_rx.await.unwrap();

    let result = tokio::time::timeout(WRITER_HELD, async {
        assert!(state.jellyfin.is_connected().await);
        assert_eq!(
            state.jellyfin.saved_address().await.unwrap().as_deref(),
            Some("http://jellyfin.lan:8096")
        );
        assert!(!state.plex.is_connected().await);
        assert_eq!(state.plex.client_id().await.unwrap(), existing_client_id);
        assert!(!state.mail.is_set_up().await.unwrap());
        assert!(state.mail.settings().await.unwrap().is_none());
        assert!(!state.backups.settings().await.unwrap().has_passphrase);
        assert!(state.backups.key().await.unwrap().is_none());
        assert_eq!(healthz(State(state.clone())).await, (StatusCode::OK, "ok"));
    })
    .await;

    let _ = release_tx.send(());
    slow_write.await.unwrap().unwrap();
    result.expect("service reads and healthz waited for the writer");
}

#[tokio::test]
async fn rate_limited_api_token_requests_do_not_wait_for_the_writer() {
    let (state, _folder) = test_state().await;
    let from: IpAddr = "198.51.100.42".parse().unwrap();
    let at = now();
    let valid_site_token = state
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO accounts (username, username_key, password_hash, role, owner, created_at)
                 VALUES ('Sam', 'sam', 'hash', 'admin', 1, ?1)",
                [at],
            )?;
            let admin_id = db.last_insert_rowid();
            db.execute(
                "INSERT INTO sites (address, created_at) VALUES ('blog.lan', ?1)",
                [at],
            )?;
            let site_id = db.last_insert_rowid();
            let (_, token) = crate::tokens::make(
                db,
                "CI",
                crate::tokens::Power::SiteUpload,
                Some(site_id),
                admin_id,
                None,
                at,
            )?
            .unwrap();
            for i in 0..10 {
                crate::tokens::wrong_guess(db, from, at - i)?;
            }
            Ok(token)
        })
        .await
        .unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let writer = state.db.clone();
    let slow_write = tokio::spawn(async move {
        writer
            .call(move |_connection| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
    });
    entered_rx.await.unwrap();

    let make_context = || Context {
        state: state.clone(),
        from,
        session: None,
        token: None,
        query: crate::web::form::FormAnswers::parse(""),
        host: None,
        at_home: false,
        scheme: crate::net::Scheme::Https,
        plex_cookie: None,
        fetch_site: None,
        referrer: None,
        here: "/".to_string(),
        agent: String::new(),
    };
    let bad_headers = {
        let mut h = HeaderMap::new();
        h.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("Bearer bst_0000000000000000000000000000000000000000000"),
        );
        h
    };
    let wrong_site_headers = {
        let mut h = HeaderMap::new();
        h.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {valid_site_token}")).unwrap(),
        );
        h
    };

    let result = tokio::time::timeout(WRITER_HELD, async {
        let v1 = pages::api_v1::me(make_context(), bad_headers.clone()).await;
        assert_eq!(v1.status(), StatusCode::TOO_MANY_REQUESTS);

        let site_bad = pages::api_sites::upload(
            axum::extract::Path("blog.lan".to_string()),
            make_context(),
            bad_headers,
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(site_bad.status(), StatusCode::TOO_MANY_REQUESTS);

        let site_forbidden = pages::api_sites::upload(
            axum::extract::Path("other.lan".to_string()),
            make_context(),
            wrong_site_headers,
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(site_forbidden.status(), StatusCode::TOO_MANY_REQUESTS);
    })
    .await;

    let _ = release_tx.send(());
    slow_write.await.unwrap().unwrap();
    result.expect("rate-limited API token requests waited for the writer");
}

/// Every admin-only route counts as an admin page for "admin pages only
/// from home" (audit 2026-11-30, #390: Machines and Containers were missed
/// because they live outside /admin). Read from the router's own source.
#[test]
fn every_admin_route_is_an_admin_page() {
    let router = include_str!("router.rs");
    let common = include_str!("pages/common.rs");
    let value_of = |name: &str| -> Option<String> {
        let start = common.find(&format!("pub const {name}: &str = \""))?;
        let rest = &common[start..];
        let open = rest.find('"')? + 1;
        let close = rest[open..].find('"')? + open;
        Some(rest[open..close].to_string())
    };
    let mut checked = 0;
    for marker in [".admin_", ".two_step_admin_"] {
        for (at, _) in router.match_indices(marker) {
            let after = &router[at..];
            let Some(open) = after.find('(') else {
                continue;
            };
            let argument: String = after[open + 1..]
                .trim_start()
                .chars()
                .take_while(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '"' | '/' | '-')
                })
                .collect();
            let name = argument.rsplit("::").next().unwrap_or("");
            let path = if name.starts_with('"') {
                name.trim_matches('"').to_string()
            } else {
                // A route whose address this can't read must fail the test,
                // never be skipped quietly.
                value_of(name).unwrap_or_else(|| panic!("can't read the address of {name}"))
            };
            assert!(super::is_admin_path(&path), "{path} ({name}) isn't covered");
            checked += 1;
        }
    }
    assert!(checked > 200, "only {checked} admin routes found");
}
