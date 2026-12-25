//! Edge security (step 28, s49): requests that try to get around the owner's
//! Caddy are refused, counted and shown to admins.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use bottleship::auth::{Auth, SecretKey};
use bottleship::caddy::edge::EdgeKind;
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const ONLINE: &str = "example.com";
const HOME_PEER: &str = "192.168.1.20:50000";
const CADDY_PEER: &str = "127.0.0.1:40000";
const OUTSIDE_PEER: &str = "203.0.113.5:40000";

struct Server {
    app: Router,
    db: bottleship::db::Db,
    caddy: bottleship::caddy::Caddy,
    _folder: TempDir,
}

struct Answer {
    status: StatusCode,
    cookie: Option<String>,
    location: String,
    body: String,
}

fn now() -> i64 {
    bottleship::web::now()
}

impl Server {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(folder.path().to_path_buf());
        let db = bottleship::db::open(&config).await.unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let caddy = bottleship::caddy::Caddy::new(db.clone(), Default::default());
        let mailbox = std::sync::Arc::new(bottleship::mail::Mailbox::default());
        let app = router(AppState {
            traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
            backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
            mail: bottleship::mail::Mail::new(db.clone(), auth.mail_sealer(), mailbox),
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
            db,
            caddy,
            _folder: folder,
        }
    }

    async fn setting(&self, name: &'static str, value: String) {
        self.db
            .call(move |db| {
                db.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    (name, value),
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Online at example.com; returns Caddy's key.
    async fn go_online(&self) -> String {
        let key = self.caddy.proxy_key().await.unwrap().unwrap();
        self.setting("exposure", "online".into()).await;
        self.setting("caddy_domain", ONLINE.into()).await;
        key
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        host: &str,
        peer: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Answer {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if method == "POST" {
            request = request
                .header("content-type", "application/x-www-form-urlencoded")
                .header("sec-fetch-site", "same-origin");
        }
        let mut request = request.body(Body::from(body.to_string())).unwrap();
        let peer: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let cookie = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|value| {
                value
                    .to_str()
                    .unwrap()
                    .split(';')
                    .next()
                    .unwrap()
                    .to_string()
            })
            .find(|pair| pair.starts_with("bottleship_session="));
        let location = response
            .headers()
            .get("location")
            .map(|value| value.to_str().unwrap().to_string())
            .unwrap_or_default();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            cookie,
            location,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn home(&self, path: &str, headers: &[(&str, &str)]) -> Answer {
        self.send("GET", path, "bottleship.lan:8585", HOME_PEER, headers, "")
            .await
    }

    async fn seen_all(&self) {
        self.db
            .call(|db| {
                db.execute("UPDATE edge_events SET seen_at = 1", [])?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn kinds(&self) -> Vec<(EdgeKind, String)> {
        self.caddy.write_edge_notes().await.unwrap();
        self.caddy
            .edge_events()
            .await
            .unwrap()
            .into_iter()
            .map(|event| (event.kind, event.address))
            .collect()
    }

    /// The admin signed in from the home network (home-network mode).
    async fn admin_cookie(&self) -> String {
        let answer = self
            .send(
                "POST",
                "/login",
                "bottleship.lan:8585",
                HOME_PEER,
                &[],
                &format!("username=Sam&password={}", PASSWORD.replace(' ', "+")),
            )
            .await;
        answer.cookie.expect("signed in")
    }
}

fn through_caddy<'a>(key: &'a str, visitor: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("x-bottleship-proxy-key", key),
        ("x-bottleship-proxy", "caddy"),
        ("x-bottleship-client-ip", visitor),
        ("x-bottleship-scheme", "https"),
        ("x-forwarded-for", visitor),
    ]
}

#[tokio::test]
async fn home_mode_counts_what_it_refuses_by_kind() {
    let server = Server::new().await;
    let proxied = server
        .home("/login", &[("x-forwarded-for", "198.51.100.7")])
        .await;
    assert_eq!(proxied.status, StatusCode::FORBIDDEN);
    let outside = server
        .send(
            "GET",
            "/login",
            "bottleship.lan:8585",
            OUTSIDE_PEER,
            &[],
            "",
        )
        .await;
    assert_eq!(outside.status, StatusCode::FORBIDDEN);
    let public = server
        .send(
            "GET",
            "/login",
            "bottleship.example.net",
            HOME_PEER,
            &[],
            "",
        )
        .await;
    assert_eq!(public.status, StatusCode::FORBIDDEN);
    // An ordinary visit at home is not counted.
    assert_eq!(server.home("/login", &[]).await.status, StatusCode::OK);
    let mut kinds = server.kinds().await;
    kinds.sort_by_key(|(kind, _)| kind.key());
    assert_eq!(
        kinds,
        vec![
            (EdgeKind::OutsideAtHome, "203.0.113.5".to_string()),
            (EdgeKind::ProxyAtHome, "192.168.1.20".to_string()),
            (EdgeKind::PublicNameAtHome, "192.168.1.20".to_string()),
        ]
    );
}

#[tokio::test]
async fn online_a_request_without_the_key_is_refused_and_counted() {
    let server = Server::new().await;
    let key = server.go_online().await;
    let direct = server
        .send("GET", "/login", ONLINE, HOME_PEER, &[], "")
        .await;
    assert_eq!(direct.status, StatusCode::FORBIDDEN);
    // The right key from outside: refused, and told apart (the key leaked).
    let leaked = server
        .send(
            "GET",
            "/login",
            ONLINE,
            OUTSIDE_PEER,
            &through_caddy(&key, "203.0.113.5"),
            "",
        )
        .await;
    assert_eq!(leaked.status, StatusCode::FORBIDDEN);
    // Through Caddy: let through, not counted.
    let fine = server
        .send(
            "GET",
            "/login",
            ONLINE,
            CADDY_PEER,
            &through_caddy(&key, "203.0.113.9"),
            "",
        )
        .await;
    assert_eq!(fine.status, StatusCode::OK);
    // Docker's health check from this machine is never counted.
    let health = server
        .send("GET", "/healthz", ONLINE, CADDY_PEER, &[], "")
        .await;
    assert_eq!(health.status, StatusCode::OK);
    let mut kinds = server.kinds().await;
    kinds.sort_by_key(|(kind, _)| kind.key());
    assert_eq!(
        kinds,
        vec![
            (EdgeKind::KeyFromOutside, "203.0.113.5".to_string()),
            (EdgeKind::NotThroughCaddy, "192.168.1.20".to_string()),
        ]
    );
}

#[tokio::test]
async fn a_proxy_before_caddy_is_counted_unless_the_owner_expects_one() {
    let server = Server::new().await;
    let key = server.go_online().await;
    let mut headers = through_caddy(&key, "192.168.1.30");
    headers.push(("cf-connecting-ip", "198.51.100.7"));
    let answer = server
        .send("GET", "/login", ONLINE, CADDY_PEER, &headers, "")
        .await;
    assert_eq!(answer.status, StatusCode::OK, "still served");
    assert_eq!(
        server.kinds().await,
        vec![(EdgeKind::ProxyBeforeCaddy, "192.168.1.30".to_string())]
    );
    server.seen_all().await;
    server.setting("caddy_front_proxy", "1".into()).await;
    let answer = server
        .send("GET", "/login", ONLINE, CADDY_PEER, &headers, "")
        .await;
    assert_eq!(answer.status, StatusCode::OK);
    let events = {
        server.caddy.write_edge_notes().await.unwrap();
        server.caddy.edge_events().await.unwrap()
    };
    assert!(
        events.iter().all(|event| event.seen),
        "expected: no new warning"
    );
}

#[tokio::test]
async fn caddys_old_key_works_only_until_its_time_is_up() {
    let server = Server::new().await;
    let key = server.go_online().await;
    let old = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    server.setting("caddy_previous_key", old.into()).await;
    server
        .setting("caddy_previous_key_until", (now() + 120).to_string())
        .await;
    let with_old = server
        .send(
            "GET",
            "/login",
            ONLINE,
            CADDY_PEER,
            &through_caddy(old, "203.0.113.9"),
            "",
        )
        .await;
    assert_eq!(with_old.status, StatusCode::OK);
    server
        .setting("caddy_previous_key_until", (now() - 1).to_string())
        .await;
    let too_late = server
        .send(
            "GET",
            "/login",
            ONLINE,
            CADDY_PEER,
            &through_caddy(old, "203.0.113.9"),
            "",
        )
        .await;
    assert_eq!(too_late.status, StatusCode::FORBIDDEN);
    let with_new = server
        .send(
            "GET",
            "/login",
            ONLINE,
            CADDY_PEER,
            &through_caddy(&key, "203.0.113.9"),
            "",
        )
        .await;
    assert_eq!(with_new.status, StatusCode::OK);
}

#[tokio::test]
async fn a_flood_of_one_kind_keeps_ten_rows_and_never_pushes_out_another_kind() {
    let server = Server::new().await;
    let key = server.go_online().await;
    // A leaked key, used once from outside.
    server
        .send(
            "GET",
            "/login",
            ONLINE,
            OUTSIDE_PEER,
            &through_caddy(&key, "203.0.113.5"),
            "",
        )
        .await;
    server.caddy.write_edge_notes().await.unwrap();
    // Then anyone sends a proxy's header through Caddy from 300 addresses.
    for n in 0..300u32 {
        let visitor = format!("198.51.{}.{}", n / 250, n % 250 + 1);
        let mut headers = through_caddy(&key, &visitor);
        headers.push(("via", "1.1 noise"));
        server
            .send("GET", "/login", ONLINE, CADDY_PEER, &headers, "")
            .await;
    }
    let kept = server.kinds().await;
    let noise = kept
        .iter()
        .filter(|(kind, _)| *kind == EdgeKind::ProxyBeforeCaddy)
        .count();
    assert_eq!(noise, 10);
    assert!(kept.contains(&(EdgeKind::KeyFromOutside, "203.0.113.5".to_string())));
}

#[tokio::test]
async fn traefiks_own_x_real_ip_is_not_a_proxy_before_caddy() {
    let server = Server::new().await;
    let key = server.go_online().await;
    let headers = [
        ("x-bottleship-proxy-key", key.as_str()),
        ("x-bottleship-proxy", "traefik"),
        ("x-real-ip", "203.0.113.9"),
        ("x-forwarded-proto", "https"),
    ];
    let answer = server
        .send("GET", "/login", ONLINE, CADDY_PEER, &headers, "")
        .await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(server.kinds().await.is_empty());
}

#[tokio::test]
async fn the_overview_shows_warnings_until_marked_seen_and_again_if_it_happens_again() {
    let server = Server::new().await;
    let cookie = server.admin_cookie().await;
    let overview = server.home("/admin", &[("cookie", &cookie)]).await;
    assert_eq!(overview.status, StatusCode::OK);
    assert!(!overview.body.contains("edge-notice"), "nothing yet");

    server
        .home("/login", &[("x-forwarded-for", "198.51.100.7")])
        .await;
    server.caddy.write_edge_notes().await.unwrap();
    let overview = server.home("/admin", &[("cookie", &cookie)]).await;
    assert!(overview.body.contains("edge-notice"));
    assert!(overview.body.contains("look-at-heading"));
    // One line on the overview; the Proxy page has the details.
    assert!(
        overview
            .body
            .contains("1 address tried to get around your Caddy."),
        "{}",
        overview.body
    );

    // Marking them seen needs two-factor (review, 2026-11-18): a password
    // alone can't hide a warning.
    let refused = server
        .send(
            "POST",
            "/admin/caddy/edge-seen",
            "bottleship.lan:8585",
            HOME_PEER,
            &[("cookie", &cookie)],
            "",
        )
        .await;
    assert_ne!(refused.location, "/admin/caddy?tab=checks#edge-heading");
    assert!(
        server
            .caddy
            .edge_events()
            .await
            .unwrap()
            .iter()
            .all(|e| !e.seen)
    );
    server.seen_all().await;
    let overview = server.home("/admin", &[("cookie", &cookie)]).await;
    assert!(!overview.body.contains("edge-notice"));
    let caddy_page = server
        .home("/admin/caddy?tab=checks", &[("cookie", &cookie)])
        .await;
    assert!(caddy_page.body.contains("edge-heading"));
    assert!(caddy_page.body.contains("Seen"));

    server
        .home("/login", &[("x-forwarded-for", "198.51.100.7")])
        .await;
    server.caddy.write_edge_notes().await.unwrap();
    let overview = server.home("/admin", &[("cookie", &cookie)]).await;
    assert!(overview.body.contains("edge-notice"), "back again");
}

#[tokio::test]
async fn a_member_cant_mark_warnings_seen() {
    let server = Server::new().await;
    let answer = server
        .send(
            "POST",
            "/admin/caddy/edge-seen",
            "bottleship.lan:8585",
            HOME_PEER,
            &[],
            "",
        )
        .await;
    assert_ne!(answer.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn the_self_tests_own_request_counts_once_and_only_through_caddy() {
    let server = Server::new().await;
    let key = server.go_online().await;
    let code = server.caddy.new_probe(now()).unwrap();
    let path = format!("/.bottleship/self-test/{code}");
    let direct = server.send("GET", &path, ONLINE, HOME_PEER, &[], "").await;
    assert_eq!(direct.status, StatusCode::FORBIDDEN, "not through Caddy");
    let wrong = server
        .send(
            "GET",
            "/.bottleship/self-test/nope",
            ONLINE,
            CADDY_PEER,
            &through_caddy(&key, "203.0.113.9"),
            "",
        )
        .await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND);
    let arrived = server
        .send(
            "GET",
            &path,
            ONLINE,
            CADDY_PEER,
            &through_caddy(&key, "203.0.113.9"),
            "",
        )
        .await;
    assert_eq!(arrived.status, StatusCode::NO_CONTENT);
    let again = server
        .send(
            "GET",
            &path,
            ONLINE,
            CADDY_PEER,
            &through_caddy(&key, "203.0.113.9"),
            "",
        )
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND, "once only");
}

#[tokio::test]
async fn a_failed_self_test_shows_on_the_overview_and_the_caddy_page() {
    let server = Server::new().await;
    let cookie = server.admin_cookie().await;
    let report = r#"{"at":1800000000,"lines":[{"check":"app_shut","subject":"sonarr.example.com","verdict":"app_open","detail":"200"}]}"#;
    server.setting("edge_self_test", report.into()).await;
    let overview = server.home("/admin", &[("cookie", &cookie)]).await;
    assert!(overview.body.contains("self-test-notice"));
    let page = server
        .home("/admin/caddy?tab=checks", &[("cookie", &cookie)])
        .await;
    assert!(page.body.contains("sonarr.example.com"));
    assert!(page.body.contains("Answers without Bottleship"));
    let passed = r#"{"at":1800000000,"lines":[{"check":"app_shut","subject":"sonarr.example.com","verdict":"passed","detail":"302"}]}"#;
    server.setting("edge_self_test", passed.into()).await;
    let overview = server.home("/admin", &[("cookie", &cookie)]).await;
    assert!(!overview.body.contains("self-test-notice"));
}

// ----- #497: visitors that all look like one container address -------------

impl Server {
    /// A direct request from `peer`, in home-network mode.
    async fn from(&self, peer: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        self.send("GET", path, "bottleship.lan:8585", peer, headers, "")
            .await
    }

    async fn admin_cookie_from(&self, peer: &str) -> String {
        let answer = self
            .send(
                "POST",
                "/login",
                "bottleship.lan:8585",
                peer,
                &[],
                &format!("username=Sam&password={}", PASSWORD.replace(' ', "+")),
            )
            .await;
        answer.cookie.expect("signed in")
    }
}

#[tokio::test]
async fn masked_addresses_raise_the_notice() {
    let server = Server::new().await;
    const MASKED: &str = "10.0.2.100:40000";
    let cookie = server.admin_cookie_from(MASKED).await;
    for _ in 0..4 {
        server.from(MASKED, "/login", &[]).await;
    }
    let overview = server.from(MASKED, "/admin", &[("cookie", &cookie)]).await;
    assert_eq!(overview.status, StatusCode::OK);
    assert!(overview.body.contains("masked-notice"), "{}", overview.body);
    assert!(
        overview
            .body
            .contains("Bottleship can&#39;t see where visitors come from")
            || overview
                .body
                .contains("Bottleship can't see where visitors come from")
    );
    assert!(overview.body.contains("Network=pasta"));
    assert!(server.caddy.addresses_look_masked());
}

#[tokio::test]
async fn varied_home_addresses_do_not() {
    let server = Server::new().await;
    let cookie = server.admin_cookie_from("192.168.1.20:50000").await;
    for peer in [
        "192.168.1.21:5000",
        "192.168.1.22:5000",
        "192.168.1.20:5000",
        "192.168.1.21:5000",
        "192.168.1.22:5000",
    ] {
        server.from(peer, "/login", &[]).await;
    }
    let overview = server
        .from(HOME_PEER, "/admin", &[("cookie", &cookie)])
        .await;
    assert_eq!(overview.status, StatusCode::OK);
    assert!(!overview.body.contains("masked-notice"));
    assert!(!server.caddy.addresses_look_masked());
}

#[tokio::test]
async fn few_visits_do_not_raise_the_notice() {
    let server = Server::new().await;
    server.from("10.0.2.100:40000", "/login", &[]).await;
    server.from("10.0.2.100:40000", "/login", &[]).await;
    assert!(!server.caddy.addresses_look_masked());
}

#[tokio::test]
async fn notice_not_shown_online() {
    let server = Server::new().await;
    const MASKED: &str = "10.0.2.100:40000";
    let cookie = server.admin_cookie_from(MASKED).await;
    for _ in 0..6 {
        server.from(MASKED, "/login", &[]).await;
    }
    assert!(server.caddy.addresses_look_masked());
    // Online, visits arrive through Caddy: the notice is for home-network mode only.
    let key = server.go_online().await;
    let mut headers = through_caddy(&key, "203.0.113.9");
    headers.push(("cookie", &cookie));
    let overview = server
        .send("GET", "/admin", ONLINE, CADDY_PEER, &headers, "")
        .await;
    assert!(!overview.body.contains("masked-notice"));
}
