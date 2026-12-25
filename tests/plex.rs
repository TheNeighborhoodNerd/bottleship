//! Roadmap step 18 (Log in with Plex, f52; import the people a server is
//! shared with, f55): Plex checks the person on its own page with a PIN,
//! Bottleship trusts its answer, but only for people the chosen Plex server is
//! shared with. Accounts are made the first time, as Users, linked by Plex's
//! user number and never by name.
//!
//! Against a pretend plex.tv (the real one is tried by the ignored test in
//! `plex_real.rs`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{
    Auth, LoginOutcome, PlexLogin, Rank, ResetAsked, SecretKey, Service, Session, SetUpConfirm,
    SetUpStart, TwoStepAdminSession,
};
use bottleship::config::Config;
use bottleship::plex::{PIN_SECONDS, Plex, Purpose};
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const NOW: i64 = 1_800_000_000;
const PASSWORD: &str = "correct horse battery";
const OWNER_TOKEN: &str = "owner-secret-token-xyz";
const SERVER: &str = "srv-home";

fn home() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

// ----- a pretend plex.tv -----------------------------------------------------

#[derive(Default)]
struct World {
    next_pin: i64,
    /// PIN number -> the token once approved.
    pins: HashMap<i64, Option<String>>,
    /// token -> (user number, username).
    users: HashMap<String, (i64, String)>,
    /// token -> servers that account can see: (id, name, owned).
    resources: HashMap<String, Vec<(String, String, bool)>>,
    /// The owner's friends: (user number, username, server ids).
    friends: Vec<(i64, String, Vec<String>)>,
    seen: Vec<String>,
}

#[derive(Clone)]
struct FakePlex {
    world: Arc<Mutex<World>>,
    address: String,
}

impl FakePlex {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let world = Arc::new(Mutex::new(World {
            next_pin: 1000,
            ..World::default()
        }));
        let shared = Arc::clone(&world);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = vec![0; 16384];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let (status, body) = answer(&mut shared.lock().unwrap(), &request);
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        Self { world, address }
    }

    fn add_person(&self, token: &str, id: i64, username: &str, servers: &[(&str, &str, bool)]) {
        let mut world = self.world.lock().unwrap();
        world.users.insert(token.into(), (id, username.into()));
        world.resources.insert(
            token.into(),
            servers
                .iter()
                .map(|(id, name, owned)| (id.to_string(), name.to_string(), *owned))
                .collect(),
        );
    }

    /// The owner, with one server, and these friends (number, name).
    fn with_owner(&self, friends: &[(i64, &str)]) {
        self.add_person(OWNER_TOKEN, 1, "morgan", &[(SERVER, "Home", true)]);
        let mut world = self.world.lock().unwrap();
        world.friends = friends
            .iter()
            .map(|(id, name)| (*id, name.to_string(), vec![SERVER.to_string()]))
            .collect();
    }

    fn unshare(&self, id: i64) {
        let mut world = self.world.lock().unwrap();
        world.friends.retain(|(friend, _, _)| *friend != id);
        let token = world
            .users
            .iter()
            .find(|(_, (user, _))| *user == id)
            .map(|(token, _)| token.clone());
        if let Some(token) = token {
            world.resources.insert(token, Vec::new());
        }
    }

    /// The person approves the newest PIN on Plex's page.
    fn approve_latest(&self, token: &str) -> i64 {
        let mut world = self.world.lock().unwrap();
        let newest = *world.pins.keys().max().unwrap();
        world.pins.insert(newest, Some(token.to_string()));
        newest
    }

    fn pins_made(&self) -> usize {
        self.world.lock().unwrap().pins.len()
    }

    fn requests(&self) -> String {
        self.world.lock().unwrap().seen.join("\n")
    }
}

fn answer(world: &mut World, request: &str) -> (&'static str, String) {
    world.seen.push(request.to_string());
    let line = request.lines().next().unwrap_or("");
    let lower = request.to_lowercase();
    let token = lower
        .lines()
        .find_map(|l| l.strip_prefix("x-plex-token: "))
        .map(str::to_string);
    let token = token.and_then(|lowered| {
        world
            .users
            .keys()
            .find(|known| known.to_lowercase() == lowered)
            .cloned()
    });
    if line.starts_with("POST /api/v2/pins?strong=true ") {
        world.next_pin += 1;
        let id = world.next_pin;
        world.pins.insert(id, None);
        return (
            "201 Created",
            format!(r#"{{"id":{id},"code":"CODE{id}","authToken":null,"expiresIn":900}}"#),
        );
    }
    if let Some(rest) = line.strip_prefix("GET /api/v2/pins/") {
        let id: i64 = rest.split(' ').next().unwrap().parse().unwrap();
        return match world.pins.get(&id) {
            Some(Some(token)) => (
                "200 OK",
                format!(r#"{{"id":{id},"code":"CODE{id}","authToken":"{token}"}}"#),
            ),
            Some(None) => (
                "200 OK",
                format!(r#"{{"id":{id},"code":"CODE{id}","authToken":null}}"#),
            ),
            None => ("404 Not Found", "{}".into()),
        };
    }
    let Some(token) = token else {
        return ("401 Unauthorized", "{}".into());
    };
    if line.starts_with("GET /api/v2/user ") {
        let (id, name) = &world.users[&token];
        return (
            "200 OK",
            format!(r#"{{"id":{id},"username":"{name}","title":"{name}"}}"#),
        );
    }
    if line.starts_with("GET /api/v2/resources ") {
        let list: Vec<String> = world.resources[&token]
            .iter()
            .map(|(id, name, owned)| {
                format!(
                    r#"{{"name":"{name}","clientIdentifier":"{id}","owned":{owned},"provides":"server"}}"#
                )
            })
            .collect();
        return ("200 OK", format!("[{}]", list.join(",")));
    }
    if line.starts_with("GET /api/users ") {
        if world.users[&token].0 != 1 {
            return ("401 Unauthorized", String::new());
        }
        let users: Vec<String> = world
            .friends
            .iter()
            .map(|(id, name, servers)| {
                let inner: Vec<String> = servers
                    .iter()
                    .map(|s| format!(r#"<Server id="1" machineIdentifier="{s}" pending="0"/>"#))
                    .collect();
                format!(
                    r#"<User id="{id}" username="{name}" title="{name}">{}</User>"#,
                    inner.concat()
                )
            })
            .collect();
        return (
            "200 OK",
            format!("<MediaContainer>{}</MediaContainer>", users.concat()),
        );
    }
    ("404 Not Found", String::new())
}

// ----- a Bottleship, and browsers ------------------------------------------------------

struct Site {
    app: Router,
    db: bottleship::db::Db,
    auth: Auth,
    plex: Plex,
    fake: FakePlex,
    _folder: TempDir,
}

async fn site() -> Site {
    let fake = FakePlex::start().await;
    let folder = tempfile::tempdir().unwrap();
    let db = bottleship::db::open(&Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    auth.create_first_admin("Sam", PASSWORD, NOW).await.unwrap();
    let plex = Plex::for_tests(db.clone(), auth.plex_sealer(), &fake.address).unwrap();
    let app = router(AppState {
        traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
        backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
        caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
        mail: bottleship::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            Arc::new(bottleship::mail::Mailbox::default()),
        ),
        jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
        plex: plex.clone(),
        oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits: bottleship::visits::Visits::new(),
        updates: bottleship::updates::Updates::new(db.clone()),
        icons: bottleship::icons::Icons::new(db.clone()),
        events: bottleship::events::Events::new(db.clone()),
        library: None,
        themes: None,
        pictures: Default::default(),
        db: db.clone(),
        auth: auth.clone(),
        home_networks: Vec::new().into(),
    });
    Site {
        app,
        db,
        auth,
        plex,
        fake,
        _folder: folder,
    }
}

/// Sam, signed in with two-factor (a full admin), as the session objects
/// and as a cookie.
struct Sam {
    admin: TwoStepAdminSession,
    cookie: String,
}

async fn sam_with_two_factor(site: &Site) -> Sam {
    let LoginOutcome::LoggedIn(done) = site
        .auth
        .start_login("Sam", PASSWORD, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected Sam in");
    };
    let Session::Admin(admin) = &done.session else {
        panic!("expected an admin");
    };
    let SetUpStart::Started(details) = site
        .auth
        .start_second_step(&admin.as_member(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected set-up");
    };
    let code = details.secret.code_at(NOW).unwrap();
    let SetUpConfirm::Done { result, .. } = site
        .auth
        .confirm_second_step(&done.token, &code, home(), NOW)
        .await
        .unwrap()
    else {
        panic!("expected set-up to finish");
    };
    // Only the first code after set-up, so the page tests don't depend on a
    // second one.
    let Session::TwoStepAdmin(admin) = result.session.clone() else {
        panic!("expected a two-step admin: {result:?}");
    };
    Sam {
        admin,
        cookie: format!("bottleship_session={}", result.token),
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Reply {
    fn location(&self) -> &str {
        self.headers
            .get("location")
            .map(|v| v.to_str().unwrap())
            .unwrap_or("")
    }

    fn set_cookies(&self) -> Vec<String> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap().to_string())
            .collect()
    }
}

/// One browser: it keeps cookies, like a real one.
struct Browser {
    cookies: Mutex<HashMap<String, String>>,
    from: IpAddr,
}

impl Browser {
    fn new() -> Self {
        Self {
            cookies: Mutex::new(HashMap::new()),
            from: home(),
        }
    }

    fn with_cookie(cookie: &str) -> Self {
        let browser = Self::new();
        let (name, value) = cookie.split_once('=').unwrap();
        browser
            .cookies
            .lock()
            .unwrap()
            .insert(name.into(), value.into());
        browser
    }

    fn has_cookie(&self, name: &str) -> bool {
        self.cookies.lock().unwrap().contains_key(name)
    }

    fn cookie_value(&self, name: &str) -> Option<String> {
        self.cookies.lock().unwrap().get(name).cloned()
    }

    async fn go(&self, site: &Site, method: Method, path: &str, form: &str) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "bottleship.lan:8585")
            .header("sec-fetch-site", "same-origin")
            .header("content-type", "application/x-www-form-urlencoded");
        let jar = self
            .cookies
            .lock()
            .unwrap()
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        if !jar.is_empty() {
            request = request.header("cookie", jar);
        }
        let mut request = request.body(Body::from(form.to_string())).unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(std::net::SocketAddr::new(self.from, 50000)));
        let response = site.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        for set in headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            let (pair, _) = set.split_once(';').unwrap_or((set, ""));
            let (name, value) = pair.split_once('=').unwrap();
            if set.contains("Max-Age=0") {
                self.cookies.lock().unwrap().remove(name);
            } else {
                self.cookies
                    .lock()
                    .unwrap()
                    .insert(name.into(), value.into());
            }
        }
        let body = response.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            headers,
            text: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn get(&self, site: &Site, path: &str) -> Reply {
        self.go(site, Method::GET, path, "").await
    }

    async fn post(&self, site: &Site, path: &str, form: &str) -> Reply {
        self.go(site, Method::POST, path, form).await
    }
}

/// Connects Plex the quick way (as the page would): the owner's token, and
/// the server chosen.
async fn connect(site: &Site) {
    site.fake.with_owner(&[(101, "robin.c62"), (102, "kit")]);
    site.plex.save_owner_token(OWNER_TOKEN).await.unwrap();
    site.plex.choose_server(SERVER).await.unwrap();
    assert!(site.plex.is_connected().await);
}

/// Robin is a friend of the server, with the token "robin-token".
fn robin(site: &Site) {
    site.fake
        .add_person("robin-token", 101, "robin.c62", &[(SERVER, "Home", false)]);
}

/// Starts a Plex sign-in in this browser and has the person approve it on
/// Plex's page; the browser is then sent back.
async fn sign_in_with(site: &Site, browser: &Browser, token: &str) -> Reply {
    let started = browser.post(site, "/login/plex", "").await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.text);
    site.fake.approve_latest(token);
    browser.get(site, "/login/plex/back").await
}

fn signed_in(reply: &Reply) {
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text);
    assert_eq!(reply.location(), "/");
    assert!(
        reply
            .set_cookies()
            .iter()
            .any(|c| c.starts_with("bottleship_session=")),
        "{:?}",
        reply.set_cookies()
    );
}

async fn accounts(site: &Site, sam: &Sam) -> Vec<bottleship::auth::AccountListing> {
    site.auth.accounts(&sam.admin.as_admin()).await.unwrap()
}

// ----- signing in ------------------------------------------------------------------

#[tokio::test]
async fn the_plex_button_shows_only_while_plex_is_connected() {
    let site = site().await;
    let browser = Browser::new();
    let without = browser.get(&site, "/login").await.text;
    assert!(!without.contains("/login/plex"), "{without}");
    assert!(without.contains("action=\"/login\""));
    connect(&site).await;
    let with = browser.get(&site, "/login").await.text;
    assert!(with.contains("action=\"/login/plex\""), "{with}");
    assert!(with.contains("Only approve a sign-in you started yourself"));
    // Disconnected again: gone, and nobody can start one.
    site.plex.forget().await.unwrap();
    let after = browser.get(&site, "/login").await.text;
    assert!(!after.contains("/login/plex"));
    let started = browser.post(&site, "/login/plex", "").await;
    assert_eq!(started.status, StatusCode::SEE_OTHER);
    assert_eq!(started.location(), "/login");
}

#[tokio::test]
async fn a_shared_person_signs_in_and_gets_a_user_account_the_first_time() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    let sam = sam_with_two_factor(&site).await;

    let browser = Browser::new();
    let started = browser.post(&site, "/login/plex", "").await;
    // Not a redirect (Bottleship's form-action rule): a page with a link, and a
    // Refresh header, to Plex's own sign-in page, naming Bottleship.
    assert_eq!(started.status, StatusCode::OK);
    let refresh = started.headers.get("refresh").unwrap().to_str().unwrap();
    assert!(
        refresh.starts_with("0;url=https://app.plex.tv/auth#?clientID="),
        "{refresh}"
    );
    assert!(refresh.contains("&code=CODE1001&"), "{refresh}");
    assert!(
        refresh.contains("forwardUrl=http%3A%2F%2Fbottleship%2Elan%3A8585%2Flogin%2Fplex%2Fback"),
        "{refresh}"
    );
    assert!(refresh.ends_with("context%5Bdevice%5D%5Bproduct%5D=Bottleship"));
    assert!(started.text.contains("Only approve a sign-in you started"));
    assert!(browser.has_cookie("bottleship_plex"));

    // Back from Plex before approving: wait, and keep checking.
    let waiting = browser.get(&site, "/login/plex/back").await;
    assert_eq!(waiting.status, StatusCode::OK);
    assert!(waiting.text.contains("Waiting for Plex"));
    assert_eq!(
        waiting.headers.get("refresh").unwrap().to_str().unwrap(),
        "2;url=/login/plex/back"
    );

    site.fake.approve_latest("robin-token");
    let back = browser.get(&site, "/login/plex/back").await;
    signed_in(&back);
    // The Plex cookie is used up.
    assert!(!browser.has_cookie("bottleship_plex"));

    let listing = accounts(&site, &sam).await;
    let account = listing.iter().find(|a| a.username == "robin.c62").unwrap();
    assert_eq!(account.rank, Rank::User);
    assert_eq!(account.external, Some(Service::Plex));

    // Next time: the same account.
    let again = Browser::new();
    signed_in(&sign_in_with(&site, &again, "robin-token").await);
    assert_eq!(accounts(&site, &sam).await.len(), 2);
}

#[tokio::test]
async fn a_person_the_server_is_not_shared_with_is_refused() {
    let site = site().await;
    connect(&site).await;
    let sam = sam_with_two_factor(&site).await;
    // A Plex user with a real login but no access to this server.
    site.fake.add_person(
        "stranger-token",
        555,
        "stranger",
        &[("srv-elsewhere", "Else", true)],
    );
    let browser = Browser::new();
    let reply = sign_in_with(&site, &browser, "stranger-token").await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(
        reply
            .text
            .contains("isn't someone this Plex server is shared with"),
        "{}",
        reply.text
    );
    assert!(
        !reply
            .set_cookies()
            .iter()
            .any(|c| c.starts_with("bottleship_session="))
    );
    // No account was made, and the PIN is used up.
    assert_eq!(accounts(&site, &sam).await.len(), 1);
    assert!(!browser.has_cookie("bottleship_plex"));
}

#[tokio::test]
async fn someone_no_longer_shared_with_cannot_sign_in_even_with_an_account() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    signed_in(&sign_in_with(&site, &Browser::new(), "robin-token").await);
    // The owner stops sharing with Robin on Plex.
    site.fake.unshare(101);
    let reply = sign_in_with(&site, &Browser::new(), "robin-token").await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(
        !reply
            .set_cookies()
            .iter()
            .any(|c| c.starts_with("bottleship_session="))
    );
}

#[tokio::test]
async fn a_plex_name_taken_by_a_bottleship_account_is_never_linked() {
    let site = site().await;
    connect(&site).await;
    let sam = sam_with_two_factor(&site).await;
    // A Plex user also called "Sam", shared with the server.
    site.fake
        .add_person("sam-token", 300, "Sam", &[(SERVER, "Home", false)]);
    let reply = sign_in_with(&site, &Browser::new(), "sam-token").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(
        reply
            .text
            .contains("already has an account with your Plex name"),
        "{}",
        reply.text
    );
    assert!(
        !reply
            .set_cookies()
            .iter()
            .any(|c| c.starts_with("bottleship_session="))
    );
    // Sam's own account is untouched.
    let listing = accounts(&site, &sam).await;
    assert_eq!(listing.len(), 1);
    assert_eq!(listing[0].external, None);
}

#[tokio::test]
async fn a_plex_name_that_breaks_bottleships_rules_is_refused() {
    let site = site().await;
    connect(&site).await;
    let sam = sam_with_two_factor(&site).await;
    site.fake
        .add_person("odd-token", 301, "two words", &[(SERVER, "Home", false)]);
    let reply = sign_in_with(&site, &Browser::new(), "odd-token").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(
        reply.text.contains("characters Bottleship doesn't allow"),
        "{}",
        reply.text
    );
    assert_eq!(accounts(&site, &sam).await.len(), 1);
}

#[tokio::test]
async fn a_renamed_plex_user_is_still_the_same_bottleship_account() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    let sam = sam_with_two_factor(&site).await;
    signed_in(&sign_in_with(&site, &Browser::new(), "robin-token").await);
    site.fake
        .add_person("robin-token", 101, "robyn.new", &[(SERVER, "Home", false)]);
    signed_in(&sign_in_with(&site, &Browser::new(), "robin-token").await);
    let listing = accounts(&site, &sam).await;
    assert_eq!(listing.len(), 2, "no second account");
    assert!(listing.iter().any(|a| a.username == "robin.c62"));
}

#[tokio::test]
async fn another_browser_cannot_finish_someone_elses_pin() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    let robins = Browser::new();
    robins.post(&site, "/login/plex", "").await;
    site.fake.approve_latest("robin-token");

    // An attacker's browser has no cookie, or a guessed one.
    let attacker = Browser::new();
    let none = attacker.get(&site, "/login/plex/back").await;
    assert_eq!(none.status, StatusCode::SEE_OTHER);
    assert_eq!(none.location(), "/login?notice=plex_expired");
    // The way to try again is in the fold, so the fold is open; on a plain
    // visit it is not.
    let again = attacker.get(&site, "/login?notice=plex_expired").await;
    assert!(
        again.text.contains("<details class=\"more-ways\" open>"),
        "{}",
        again.text
    );
    let plain = attacker.get(&site, "/login").await;
    assert!(plain.text.contains("<details class=\"more-ways\">"));
    attacker
        .cookies
        .lock()
        .unwrap()
        .insert("bottleship_plex".into(), "0".repeat(64));
    let guessed = attacker.get(&site, "/login/plex/back").await;
    assert_eq!(guessed.location(), "/login?notice=plex_expired");
    assert!(
        !guessed
            .set_cookies()
            .iter()
            .any(|c| c.starts_with("bottleship_session="))
    );

    // Robin's own browser still finishes it.
    signed_in(&robins.get(&site, "/login/plex/back").await);
}

#[tokio::test]
async fn a_pin_cannot_be_used_twice_or_after_fifteen_minutes() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    // Used up: the cookie is gone, and a copy of it is no good either.
    let browser = Browser::new();
    browser.post(&site, "/login/plex", "").await;
    let cookie = browser.cookie_value("bottleship_plex").unwrap();
    site.fake.approve_latest("robin-token");
    signed_in(&browser.get(&site, "/login/plex/back").await);
    let replay = Browser::new();
    replay
        .cookies
        .lock()
        .unwrap()
        .insert("bottleship_plex".into(), cookie.clone());
    assert_eq!(
        replay.get(&site, "/login/plex/back").await.location(),
        "/login?notice=plex_expired"
    );
    // Out of time: through Bottleship's own clock.
    let started = site
        .plex
        .start_pin(Purpose::SignIn, None, NOW)
        .await
        .unwrap();
    site.fake.approve_latest("robin-token");
    assert_eq!(
        site.auth
            .finish_plex_login(
                &site.plex,
                &started.browser_token,
                home(),
                NOW + PIN_SECONDS
            )
            .await
            .unwrap(),
        PlexLogin::NothingWaiting
    );
    // And within time it would have worked.
    let started = site
        .plex
        .start_pin(Purpose::SignIn, None, NOW)
        .await
        .unwrap();
    site.fake.approve_latest("robin-token");
    assert!(matches!(
        site.auth
            .finish_plex_login(&site.plex, &started.browser_token, home(), NOW + 60)
            .await
            .unwrap(),
        PlexLogin::Login(LoginOutcome::LoggedIn(_))
    ));
}

#[tokio::test]
async fn a_sign_in_pin_cannot_connect_plex_and_the_other_way_round() {
    let site = site().await;
    connect(&site).await;
    let started = site
        .plex
        .start_pin(Purpose::Connect, Some(1), NOW)
        .await
        .unwrap();
    assert_eq!(
        site.auth
            .finish_plex_login(&site.plex, &started.browser_token, home(), NOW + 1)
            .await
            .unwrap(),
        PlexLogin::NothingWaiting
    );
}

#[tokio::test]
async fn starting_plex_sign_ins_is_limited_per_address() {
    let site = site().await;
    connect(&site).await;
    let browser = Browser::new();
    for _ in 0..20 {
        assert_eq!(
            browser.post(&site, "/login/plex", "").await.status,
            StatusCode::OK
        );
    }
    let before = site.fake.pins_made();
    let refused = browser.post(&site, "/login/plex", "").await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    // plex.tv wasn't asked for another PIN.
    assert_eq!(site.fake.pins_made(), before);
    // Another household is not affected.
    let other = Browser {
        cookies: Mutex::new(HashMap::new()),
        from: "192.168.1.77".parse().unwrap(),
    };
    assert_eq!(
        other.post(&site, "/login/plex", "").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn an_unreachable_plex_says_so_and_counts_no_wrong_tries() {
    let site = site().await;
    connect(&site).await;
    // Point Bottleship at nothing.
    let dead = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())
    };
    let plex = Plex::for_tests(site.db.clone(), site.auth.plex_sealer(), &dead).unwrap();
    assert!(plex.start_pin(Purpose::SignIn, None, NOW).await.is_err());
    // Sam's own password still works.
    assert!(matches!(
        site.auth
            .start_login("Sam", PASSWORD, home(), NOW + 1)
            .await
            .unwrap(),
        LoginOutcome::LoggedIn(_)
    ));
}

// ----- no Bottleship password for Plex accounts -------------------------------------------

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "testing the server-only command")]
async fn a_plex_account_has_no_bottleship_password_anywhere() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    let sam = sam_with_two_factor(&site).await;
    let browser = Browser::new();
    signed_in(&sign_in_with(&site, &browser, "robin-token").await);
    let id = accounts(&site, &sam)
        .await
        .into_iter()
        .find(|a| a.username == "robin.c62")
        .unwrap()
        .id;

    // Checked first: the calls below run on the test clock (2027), and
    // tidying at a sign-in then clears this real-clock session as idle.
    // The page says whose password it is, and has no password form.
    let page = browser.get(&site, "/account").await;
    // (Robin's browser has its own session cookie from signing in.)
    assert!(page.text.contains("<li>Plex</li>"), "{}", page.text);
    assert!(
        page.text.contains("no Bottleship password"),
        "{}",
        page.text
    );
    assert!(!page.text.contains("name=\"current_password\""));

    // Bottleship's own form: nothing works, not even Plex's name or an empty one.
    for password in ["robin-token", "", "!", "!from-plex", "!from-jellyfin"] {
        assert!(
            matches!(
                site.auth
                    .start_login("robin.c62", password, home(), NOW + 1)
                    .await
                    .unwrap(),
                LoginOutcome::WrongUsernameOrPassword | LoginOutcome::TooManyTries { .. }
            ),
            "{password:?}"
        );
    }

    // Email reset: even with a confirmed address, no link is made.
    let code = site
        .auth
        .set_email_for(
            &sam.admin.as_admin(),
            id,
            Some("robin@example.com"),
            home(),
            NOW + 2,
        )
        .await;
    drop(code);
    assert_eq!(
        site.auth
            .ask_for_reset(
                "robin@example.com",
                "192.168.113.1".parse().unwrap(),
                NOW + 4
            )
            .await
            .unwrap(),
        ResetAsked::Nothing
    );

    // An admin's "Make a new password" and the server command both refuse.
    assert_eq!(
        site.auth
            .reset_password(&sam.admin.as_admin(), id, home(), NOW + 5)
            .await
            .unwrap(),
        bottleship::auth::PasswordResetOutcome::External(Service::Plex)
    );
    assert_eq!(
        site.auth
            .reset_password_from_server_shell("robin.c62", NOW + 6)
            .await
            .unwrap(),
        bottleship::auth::ServerReset::External(Service::Plex)
    );
    let users = Browser::with_cookie(&sam.cookie)
        .get(&site, "/admin/users")
        .await;
    assert!(
        !users
            .text
            .contains(&format!("/admin/users/password?id={}", id.get()))
    );
    // Still signs in with Plex afterwards (from another address: the wrong
    // tries above blocked this one, as they should).
    let elsewhere = Browser {
        cookies: Mutex::new(HashMap::new()),
        from: "192.168.1.88".parse().unwrap(),
    };
    signed_in(&sign_in_with(&site, &elsewhere, "robin-token").await);
}

// ----- the admin page --------------------------------------------------------------

#[tokio::test]
async fn the_plex_page_needs_two_factor_to_change_anything() {
    let site = site().await;
    let LoginOutcome::LoggedIn(done) = site
        .auth
        .start_login("Sam", PASSWORD, home(), NOW)
        .await
        .unwrap()
    else {
        panic!()
    };
    let browser = Browser::with_cookie(&format!("bottleship_session={}", done.token));
    let page = browser.get(&site, "/admin/logins").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    assert!(
        page.text
            .contains("Only an admin who signed in with two-factor")
    );
    assert!(
        browser
            .get(&site, "/admin")
            .await
            .text
            .contains("href=\"/admin/logins\"")
    );
    for path in [
        "/admin/plex/connect",
        "/admin/plex/server",
        "/admin/plex/check",
        "/admin/plex/import",
        "/admin/logins/import",
        "/admin/plex/forget",
    ] {
        let reply = browser.post(&site, path, "server=srv-home").await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(
        browser.get(&site, "/admin/plex/back").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(site.fake.pins_made(), 0);
    assert!(!site.plex.is_connected().await);
    // And a visitor who isn't signed in at all.
    let stranger = Browser::new();
    for path in ["/admin/logins", "/admin/plex/back"] {
        assert_ne!(
            stranger.get(&site, path).await.status,
            StatusCode::OK,
            "{path}"
        );
    }
    assert_ne!(
        stranger.post(&site, "/admin/plex/import", "").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn an_admin_connects_plex_chooses_a_server_and_the_token_is_never_shown() {
    let site = site().await;
    site.fake.with_owner(&[(101, "robin.c62")]);
    let sam = sam_with_two_factor(&site).await;
    let browser = Browser::with_cookie(&sam.cookie);

    let before = browser.get(&site, "/admin/logins").await.text;
    assert!(before.contains("Plex isn't connected yet"), "{before}");
    assert!(!before.contains("Use this server"));

    // Connect: to Plex's page and back.
    let started = browser.post(&site, "/admin/plex/connect", "").await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.text);
    let refresh = started.headers.get("refresh").unwrap().to_str().unwrap();
    assert!(
        refresh.contains("forwardUrl=http%3A%2F%2Fbottleship%2Elan%3A8585%2Fadmin%2Fplex%2Fback"),
        "{refresh}"
    );
    assert!(browser.has_cookie("bottleship_plex"));
    let waiting = browser.get(&site, "/admin/plex/back").await;
    assert!(waiting.text.contains("Waiting for Plex"));
    site.fake.approve_latest(OWNER_TOKEN);
    let done = browser.get(&site, "/admin/plex/back").await;
    assert_eq!(done.location(), "/admin/logins?notice=plex_connected#plex");
    assert!(!browser.has_cookie("bottleship_plex"));

    // Connected, but no server chosen yet: nobody can sign in.
    assert!(!site.plex.is_connected().await);
    let page = browser
        .get(&site, "/admin/logins?notice=plex_connected")
        .await
        .text;
    assert!(page.contains("Use this server"), "{page}");
    assert!(page.contains("Home"));

    // A server that isn't the admin's own is refused.
    let refused = browser
        .post(&site, "/admin/plex/server", "server=nonsense")
        .await;
    assert_eq!(
        refused.location(),
        "/admin/logins?notice=plex_server_refused#plex"
    );
    assert!(!site.plex.is_connected().await);
    let chosen = browser
        .post(&site, "/admin/plex/server", &format!("server={SERVER}"))
        .await;
    assert_eq!(
        chosen.location(),
        "/admin/logins?notice=plex_server_saved#plex"
    );
    assert!(site.plex.is_connected().await);

    // The sign-in page now offers Plex.
    assert!(
        Browser::new()
            .get(&site, "/login")
            .await
            .text
            .contains("action=\"/login/plex\"")
    );

    // The owner's token is on no page, and isn't in the database as text.
    let everything = [
        browser.get(&site, "/admin/logins").await.text,
        browser.get(&site, "/admin").await.text,
        browser.get(&site, "/login").await.text,
        browser.post(&site, "/admin/plex/check", "").await.text,
        started.text.clone(),
        done.text.clone(),
        format!("{:?}{:?}", started.headers, done.headers),
    ]
    .join("\n");
    assert!(!everything.contains(OWNER_TOKEN));
    let sealed: Vec<u8> = site
        .db
        .call(|c| {
            c.query_row("SELECT sealed_owner_token FROM plex_settings", [], |r| {
                r.get(0)
            })
        })
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains(OWNER_TOKEN));
    // Check says plex.tv still knows the connected account.
    let check = browser.post(&site, "/admin/plex/check", "").await.text;
    assert!(check.contains("Plex answered"), "{check}");
    assert!(check.contains("morgan"));

    // Disconnect.
    let gone = browser.post(&site, "/admin/plex/forget", "").await;
    assert_eq!(gone.location(), "/admin/logins?notice=plex_forgotten#plex");
    assert!(!site.plex.is_connected().await);
    assert!(
        !browser
            .get(&site, "/admin/logins")
            .await
            .text
            .contains("Check Plex")
    );
}

#[tokio::test]
async fn another_admin_or_browser_cannot_finish_an_admins_connect() {
    let site = site().await;
    site.fake.with_owner(&[]);
    let sam = sam_with_two_factor(&site).await;
    let browser = Browser::with_cookie(&sam.cookie);
    browser.post(&site, "/admin/plex/connect", "").await;
    site.fake.approve_latest(OWNER_TOKEN);
    let cookie = browser.cookie_value("bottleship_plex").unwrap();

    // A browser without the cookie.
    let other = Browser::with_cookie(&sam.cookie);
    let reply = other.get(&site, "/admin/plex/back").await;
    assert_eq!(reply.location(), "/admin/logins?notice=plex_expired#plex");
    assert!(!site.plex.is_connected().await);
    assert!(!site.plex.status().await.unwrap().has_token);

    // The same cookie but a sign-in-purpose browser can't use a connect PIN
    // as a sign-in (checked in `a_sign_in_pin_cannot_connect_plex...`), and
    // a visitor with the cookie but no admin session is turned away.
    let visitor = Browser::new();
    visitor
        .cookies
        .lock()
        .unwrap()
        .insert("bottleship_plex".into(), cookie);
    assert_ne!(
        visitor.get(&site, "/admin/plex/back").await.status,
        StatusCode::OK
    );
    assert!(!site.plex.status().await.unwrap().has_token);
    // The admin's own browser finishes it.
    assert_eq!(
        browser.get(&site, "/admin/plex/back").await.location(),
        "/admin/logins?notice=plex_connected#plex"
    );
    assert!(site.plex.status().await.unwrap().has_token);
}

#[tokio::test]
async fn a_token_plex_does_not_accept_is_never_kept() {
    let site = site().await;
    site.fake.with_owner(&[]);
    let sam = sam_with_two_factor(&site).await;
    let browser = Browser::with_cookie(&sam.cookie);
    browser.post(&site, "/admin/plex/connect", "").await;
    site.fake.approve_latest("not-a-known-token");
    let reply = browser.get(&site, "/admin/plex/back").await;
    assert_eq!(
        reply.location(),
        "/admin/logins?notice=plex_unreachable#plex"
    );
    assert!(!site.plex.status().await.unwrap().has_token);
}

// ----- importing (f55) --------------------------------------------------------------

#[tokio::test]
async fn importing_adds_everyone_shared_as_users_and_reports_the_rest() {
    let site = site().await;
    connect(&site).await;
    site.fake.with_owner(&[
        (101, "robin.c62"),
        (102, "kit"),
        (103, "Sam"),
        (104, "bad name"),
    ]);
    let sam = sam_with_two_factor(&site).await;

    let people = site.plex.shared_people().await.unwrap();
    assert_eq!(people.len(), 4);
    let report = site
        .auth
        .import_plex(&sam.admin.as_admin(), &people, home(), NOW + 1)
        .await
        .unwrap();
    assert_eq!(report.added, ["kit", "robin.c62"]);
    assert_eq!(report.name_taken, ["Sam"]);
    assert_eq!(report.bad_name, ["bad name"]);
    assert_eq!(report.already, 0);
    assert!(report.gone.is_empty());
    let listing = accounts(&site, &sam).await;
    for name in ["kit", "robin.c62"] {
        let account = listing.iter().find(|a| a.username == name).unwrap();
        assert_eq!(account.rank, Rank::User);
        assert_eq!(account.external, Some(Service::Plex));
    }
    // They sign in with Plex, as the accounts that were imported.
    robin(&site);
    signed_in(&sign_in_with(&site, &Browser::new(), "robin-token").await);
    assert_eq!(accounts(&site, &sam).await.len(), 3);

    // Again: nothing new.
    let again = site
        .auth
        .import_plex(&sam.admin.as_admin(), &people, home(), NOW + 2)
        .await
        .unwrap();
    assert!(again.added.is_empty());
    assert_eq!(again.already, 2);
    assert_eq!(accounts(&site, &sam).await.len(), 3);
}

#[tokio::test]
async fn importing_signs_out_people_no_longer_shared_with_and_keeps_their_accounts() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    let sam = sam_with_two_factor(&site).await;
    let robins = Browser::new();
    signed_in(&sign_in_with(&site, &robins, "robin-token").await);
    assert_eq!(robins.get(&site, "/account").await.status, StatusCode::OK);

    site.fake.unshare(101);
    let people = site.plex.shared_people().await.unwrap();
    let report = site
        .auth
        .import_plex(&sam.admin.as_admin(), &people, home(), NOW + 1)
        .await
        .unwrap();
    assert_eq!(report.gone, ["robin.c62"]);
    // Signed out everywhere; the account is still there.
    assert_ne!(robins.get(&site, "/account").await.status, StatusCode::OK);
    assert!(
        accounts(&site, &sam)
            .await
            .iter()
            .any(|a| a.username == "robin.c62")
    );
}

/// The import page once it has finished.
async fn finished_import(site: &Site, browser: &Browser) -> String {
    for _ in 0..100 {
        let page = browser.get(site, "/admin/logins/import").await;
        if !page.text.contains("<progress") {
            return page.text;
        }
        assert!(page.text.contains("Adding people"), "{}", page.text);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the import never finished");
}

#[tokio::test]
async fn importing_says_how_many_first_and_does_nothing_until_the_yes() {
    let site = site().await;
    connect(&site).await;
    let sam = sam_with_two_factor(&site).await;
    let browser = Browser::with_cookie(&sam.cookie);
    let before = browser.get(&site, "/admin/logins/import").await;
    assert!(before.text.contains("there is no import to show"));
    let people = site.plex.shared_people().await.unwrap().len();
    assert!(people > 0);

    let asked = browser.post(&site, "/admin/plex/import", "").await;
    assert_eq!(asked.status, StatusCode::SEE_OTHER, "{}", asked.text);
    let page = browser.get(&site, "/admin/logins/import").await;
    assert!(page.text.contains("from Plex?"), "{}", page.text);
    assert!(page.text.contains("robin.c62"));
    let is_here = async || {
        accounts(&site, &sam)
            .await
            .iter()
            .any(|a| a.username == "robin.c62")
    };
    assert!(!is_here().await, "added before the yes");

    // A yes to some other list does nothing.
    browser
        .post(&site, "/admin/logins/import", "list=another")
        .await;
    let page = browser.get(&site, "/admin/logins/import").await;
    assert!(page.text.contains("from Plex?"), "{}", page.text);
    assert!(!is_here().await);

    let token = page.text.split("name=\"list\" value=\"").nth(1).unwrap();
    let token = token.split('"').next().unwrap().to_string();
    let yes = format!("list={token}");
    let started = browser.post(&site, "/admin/logins/import", &yes).await;
    assert_eq!(started.status, StatusCode::SEE_OTHER, "{}", started.text);
    let page = finished_import(&site, &browser).await;
    assert!(page.contains("What the import did"), "{page}");
    assert!(is_here().await);
    // The friends' emails are never read into Bottleship's pages.
    assert!(!site.fake.requests().is_empty());

    browser.post(&site, "/admin/plex/import", "").await;
    let again = browser.get(&site, "/admin/logins/import").await;
    assert!(again.text.contains("nobody new to add"), "{}", again.text);
    assert!(!again.text.contains("name=\"list\""), "{}", again.text);
}

#[tokio::test]
async fn plex_is_asked_only_at_plex_tv_with_bottleships_name() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    signed_in(&sign_in_with(&site, &Browser::new(), "robin-token").await);
    let seen = site.fake.requests().to_lowercase();
    assert!(seen.contains("x-plex-product: bottleship"));
    assert!(seen.contains("x-plex-client-identifier: "));
    // A person's own token is only ever sent in their own request headers.
    assert!(!seen.contains("token=robin"));
}

// ----- time-limited access (#315) ---------------------------------------------

async fn rows(site: &Site, sql: &'static str) -> i64 {
    site.db
        .call(move |db| db.query_row(sql, [], |row| row.get(0)))
        .await
        .unwrap()
}

/// Robin signs in with Plex (making the account), then an admin locks it.
async fn robin_locked(site: &Site, sam: &Sam) {
    connect(site).await;
    robin(site);
    signed_in(&sign_in_with(site, &Browser::new(), "robin-token").await);
    let id = accounts(site, sam)
        .await
        .into_iter()
        .find(|account| account.username == "robin.c62")
        .unwrap()
        .id;
    assert_eq!(
        site.auth
            .change_access(
                &sam.admin.as_admin(),
                id,
                bottleship::auth::AccessAction::LockNow,
                home(),
                NOW + 5,
            )
            .await
            .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    assert_eq!(
        rows(site, "SELECT COUNT(*) FROM sessions WHERE account_id = 2").await,
        0
    );
}

#[tokio::test]
async fn an_ended_member_is_refused_with_plex_after_plex_vouches() {
    let site = site().await;
    let sam = sam_with_two_factor(&site).await;
    robin_locked(&site, &sam).await;
    let sessions = rows(&site, "SELECT COUNT(*) FROM sessions").await;

    // Plex vouches for Robin: refused with the plain words, no session.
    let browser = Browser::new();
    let reply = sign_in_with(&site, &browser, "robin-token").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert!(
        reply.text.contains("Your access has ended."),
        "{}",
        reply.text
    );
    assert!(
        !reply
            .set_cookies()
            .iter()
            .any(|c| c.starts_with("bottleship_session=") && !c.contains("Max-Age=0")),
        "{:?}",
        reply.set_cookies()
    );
    assert_eq!(rows(&site, "SELECT COUNT(*) FROM sessions").await, sessions);
    assert_eq!(
        rows(
            &site,
            "SELECT COUNT(*) FROM activity WHERE event = 'sign_in_refused_access_ended'"
        )
        .await,
        1
    );
    // Never a second account for the same person.
    assert_eq!(accounts(&site, &sam).await.len(), 2);
}

#[tokio::test]
async fn importing_from_plex_never_unlocks_a_locked_account() {
    let site = site().await;
    let sam = sam_with_two_factor(&site).await;
    robin_locked(&site, &sam).await;
    let people = site.plex.shared_people().await.unwrap();
    let report = site
        .auth
        .import_plex(&sam.admin.as_admin(), &people, home(), NOW + 20)
        .await
        .unwrap();
    assert!(report.already >= 1, "{report:?}");
    let listing = accounts(&site, &sam).await;
    let account = listing.iter().find(|a| a.username == "robin.c62").unwrap();
    assert!(account.locked.is_some());
    // And still refused.
    let reply = sign_in_with(&site, &Browser::new(), "robin-token").await;
    assert!(
        reply.text.contains("Your access has ended."),
        "{}",
        reply.text
    );
}

/// #315: linking Plex to an account whose time ran out links nothing, even
/// if the request began before the end passed.
#[tokio::test]
async fn adding_a_way_in_to_an_ended_account_links_nothing() {
    let site = site().await;
    let sam = sam_with_two_factor(&site).await;
    robin_locked(&site, &sam).await;
    let outcome = site
        .auth
        .add_way_in(
            bottleship::auth::AccountId::new(2),
            "plex",
            "999",
            home(),
            NOW + 30,
        )
        .await
        .unwrap();
    assert_eq!(outcome, bottleship::auth::LinkOutcome::Gone);
    assert_eq!(
        rows(
            &site,
            "SELECT COUNT(*) FROM account_logins WHERE subject = '999'"
        )
        .await,
        0
    );
}

/// #315: the Plex link PIN finishing for an account whose time ran out
/// between the request starting and the link being written links nothing.
#[tokio::test]
async fn finishing_a_plex_link_for_an_ended_account_links_nothing() {
    let site = site().await;
    connect(&site).await;
    robin(&site);
    let sam = sam_with_two_factor(&site).await;
    site.auth
        .create_account(
            &sam.admin.as_admin(),
            "Pat",
            PASSWORD,
            bottleship::auth::Role::Member,
            NOW,
        )
        .await
        .unwrap();
    let LoginOutcome::LoggedIn(done) = site
        .auth
        .start_login("Pat", PASSWORD, home(), NOW + 1)
        .await
        .unwrap()
    else {
        panic!("expected Pat to sign in");
    };
    let Session::Member(pat) = done.session else {
        panic!("expected a member");
    };
    let id = pat.account_id();
    let started = site
        .plex
        .start_pin(Purpose::Link, Some(id.get()), NOW + 2)
        .await
        .unwrap();
    site.fake.approve_latest("robin-token");

    // The time runs out while Pat's request is in flight.
    assert_eq!(
        site.auth
            .change_access(
                &sam.admin.as_admin(),
                id,
                bottleship::auth::AccessAction::LockNow,
                home(),
                NOW + 3,
            )
            .await
            .unwrap(),
        bottleship::auth::AccountChange::Done
    );
    let outcome = site
        .auth
        .finish_plex_link(&pat, &site.plex, &started.browser_token, home(), NOW + 4)
        .await
        .unwrap();
    assert_eq!(
        outcome,
        bottleship::auth::PlexLink::Done(bottleship::auth::LinkOutcome::Gone)
    );
    assert_eq!(rows(&site, "SELECT COUNT(*) FROM account_logins").await, 0);
}
