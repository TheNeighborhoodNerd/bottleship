//! Roadmap step 1 "done when": Bottleship starts, keeps its data in one SQLite file,
//! and answers a health check.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::db::Db;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tower::ServiceExt;

fn app(db: Db) -> Router {
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    router(AppState {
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
        db,
        auth,
        home_networks: Vec::new().into(),
    })
}

/// A request as the real server would see it: with the address of the
/// connection it arrived on.
fn get_from(address: &str, path: &str) -> Request<Body> {
    let mut request = Request::get(path).body(Body::empty()).unwrap();
    let peer: SocketAddr = address.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

fn get(path: &str) -> Request<Body> {
    get_from("192.168.1.20:50000", path)
}

fn config_in(dir: &tempfile::TempDir) -> Config {
    Config::with_data_dir(dir.path().to_path_buf())
}

#[tokio::test]
async fn opening_creates_one_database_file_in_the_data_folder() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(&dir);

    let db = bottleship::db::open(&config).await.unwrap();
    db.close().await;

    assert!(config.database_path().is_file());
    // After a clean close, SQLite's helper files (-wal, -shm) are gone, so a
    // copy of this one file is a complete copy of the data.
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["bottleship.db".to_string()]);
}

#[tokio::test]
async fn data_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(&dir);

    let db = bottleship::db::open(&config).await.unwrap();
    db.call(|connection| {
        connection.execute(
            "INSERT INTO hub_site_settings (hub_site_id, key, value) VALUES (1, 'site_name', 'My lab')",
            [],
        )
    })
    .await
    .unwrap();
    db.close().await;

    // Opening again also re-runs the migrations, which must change nothing.
    let db = bottleship::db::open(&config).await.unwrap();
    let value: String = db
        .call(|connection| {
            connection.query_row(
                "SELECT value FROM hub_site_settings WHERE key = 'site_name'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(value, "My lab");
}

#[tokio::test]
async fn the_database_checks_links_between_tables() {
    let dir = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&config_in(&dir)).await.unwrap();

    let enabled: i64 = db
        .call(|connection| connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(enabled, 1);
}

#[tokio::test]
async fn health_check_answers_ok() {
    let dir = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&config_in(&dir)).await.unwrap();

    let response = app(db).oneshot(get("/healthz")).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], b"ok");
}

#[tokio::test]
async fn health_check_reports_a_closed_database() {
    let dir = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&config_in(&dir)).await.unwrap();
    db.close().await;

    let response = app(db).oneshot(get("/healthz")).await.unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn unknown_addresses_are_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&config_in(&dir)).await.unwrap();

    // `/admin` used to stand in here, until the admin home was built.
    let response = app(db).oneshot(get("/no-such-page")).await.unwrap();

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_fresh_bottleship_refuses_visitors_from_outside_the_home_network() {
    let dir = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&config_in(&dir)).await.unwrap();

    // A router port forwarded by hand: the visitor's own address shows up.
    let response = app(db)
        .oneshot(get_from("203.0.113.9:50000", "/healthz"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("home-network mode"), "{text}");
}

#[tokio::test]
async fn a_fresh_bottleship_refuses_requests_sent_through_a_proxy_or_to_a_domain() {
    let dir = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&config_in(&dir)).await.unwrap();
    let app = app(db);

    // A proxy on the home network, pointed at Bottleship by hand.
    let mut proxied = get("/healthz");
    proxied
        .headers_mut()
        .insert("x-forwarded-for", "198.51.100.4".parse().unwrap());
    let response = app.clone().oneshot(proxied).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // The same proxy with its tell-tale headers removed still gives itself
    // away by the public name it serves.
    let mut named = get("/healthz");
    named
        .headers_mut()
        .insert("host", "bottleship.example.com".parse().unwrap());
    let response = app.clone().oneshot(named).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // A faked "I'm at home" header from outside changes nothing.
    let mut forged = get_from("203.0.113.9:50000", "/healthz");
    forged
        .headers_mut()
        .insert("x-forwarded-for", "192.168.1.20".parse().unwrap());
    let response = app.oneshot(forged).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_request_with_no_known_origin_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&config_in(&dir)).await.unwrap();

    // Without the connection's address Bottleship can't run its checks, so it
    // must not answer as if they had passed.
    let response = app(db)
        .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn a_missing_data_folder_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(dir.path().join("new").join("nested"));

    let db = bottleship::db::open(&config).await.unwrap();
    db.close().await;

    assert!(config.database_path().is_file());
}

#[test]
fn a_file_where_the_data_folder_should_be_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-a-folder");
    std::fs::write(&file, b"").unwrap();

    let error = bottleship::db::prepare_data_dir(&file).unwrap_err();
    assert!(error.to_string().contains("not a folder"), "{error}");
}

#[test]
fn a_read_only_data_folder_is_refused_with_a_clear_reason() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();

    // The root user may write anywhere, so "read-only" means nothing to it.
    // CI runs as root; there this test can't check anything and steps aside.
    if std::fs::write(dir.path().join("root-check"), b"").is_ok() {
        eprintln!("skipped: running as a user that ignores folder permissions");
        return;
    }

    let result = bottleship::db::prepare_data_dir(dir.path());
    // Restore so the temporary folder can be cleaned up.
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();

    let error = result.unwrap_err();
    assert!(
        error.to_string().contains("not allowed to write"),
        "{error}"
    );
}

#[test]
fn the_version_command_prints_the_version() {
    for asked in ["--version", "version"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_bottleship"))
            .arg(asked)
            .output()
            .unwrap();
        assert!(out.status.success(), "{asked}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("bottleship {}\n", bottleship::VERSION)
        );
    }
}
