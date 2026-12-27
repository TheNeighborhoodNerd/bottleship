//! The containers view (#323), from a browser's side: `/containers`, who may
//! open it, what it leaves out, and the menu items Containers and Security.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tower::ServiceExt;

const BOTTLESHIP: &str = "bottleship.lan:8585";
const ONLINE: &str = "example.com";
const BLOG_ONLINE: &str = "blog.example.com";
const PASSWORD: &str = "correct horse battery";
const ROBIN_PASSWORD: &str = "robins own password";
const ADDRESS: &str = "192.168.1.20:50000";
const BOUNDARY: &str = "----bottleship-test-boundary";
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
    bytes: Vec<u8>,
}

impl Answer {
    fn location(&self) -> &str {
        self.headers["location"].to_str().unwrap()
    }

    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map(|value| value.to_str().unwrap())
            .unwrap_or("")
    }
}

#[derive(Default)]
struct Browser {
    cookies: HashMap<String, String>,
}

struct Server {
    app: Router,
    auth: Auth,
    db: bottleship::db::Db,
    caddy: bottleship::caddy::Caddy,
    mail: bottleship::mail::Mail,
    mailbox: std::sync::Arc<bottleship::mail::Mailbox>,
    /// Set once Bottleship is online: every request then arrives the way Caddy
    /// passes it on.
    proxy_key: Mutex<Option<String>>,
    _folder: TempDir,
}

enum Part<'a> {
    Text(&'a str, &'a str),
    File(&'a str, &'a str, &'a [u8]),
}

fn multipart(parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match part {
            Part::Text(name, value) => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                    .as_bytes(),
            ),
            Part::File(name, file_name, data) => {
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(data);
                body.extend_from_slice(b"\r\n");
            }
        }
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// A plain (unpacked) zip, written here so the test doesn't trust Bottleship's
/// own reader to check Bottleship's own reader.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let header = |signature: u32, is_central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&signature.to_le_bytes());
            if is_central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&[0; 2]);
            h.extend_from_slice(&[0; 2]);
            h.extend_from_slice(&[0; 4]);
            h.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&[0; 2]);
            if is_central {
                h.extend_from_slice(&[0; 10]);
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name.as_bytes());
            h
        };
        out.extend(header(0x0403_4b50, false));
        out.extend_from_slice(data);
        central.extend(header(0x0201_4b50, true));
    }
    let directory = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&directory.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

fn now() -> i64 {
    bottleship::web::now()
}

fn encoded(text: &str) -> String {
    text.replace(' ', "+")
}

impl Server {
    async fn new() -> Self {
        Self::with_fetch(std::sync::Arc::new(|_: &str| None)).await
    }

    /// A server whose icon downloads come from `fetch` (no network).
    async fn with_fetch(fetch: std::sync::Arc<bottleship::icons::FakeFetch>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(folder.path().to_path_buf());
        let db = bottleship::db::open(&config).await.unwrap();
        // These tests use the optional features; they start switched on (#301).
        db.call(|db| bottleship::features::Features::ALL.write(db))
            .await
            .unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let caddy = bottleship::caddy::Caddy::new(db.clone(), Default::default());
        let mailbox = std::sync::Arc::new(bottleship::mail::Mailbox::default());
        let mail = bottleship::mail::Mail::new(db.clone(), auth.mail_sealer(), mailbox.clone());
        let app = router(AppState {
            traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
            backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
            mail: mail.clone(),
            jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
            plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
            oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
            visits: bottleship::visits::Visits::new(),
            updates: bottleship::updates::Updates::new(db.clone()),
            icons: bottleship::icons::Icons::for_tests(db.clone(), fetch),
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
            auth,
            db,
            caddy,
            mail,
            mailbox,
            proxy_key: Mutex::new(None),
            _folder: folder,
        }
    }

    /// Puts Bottleship online at example.com (the settings written straight to the
    /// database, as going online through the Caddy page does), so later
    /// requests arrive through Caddy.
    async fn go_online(&self) {
        let key = self.caddy.proxy_key().await.unwrap().unwrap();
        self.db
            .call(|db| {
                for (name, value) in [
                    ("exposure", "online"),
                    ("caddy_domain", ONLINE),
                    ("bottleship_address", ONLINE),
                ] {
                    db.execute(
                        "INSERT INTO settings (key, value) VALUES (?1, ?2)
                         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                        (name, value),
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();
        *self.proxy_key.lock().unwrap() = Some(key);
    }

    async fn send(
        &self,
        browser: &mut Browser,
        method: Method,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Answer {
        let key = self.proxy_key.lock().unwrap().clone();
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        let mut peer: SocketAddr = ADDRESS.parse().unwrap();
        if let Some(key) = &key {
            request = request
                .header("x-bottleship-proxy-key", key.as_str())
                .header("x-bottleship-client-ip", "203.0.113.9")
                .header("x-bottleship-scheme", "https");
            peer = "127.0.0.1:40000".parse().unwrap();
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(cookie) = browser.cookies.get(host) {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(body)).unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        for set in headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            let pair = set.split(';').next().unwrap().to_string();
            let name = pair.split('=').next().unwrap().to_string();
            let kept = browser.cookies.remove(host).unwrap_or_default();
            let mut pairs: Vec<String> = kept
                .split("; ")
                .filter(|kept| !kept.is_empty() && kept.split('=').next() != Some(name.as_str()))
                .map(str::to_string)
                .collect();
            if !set.contains("Max-Age=0") {
                pairs.push(pair);
            }
            if !pairs.is_empty() {
                browser.cookies.insert(host.to_string(), pairs.join("; "));
            }
        }
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
            bytes: bytes.to_vec(),
        }
    }

    fn home_or_online(&self) -> &'static str {
        if self.proxy_key.lock().unwrap().is_some() {
            ONLINE
        } else {
            BOTTLESHIP
        }
    }

    async fn get(&self, browser: &mut Browser, path: &str) -> Answer {
        let host = self.home_or_online();
        self.get_at(browser, host, path).await
    }

    async fn get_at(&self, browser: &mut Browser, host: &str, path: &str) -> Answer {
        self.send(browser, Method::GET, host, path, &[], Vec::new())
            .await
    }

    async fn post(&self, browser: &mut Browser, path: &str, form: &str) -> Answer {
        let host = self.home_or_online();
        self.send(
            browser,
            Method::POST,
            host,
            path,
            &[("sec-fetch-site", "same-origin")],
            form.as_bytes().to_vec(),
        )
        .await
    }

    async fn upload(&self, browser: &mut Browser, path: &str, parts: &[Part<'_>]) -> Answer {
        let kind = format!("multipart/form-data; boundary={BOUNDARY}");
        let host = self.home_or_online();
        self.send(
            browser,
            Method::POST,
            host,
            path,
            &[
                ("sec-fetch-site", "same-origin"),
                ("content-type", kind.as_str()),
            ],
            multipart(parts),
        )
        .await
    }

    async fn signed_in(&self, username: &str, password: &str) -> Browser {
        let mut browser = Browser::default();
        let answer = self
            .post(
                &mut browser,
                "/login",
                &format!("username={username}&password={}", encoded(password)),
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
        browser
    }

    /// A member with their own password, signed in.
    async fn member(&self, admin: &mut Browser, name: &str) -> Browser {
        let made = self
            .post(
                admin,
                "/admin/users/new",
                &format!(
                    "username={name}&password=a+starting+password&password_again=a+starting+password&role=member"
                ),
            )
            .await;
        assert_eq!(made.location(), "/admin/users?notice=created");
        let mut browser = self.signed_in(name, "a starting password").await;
        let chosen = self
            .post(
                &mut browser,
                "/account/password",
                &format!(
                    "current_password=a+starting+password&new_password={0}&new_password_again={0}",
                    encoded(ROBIN_PASSWORD)
                ),
            )
            .await;
        assert_eq!(chosen.location(), "/account?notice=password_changed");
        browser
    }
}
const MACHINE: &str = "machine-0001";

/// A paired machine with three containers and an inventory holding mounts,
/// quadlet files, a network and a newer image, plus a watchdog finding.
async fn seed(server: &Server) {
    use bottleship::machines::inventory::{self, Inventory};
    use ghostship_proto::inventory::{
        ContainerDetail, ContainerNetwork, ImageDetail, Mount, NetworkDetail, QuadletFile,
        VerifiedUnit,
    };
    let at = now();
    server
        .db
        .call(move |db| {
            let containers = serde_json::json!([
                {"name": "sonarr", "image": "lscr.io/linuxserver/sonarr:4", "state": "running",
                 "status": "Up", "health": "healthy", "ports": ["0.0.0.0:7777->8989/tcp"]},
                {"name": "pihole", "image": "pihole/pihole:latest", "state": "running",
                 "status": "Up", "health": null, "ports": ["0.0.0.0:8053->80/tcp"]},
                {"name": "jellyfin", "image": "jellyfin/jellyfin:10.11", "state": "exited",
                 "status": "Exited", "health": null, "ports": []}
            ]);
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at, paired_at, last_seen, ghostship_key, containers)
                 VALUES (?1, 'Basement box', 'media', '1.0', 'Debian', 'x86_64', 'stats,containers,suricata', ?2, ?2, ?2, ?3, ?4)",
                (MACHINE, at, [7u8; 32].as_slice(), containers.to_string()),
            )?;
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at, paired_at, last_seen, ghostship_key)
                 VALUES ('machine-0002', 'Attic box', 'attic', '1.0', 'Debian', 'x86_64', 'stats', ?1, ?1, ?1, ?2)",
                (at, [8u8; 32].as_slice()),
            )?;
            for (kind, subject, detail) in [
                ("container", "jellyfin", "Container jellyfin stopped"),
                ("container", "watchdog: sonarr", "secret-watchdog-finding"),
            ] {
                db.execute(
                    "INSERT INTO machine_conditions (machine_id, kind, subject, level, detail, first_seen, last_seen)
                     VALUES (?1, ?2, ?3, 'warning', ?4, ?5, ?5)",
                    (MACHINE, kind, subject, detail, at),
                )?;
            }
            let kept = Inventory {
                at,
                containers: vec![
                    ContainerDetail {
                        name: "sonarr".into(),
                        project: Some("arr".into()),
                        image_id: "sha256:aaa".into(),
                        networks: vec![ContainerNetwork {
                            name: "secret-net".into(),
                            ipv4: Some("192.168.144.5".into()),
                            ipv6: None,
                        }],
                        mounts: vec![Mount {
                            kind: "bind".into(),
                            source: "/srv/secret-host-folder".into(),
                            target: "/data".into(),
                            ..Mount::default()
                        }],
                        ..ContainerDetail::default()
                    },
                    ContainerDetail {
                        name: "jellyfin".into(),
                        unit_verified: Some(VerifiedUnit {
                            unit: "jellyfin.service".into(),
                            source_path: "/etc/containers/systemd/secret-quadlet.container".into(),
                        }),
                        ..ContainerDetail::default()
                    },
                ],
                images: vec![ImageDetail {
                    id: "sha256:aaa".into(),
                    tags: vec!["lscr.io/linuxserver/sonarr:4".into()],
                    newer: Some(true),
                    ..ImageDetail::default()
                }],
                networks: vec![NetworkDetail {
                    name: "secret-net".into(),
                    driver: "bridge".into(),
                    subnets: vec!["192.168.144.0/16".into()],
                    internal: false,
                }],
                quadlets: vec![QuadletFile {
                    name: "secret-quadlet.container".into(),
                    kind: "container".into(),
                    ..QuadletFile::default()
                }],
                truncated: false,
            };
            db.execute(
                "INSERT INTO apps (name, address, upstream, visibility, created_at) VALUES ('Sonarr', 'sonarr.example.com', 'sonarr:8989', 'signed_in', 1)",
                [],
            )?;
            inventory::store(db, MACHINE, &[7u8; 32], kept)?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_password_only_admin_sees_containers_and_none_of_the_two_step_detail() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    // The list: hosts, container names and their state words, nothing from the two-step map.
    let list = server.get(&mut admin, "/containers").await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    for shown in [
        "Basement box",
        "Attic box",
        "sonarr",
        "jellyfin",
        "Running, healthy",
        "Stopped",
    ] {
        assert!(list.body.contains(shown), "{shown}: {}", list.body);
    }
    // The Map part: image, group, the way in, warnings and the newer-image word.
    let map = server.get(&mut admin, "/containers?part=map").await;
    assert_eq!(map.status, StatusCode::OK, "{}", map.body);
    let body = &map.body;
    for shown in [
        "Basement box",
        "Attic box",
        "sonarr",
        "jellyfin",
        "sonarr:4",
        "Running, healthy",
        "Stopped",
        ">arr<",
        "Container jellyfin stopped",
        "sonarr.example.com → Caddy → through the gate → sonarr:8989",
        "/admin/containers\"",
        "No containers reported.",
    ] {
        assert!(body.contains(shown), "{shown}: {body}");
    }
    // The newer image is said for sonarr.
    assert!(body.contains("<strong>Yes</strong>"), "{body}");
    for hidden in [
        "secret-host-folder",
        "secret-quadlet",
        "secret-net",
        "10.77.0",
        "7777",
        "secret-watchdog-finding",
        "Folders and volumes",
        "Quadlet file",
        "Subnets",
        "href=\"http://media:",
    ] {
        assert!(!body.contains(hidden), "{hidden}: {body}");
        // The list has a published-ports column; the Map never says them.
        if hidden != "7777" {
            assert!(!list.body.contains(hidden), "{hidden}: {}", list.body);
        }
    }
    // Ghostship's version is for a two-step session only.
    let overview = server.get(&mut admin, "/containers?part=overview").await;
    assert!(overview.body.contains("Basement box"), "{}", overview.body);
    assert!(!overview.body.contains("<dd>1.0</dd>"), "{}", overview.body);
    // Without a machine, how to pair one (stage 3).
    let empty = Server::new().await;
    let mut sam = empty.signed_in("Sam", PASSWORD).await;
    let none = empty.get(&mut sam, "/containers").await;
    assert!(none.body.contains("No host is paired yet"), "{}", none.body);
}

#[tokio::test]
async fn only_a_container_with_a_newer_image_is_marked() {
    let server = Server::new().await;
    seed(&server).await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE machines SET allowed = 'stats,containers,update' WHERE id = ?1",
                [MACHINE],
            )?;
            for (name, state) in [("sonarr", "newer"), ("pihole", "current")] {
                db.execute(
                    "INSERT INTO container_updates
                     (machine_id, container, image, state, source, can_update, why_not, quadlet, volumes, checked_at,
                      version_here, version_new)
                     VALUES (?1, ?2, 'x', ?3, 'registry', 1, NULL, 0, '[\"tv\"]', ?4, '3.0', '4.0')",
                    (MACHINE, name, state, now()),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server.get(&mut admin, "/containers?part=containers").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert_eq!(
        page.body.matches("class=\"ct-newer\"").count(),
        1,
        "{}",
        page.body
    );
    for shown in [
        "Image update available",
        "#circle-arrow-up",
        // The row's arrow keeps the way back to this list.
        "/containers/changes?list=",
        "#c-machine-0001-sonarr",
        "Needs update",
    ] {
        assert!(page.body.contains(shown), "{shown}: {}", page.body);
    }
    // The host isn't connected, so there is nothing for "Update all" to do.
    assert!(!page.body.contains("Update all"), "{}", page.body);
    // "Needs update" lists only what needs it.
    let only = server
        .get(&mut admin, "/containers?part=containers&show=updates")
        .await;
    assert!(only.body.contains("machine-0001/sonarr"), "{}", only.body);
    assert!(!only.body.contains("machine-0001/pihole"), "{}", only.body);

    // What is changing asks for the second step, like the update itself.
    let locked = server.get(&mut admin, "/containers/changes").await;
    assert!(
        !locked.body.contains("machine-0001/sonarr"),
        "{}",
        locked.body
    );
    server
        .db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 1", []))
        .await
        .unwrap();
    let changes = server.get(&mut admin, "/containers/changes").await;
    assert_eq!(changes.status, StatusCode::OK, "{}", changes.body);
    for shown in [
        "What is changing",
        "1 container has a newer image; none can be updated here.",
        "(can't be updated here: Not connected)",
        "3.0 → 4.0",
        "This image publishes no release notes.",
        "keeps data in volume tv",
    ] {
        assert!(changes.body.contains(shown), "{shown}: {}", changes.body);
    }
    // No tick and no button for a host that can be sent nothing.
    for hidden in ["value=\"machine-0001/sonarr\"", "data-change-go"] {
        assert!(!changes.body.contains(hidden), "{hidden}: {}", changes.body);
    }
    assert!(
        !changes.body.contains("machine-0001/pihole"),
        "{}",
        changes.body
    );
}

#[tokio::test]
async fn a_host_that_could_not_read_its_containers_says_why_without_its_details() {
    let server = Server::new().await;
    seed(&server).await;
    server
        .db
        .call(|db| {
            let at = now();
            let why = format!(
                "{} (permission denied for /run/secret.sock)",
                ghostship_proto::trouble::REFUSED
            );
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at, paired_at, last_seen, ghostship_key, containers_problem)
                 VALUES ('machine-0003', 'Cellar box', 'cellar', '1.0', 'Debian', 'x86_64', 'stats,containers', ?1, ?1, ?1, ?2, ?3)",
                (at, [9u8; 32].as_slice(), why),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for address in [
        "/containers",
        "/containers?part=map",
        "/machines",
        "/machines/one?id=machine-0003&tab=overview",
    ] {
        let page = server.get(&mut admin, address).await;
        assert_eq!(page.status, StatusCode::OK, "{address}: {}", page.body);
        let body = &page.body;
        // The one fixed sentence for this reason, the host's name and the way to its own page.
        assert!(body.contains("needs access to it."), "{address}: {body}");
        assert!(body.contains("Cellar box"), "{address}: {body}");
        assert!(
            body.contains("Details on the host page"),
            "{address}: {body}"
        );
        assert!(
            body.contains("/admin/machine?id=machine-0003"),
            "{address}: {body}"
        );
        // What the engine said and where stays on the host page.
        assert!(!body.contains("secret.sock"), "{address}: {body}");
        assert!(!body.contains("permission denied"), "{address}: {body}");
        // Nothing was ever read here, so there is no old list to mark.
        assert!(!body.contains("may be out of date"), "{address}: {body}");
    }
    // A list from before the trouble is marked as old beside the reason.
    let set = |sql: &'static str| server.db.call(move |db| db.execute(sql, []));
    set("UPDATE machines SET containers_at = 100 WHERE id = 'machine-0003'")
        .await
        .unwrap();
    let old = server.get(&mut admin, "/containers").await;
    assert!(old.body.contains("may be out of date"), "{}", old.body);
    // Switched off on the host: its tab says so and how to turn it on.
    set("UPDATE machines SET allowed = 'stats' WHERE id = 'machine-0003'")
        .await
        .unwrap();
    let tab = server
        .get(&mut admin, "/machines/one?id=machine-0003&tab=containers")
        .await;
    assert!(
        tab.body
            .contains("add &quot;containers&quot; to GHOSTSHIP_ALLOW"),
        "{}",
        tab.body
    );
}

#[tokio::test]
async fn members_and_visitors_are_refused_and_never_offered_the_new_items() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;

    let refused = server.get(&mut robin, "/containers").await;
    let admin_page = server.get(&mut robin, "/admin/security").await;
    assert_ne!(refused.status, StatusCode::OK);
    assert_eq!(refused.status, admin_page.status);
    assert!(!refused.body.contains("Basement box"));
    let mut visitor = Browser::default();
    assert_eq!(
        server.get(&mut visitor, "/containers").await.status,
        StatusCode::UNAUTHORIZED
    );

    let menu = server.get(&mut robin, "/account").await;
    for word in ["containers", "security"] {
        assert!(
            !menu.body.contains(&format!("show:{word}")),
            "{word}: {}",
            menu.body
        );
        let asked = server
            .post(
                &mut robin,
                "/account/menu",
                &format!("change=show%3A{word}"),
            )
            .await;
        assert_eq!(asked.status, StatusCode::BAD_REQUEST, "{word}");
    }
}

#[tokio::test]
async fn an_admin_has_containers_in_the_menu_and_is_offered_security() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    let menu = server.get(&mut admin, "/admin/menu").await;
    assert!(
        menu.body.contains("value=\"show:security\""),
        "{}",
        menu.body
    );
    // Containers is its own menu item again (2026-12-18): shown from the
    // start, so the menu settings offer to hide it, not to show it.
    assert!(
        menu.body.contains("value=\"hide:containers\""),
        "{}",
        menu.body
    );
    assert!(!menu.body.contains("value=\"show:containers\""));
    // Home left the menu in 0.0.4.
    assert!(!menu.body.contains(":home\""));
    let asked = server
        .post(&mut admin, "/account/menu", "change=show%3Ahome")
        .await;
    assert_eq!(asked.status, StatusCode::BAD_REQUEST);

    let home = server.get(&mut admin, "/").await;
    assert!(home.body.contains("href=\"/containers\""), "{}", home.body);

    let added = server
        .post(
            &mut admin,
            "/account/menu",
            "change=show%3Asecurity&back=%2Fadmin%2Fsecurity",
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER, "{}", added.body);
    let page = server.get(&mut admin, "/containers").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains("href=\"/admin/security\""),
        "{}",
        page.body
    );
    // Added, so the menu settings no longer offer it as hidden.
    let menu = server.get(&mut admin, "/admin/menu").await;
    assert!(!menu.body.contains("value=\"show:security\""));
}

#[tokio::test]
async fn security_is_not_offered_while_its_feature_is_off() {
    let server = Server::new().await;
    server
        .db
        .call(|db| bottleship::features::Features::default().write(db))
        .await
        .unwrap();
    // A paired machine allowing containers and Suricata: only the switch
    // keeps Security away.
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let menu = server.get(&mut admin, "/admin/menu").await;
    assert!(!menu.body.contains("show:security"), "{}", menu.body);
    let asked = server
        .post(&mut admin, "/account/menu", "change=show%3Asecurity")
        .await;
    assert_eq!(asked.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_menu_table_takes_the_new_words_and_refuses_made_up_ones() {
    let server = Server::new().await;
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO account_menu (account_id, item, shown, position) VALUES (1, 'containers', 1, 5)",
                [],
            )?;
            db.execute(
                "INSERT INTO account_menu (account_id, item, shown, position) VALUES (1, 'security', 0, 6)",
                [],
            )?;
            let made_up = db.execute(
                "INSERT INTO account_menu (account_id, item, shown, position) VALUES (1, 'everything', 1, 7)",
                [],
            );
            assert!(made_up.is_err());
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn saved_menu_rows_survive_the_rebuild() {
    // Open a database as it was at 0099, save rows, then apply 0100 by
    // opening it again.
    let folder = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    auth.create_first_admin("Sam", PASSWORD, now())
        .await
        .unwrap();
    db.call(|db| {
        db.execute(
            "INSERT INTO account_menu (account_id, item, shown, position) VALUES (1, 'machines', 0, 3), (1, 'home', 1, 1)",
            [],
        )?;
        db.execute("DROP TABLE account_menu", [])?;
        db.execute(
            "CREATE TABLE account_menu (
                account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
                item TEXT NOT NULL CHECK (item IN ('home', 'dashboards', 'status', 'network', 'machines')),
                shown INTEGER NOT NULL CHECK (shown IN (0, 1)),
                position INTEGER NOT NULL CHECK (position >= 0),
                PRIMARY KEY (account_id, item)) STRICT",
            [],
        )?;
        db.execute(
            "INSERT INTO account_menu VALUES (1, 'machines', 0, 3), (1, 'home', 1, 1)",
            [],
        )?;
        db.execute("DELETE FROM schema_migrations WHERE version = 100", [])?;
        Ok(())
    })
    .await
    .unwrap();
    drop(db);
    let db = bottleship::db::open(&config).await.unwrap();
    let rows: Vec<(String, i64, i64)> = db
        .call(|db| {
            let mut statement =
                db.prepare("SELECT item, shown, position FROM account_menu ORDER BY position")?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await
        .unwrap();
    assert_eq!(
        rows,
        [("home".to_string(), 1, 1), ("machines".to_string(), 0, 3)]
    );
    db.call(|db| {
        db.execute("INSERT INTO account_menu VALUES (1, 'security', 1, 9)", [])?;
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn apps_on_machines_are_found_added_by_a_prefilled_form_and_hidden_for_good() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    // The Connected tab says there is something to look at, and where.
    let connected = server.get(&mut admin, "/admin/connections").await;
    assert!(
        connected.body.contains("/admin/connections?tab=found"),
        "{}",
        connected.body
    );
    let page = server.get(&mut admin, "/admin/connections?tab=found").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    for shown in [
        "Sonarr",
        "Basement box",
        "lscr.io/linuxserver/sonarr:4",
        "http://media:7777",
    ] {
        assert!(page.body.contains(shown), "{shown}: {}", page.body);
    }
    // Scan now, and when the machines last sent their list.
    assert!(page.body.contains("Scan now"), "{}", page.body);
    assert!(
        page.body.contains("Last looked:") || page.body.contains("No host has sent"),
        "{}",
        page.body
    );
    // An app that needs no key is added in one click (a form that posts
    // its name, kind and address); one that needs a key opens the form.
    assert!(
        page.body.contains("value=\"http://media:8053\"") && page.body.contains("Add now"),
        "{}",
        page.body
    );
    assert_eq!(page.body.matches(">Add now").count(), 1, "{}", page.body);
    // Stopped containers aren't found.
    assert!(!page.body.contains("jellyfin/jellyfin"), "{}", page.body);
    // Add only fills in the form: kind, address and name.
    assert!(
        page.body
            .contains("/admin/connections?kind=sonarr&amp;address=http%3A%2F%2Fmedia%3A7777&amp;name=Sonarr#connection-form"),
        "{}",
        page.body
    );
    let form = server
        .get(
            &mut admin,
            "/admin/connections?kind=sonarr&address=http%3A%2F%2Fmedia%3A7777&name=Sonarr",
        )
        .await;
    assert!(
        form.body.contains("value=\"http://media:7777\""),
        "{}",
        form.body
    );
    // It says where the app runs and where its key is.
    for shown in ["Found on Basement box.", ">In Sonarr: Settings, General"] {
        assert!(form.body.contains(shown), "{shown}: {}", form.body);
    }
    // Any found app stays chosen, not only those the network page suggests.
    let other = server
        .get(
            &mut admin,
            "/admin/connections?kind=pihole&address=http%3A%2F%2Fmedia%3A8053&name=Pi-hole",
        )
        .await;
    assert!(
        other.body.contains("<option value=\"pihole\" selected>"),
        "{}",
        other.body
    );
    // A made-up address (no http) is not copied into the form.
    let odd = server
        .get(
            &mut admin,
            "/admin/connections?address=javascript%3Aalert(1)",
        )
        .await;
    assert!(!odd.body.contains("javascript:alert"), "{}", odd.body);
    // Nothing is chosen, so no app's key is spoken of yet; the page's script
    // has the words for when one is.
    assert!(!odd.body.contains(">In Sonarr:"), "{}", odd.body);
    assert!(odd.body.contains("Client secret"), "{}", odd.body);

    // Hide it: gone from the list, counted, and kept after another look.
    let hide = server
        .post(
            &mut admin,
            "/admin/connections/hide",
            "machine=machine-0001&kind=sonarr&host_port=media%3A7777",
        )
        .await;
    assert!(hide.status.is_redirection(), "{}", hide.body);
    let after = server.get(&mut admin, "/admin/connections?tab=found").await;
    assert!(after.body.contains("1 hidden"), "{}", after.body);
    assert!(!after.body.contains("http://media:7777"), "{}", after.body);
    // And back.
    server
        .post(
            &mut admin,
            "/admin/connections/unhide",
            "machine=machine-0001&kind=sonarr&host_port=media%3A7777",
        )
        .await;
    let back = server.get(&mut admin, "/admin/connections?tab=found").await;
    assert!(back.body.contains("http://media:7777"), "{}", back.body);
    // A machine that doesn't exist hides nothing (and breaks nothing).
    let none = server
        .post(
            &mut admin,
            "/admin/connections/hide",
            "machine=nope&kind=sonarr&host_port=x%3A1",
        )
        .await;
    assert!(none.status.is_redirection());

    // Members never see any of it.
    let mut robin = server.member(&mut admin, "Robin").await;
    let refused = server.get(&mut robin, "/admin/connections?tab=found").await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("http://media:7777"));
}
