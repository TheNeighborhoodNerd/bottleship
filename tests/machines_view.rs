//! The machines view (#323), from a browser's side: `/machines` and
//! `/machines/one`: admins only (a password is enough), health only.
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

/// A paired machine with a reading, a disk, and one warning of every kind
/// (some of which nobody may see here), as Ghostship would have stored them.
async fn seed(server: &Server) {
    let at = now();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at, paired_at, last_seen, ghostship_key)
                 VALUES (?1, 'Basement box', 'secret-hostname', '9.9.9-secret', 'Debian', 'x86_64', 'containers,units,logs', ?2, ?2, ?2, randomblob(32))",
                (MACHINE, at),
            )?;
            for offset in [120, 60, 0] {
                db.execute(
                    "INSERT INTO machine_stats (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures, gpus, drives)
                     VALUES (?1, ?2, 12.5, 4000000000, 8000000000, 0.5, 90000,
                             '[{\"name\":\"/mnt/photos-folder\",\"used\":50,\"total\":100}]', '[]', '[]', '[]')",
                    (MACHINE, at - offset),
                )?;
            }
            for (kind, subject, detail) in [
                ("disk", "/mnt/photos-folder", "Disk /mnt/photos-folder is nearly full"),
                ("offline", "machine", "Machine went quiet"),
                ("container", "secret-container", "Container secret-container stopped"),
                ("host", "port:2222", "Host sees secret-host-finding"),
                ("unit", "secret-unit.service", "Service secret-unit.service failed"),
            ] {
                db.execute(
                    "INSERT INTO machine_conditions (machine_id, kind, subject, level, detail, first_seen, last_seen)
                     VALUES (?1, ?2, ?3, 'warning', ?4, ?5, ?5)",
                    (MACHINE, kind, subject, detail, at),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
}

fn assert_health_only(body: &str) {
    for hidden in [
        "secret-container",
        "secret-host-finding",
        "secret-unit",
        "secret-hostname",
        "9.9.9-secret",
        "containers,units",
        "/admin/machines/logs",
        "System services",
    ] {
        assert!(!body.contains(hidden), "{hidden}: {body}");
    }
}

#[tokio::test]
async fn a_password_only_admin_opens_the_view_and_sees_health_only() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    // The cards are the front page (#519): rings, what needs attention, and
    // the containers. What any admin can already read on Settings → Host settings
    // may be shown here; the agent's version, host names and logs stay there.
    let cards = server.get(&mut admin, "/machines?view=cards").await;
    assert_eq!(cards.status, StatusCode::OK, "{}", cards.body);
    assert!(cards.body.contains("Basement box"));
    assert!(cards.body.contains("machine-card"), "{}", cards.body);
    assert!(cards.body.contains("Needs attention"));
    assert!(
        cards
            .body
            .contains("Disk /mnt/photos-folder is nearly full")
    );
    assert!(cards.body.contains("Container secret-container stopped"));
    for private in ["secret-hostname", "9.9.9-secret", "/admin/machines/logs"] {
        assert!(!cards.body.contains(private), "{private}");
    }
    assert!(cards.body.contains("view=list"), "a way to the table");

    let list = server.get(&mut admin, "/machines?view=list").await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert!(list.body.contains("Basement box"));
    assert!(list.body.contains("12 %"), "{}", list.body);
    // The list is the table now: one row, its columns sortable.
    assert!(list.body.contains("<table"), "{}", list.body);
    assert!(list.body.contains("sort=cpu"), "{}", list.body);
    assert!(list.body.contains("href=\"/machines/one?id=machine-0001\""));
    assert_health_only(&list.body);

    // The stand-in page for a second machine: one file, nothing private.
    let page = server
        .get(&mut admin, "/admin/machines/ship-down.html")
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("The ship is down"));
    assert!(!page.body.contains("Basement box"));
    assert!(
        page.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("ship-down.html")
    );

    let one = server
        .get(&mut admin, "/machines/one?id=machine-0001")
        .await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert!(one.body.contains("Basement box"));
    // The tabs are real links (#519), and an unknown tab is the Overview.
    for tab in ["overview", "services", "drives", "traffic"] {
        assert!(
            one.body.contains(&format!(
                "href=\"/machines/one?id=machine-0001&amp;tab={tab}\""
            )),
            "{tab}: {}",
            one.body
        );
        let opened = server
            .get(
                &mut admin,
                &format!("/machines/one?id=machine-0001&tab={tab}"),
            )
            .await;
        assert_eq!(opened.status, StatusCode::OK, "{tab}: {}", opened.body);
    }
    let odd = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=nonsense")
        .await;
    assert_eq!(odd.status, StatusCode::OK);
    assert!(
        one.body.contains("href=\"/admin/machine?id=machine-0001\""),
        "{}",
        one.body
    );
    // The Overview keeps health only; the other tabs show what any admin
    // can already read on Settings → Host settings, but never the host name or
    // the agent's version.
    for private in ["secret-hostname", "9.9.9-secret", "/admin/machines/logs"] {
        assert!(!one.body.contains(private), "{private}");
    }
    let alerts = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=alerts")
        .await;
    assert!(
        alerts
            .body
            .contains("Disk /mnt/photos-folder is nearly full")
    );
    assert!(alerts.body.contains("Machine went quiet"));
    assert!(alerts.body.contains("Container secret-container stopped"));
    assert!(!alerts.body.contains("secret-hostname"));
    // Empty tabs say what is missing and how to turn it on.
    let drives = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=drives")
        .await;
    assert!(drives.body.contains("drives"), "{}", drives.body);
    let services = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=services")
        .await;
    assert!(
        services.body.contains("No system services reported yet"),
        "units are allowed, nothing yet: {}",
        services.body
    );
    let network = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=network")
        .await;
    assert!(
        network.body.contains("GHOSTSHIP_CHECKS"),
        "{}",
        network.body
    );
    let quarter = server
        .get(
            &mut admin,
            "/machines/one?id=machine-0001&tab=usage&range=quarter",
        )
        .await;
    assert_eq!(quarter.status, StatusCode::OK);
    assert!(quarter.body.contains("3 months"), "{}", quarter.body);

    // Usage: numbers now (none, the machine is not connected), the graphs in
    // folding groups, a machine picker, and the script for the shared marker.
    let usage = server.get(&mut admin, "/machines/usage").await;
    assert_eq!(usage.status, StatusCode::OK, "{}", usage.body);
    assert!(usage.body.contains("Host usage"));
    assert!(usage.body.contains("name=\"id\""), "a machine picker");
    assert!(
        usage.body.contains("<details class=\"usage-group\" open>"),
        "{}",
        usage.body
    );
    assert!(usage.body.contains("Processor, memory and heat"));
    assert!(usage.body.contains("machine-graph"), "{}", usage.body);
    assert!(usage.body.contains("/static/machine-usage.js"));
    assert!(
        usage
            .body
            .contains("not connected, so these numbers are old")
    );
    assert!(
        usage.body.contains("Not known"),
        "no live numbers for a quiet machine"
    );
    assert_health_only(&usage.body.replace("Containers", ""));
    let week = server
        .get(&mut admin, "/machines/usage?id=machine-0001&range=week")
        .await;
    assert_eq!(week.status, StatusCode::OK);
    // An unknown machine falls back to the first; nothing breaks.
    let odd = server.get(&mut admin, "/machines/usage?id=nope").await;
    assert_eq!(odd.status, StatusCode::OK);
    let script = server.get(&mut admin, "/static/machine-usage.js").await;
    assert_eq!(script.status, StatusCode::OK);

    // Live numbers (#519): the script is served, every live part has its own
    // name, and nothing needs the script to read the page.
    let live = server.get(&mut admin, "/static/machines.js").await;
    assert_eq!(live.status, StatusCode::OK);
    assert!(live.body.contains("data-live"));
    for path in ["/machines", "/machines/one?id=machine-0001"] {
        let page = server.get(&mut admin, path).await;
        assert!(page.body.contains("/static/machines.js"), "{path}");
        let mut names: Vec<&str> = page
            .body
            .split("data-live=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert!(count > 0, "{path}: no live parts");
        assert_eq!(names.len(), count, "{path}: live part names must be unique");
    }

    // The admin menu leads to the view.
    assert!(list.body.contains("href=\"/machines\""));
}

/// #593: a known fault gets a limit from the Drives tab, which then says so
/// and never shows the drive as simply healthy.
#[tokio::test]
async fn a_drives_own_limit_is_set_and_removed_on_its_page() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed(&server).await;
    two_step(&server).await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE machine_stats SET drives = ?1",
                [r#"[{"device":"/dev/sda","model":"WD Red","passed":true,"power_on_hours":36000,"reallocated":8,
                      "attributes":[{"id":5,"name":"Reallocated_Sector_Ct","value":100,"worst":100,"threshold":10,"raw":8,"raw_text":null,"failed":false}]}]"#],
            )
        })
        .await
        .unwrap();
    let page = "/machines/one?id=machine-0001&tab=drives&drive=%2Fdev%2Fsda";
    let before = server.get(&mut admin, page).await;
    assert!(before.body.contains("Watch this drive"), "{}", before.body);
    let limit = |rest: &str| {
        format!("id=machine-0001&device=%2Fdev%2Fsda&model=WD+Red&attribute=5&name=&{rest}")
    };
    // Refused below the count, and without a reason.
    for (rest, said) in [("most=7&reason=Old", "low-8"), ("most=8&reason=", "reason")] {
        let refused = server
            .post(&mut admin, "/admin/machines/drive-limit", &limit(rest))
            .await;
        assert!(
            refused
                .location()
                .ends_with(&format!("&limit={said}#drive-limits")),
            "{}",
            refused.location()
        );
    }
    let saved = server
        .post(
            &mut admin,
            "/admin/machines/drive-limit",
            &limit("most=8&reason=Same+since+2023"),
        )
        .await;
    assert!(saved.location().contains("&limit=saved"));
    let after = server.get(&mut admin, page).await;
    assert!(!after.body.contains("Watch this drive"));
    for shown in [
        "Healthy, within your limit",
        "Reallocated sectors: 8. Your limit is 8.",
        "Same since 2023",
        "Set by Sam on",
    ] {
        assert!(after.body.contains(shown), "{shown}: {}", after.body);
    }
    let removed = server
        .post(
            &mut admin,
            "/admin/machines/drive-limit",
            &limit("remove=1"),
        )
        .await;
    assert!(removed.location().contains("&limit=removed"));
    let last = server.get(&mut admin, page).await;
    assert!(last.body.contains("Watch this drive"));
}

/// The Drives tab tells apart a host where nothing reads the drives, one
/// whose reader stopped, and one whose drives say nothing, and a SAS drive's
/// counters and facts are on its page.
#[tokio::test]
async fn the_drives_tab_says_when_drives_were_read_and_why_there_are_none() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed(&server).await;
    let set = |drives: &'static str, read: Option<&'static str>| {
        let db = server.db.clone();
        async move {
            db.call(move |db| {
                db.execute(
                    "UPDATE machine_stats SET drives = ?1, drives_read = ?2",
                    (drives, read),
                )
            })
            .await
            .unwrap();
        }
    };
    const DRIVE: &str = r#"[{"device":"/dev/sdc","model":"ST8000NM0075","passed":true,"firmware":"E004",
        "rotation":7200,"form_factor":"3.5 inches","protocol":"SAS","age":172800,
        "attributes":[{"id":0,"name":"grown_defects","raw":3,"failed":false}]}]"#;
    let page = "/machines/one?id=machine-0001&tab=drives";
    let main = |body: &str| body[body.find("<main").unwrap()..].to_string();

    set("[]", None).await;
    let off = main(&server.get(&mut admin, page).await.body);
    assert!(off.contains("No drive health yet."), "{off}");
    set("[]", Some(r#"{"state":"read"}"#)).await;
    let none = main(&server.get(&mut admin, page).await.body);
    assert!(none.contains("no drive there gives any"), "{none}");
    assert!(!none.contains("No drive health yet."), "{none}");
    set("[]", Some(r#"{"state":"missing"}"#)).await;
    let missing = main(&server.get(&mut admin, page).await.body);
    assert!(missing.contains("writes is not there."), "{missing}");
    assert!(!missing.contains("as they were last read"), "{missing}");

    set(DRIVE, Some(r#"{"state":"stale","left_out":3}"#)).await;
    let stale = main(&server.get(&mut admin, page).await.body);
    for shown in [
        "has not written its file for more than 3 hours",
        "as they were last read",
        "3 more drives of this host are not shown",
        "Watch this drive",
        "Grown defects: 3",
        "Last read 2 days ago",
    ] {
        assert!(stale.contains(shown), "{shown}: {stale}");
    }
    set(DRIVE, Some(r#"{"state":"read"}"#)).await;
    let details = format!("{page}&drive=%2Fdev%2Fsdc");
    let read = main(&server.get(&mut admin, &details).await.body);
    assert!(!read.contains("has not written its file"), "{read}");
    assert!(
        read.contains("Firmware E004 · 7200 rpm · 3.5 inches · SAS"),
        "{read}"
    );
}

#[tokio::test]
async fn unknown_machines_are_404_and_members_never_get_the_view() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;

    let unknown = server
        .get(&mut admin, "/machines/one?id=nothing-here")
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let none = server.get(&mut admin, "/machines/one").await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);

    // Members never get it (2026-11-28), whatever the machine.
    for path in [
        "/machines",
        "/machines/one?id=machine-0001",
        "/machines/one?id=nothing-here",
    ] {
        let refused = server.get(&mut robin, path).await;
        assert_ne!(refused.status, StatusCode::OK, "{path}");
        assert!(!refused.body.contains("Basement box"), "{path}");
    }

    // Signed out: sent to sign in.
    let mut visitor = Browser::default();
    let away = server.get(&mut visitor, "/machines").await;
    assert_eq!(away.status, StatusCode::UNAUTHORIZED, "{}", away.body);
    assert!(away.body.contains("Sign in first"));
    let away = server
        .get(&mut visitor, "/machines/one?id=machine-0001")
        .await;
    assert_eq!(away.status, StatusCode::UNAUTHORIZED);
}

/// Stage 3 (2026-12-12): with nothing paired the menus leave Ghostship's
/// pages out, and a bookmark to one says how to pair instead of "not found".
#[tokio::test]
async fn machines_page_says_pair_first_when_none_paired() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let home = server.get(&mut admin, "/").await;
    assert!(!home.body.contains("href=\"/machines\""), "{}", home.body);
    assert!(!home.body.contains("side-waits"));
    let menu = server.get(&mut admin, "/admin/menu").await;
    assert!(!menu.body.contains("show:containers"), "{}", menu.body);
    // The container map asks for a second step.
    server
        .db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 1", []))
        .await
        .unwrap();
    for path in [
        "/machines",
        "/machines/one?id=machine-0001",
        "/machines/usage",
        "/containers",
        "/admin/containers",
    ] {
        let page = server.get(&mut admin, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.body.contains("No host is paired yet"), "{path}");
        assert!(page.body.contains("href=\"/admin/machines#add\""), "{path}");
    }
    // Alert choices for machines are kept, and said to wait.
    let alerts = server.get(&mut admin, "/admin/notifications").await;
    assert_eq!(alerts.status, StatusCode::OK);
    assert!(
        alerts
            .body
            .contains("quiet until a host with Ghostship is paired")
    );
    // A machine added but never paired changes nothing.
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO machines (id, name, made_at, allowed) VALUES ('machine-0009', 'New', 1, 'stats,containers')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let page = server.get(&mut admin, "/machines").await;
    assert!(page.body.contains("No host is paired yet"));
}

#[tokio::test]
async fn members_still_get_not_found() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut member = server.member(&mut admin, "kim").await;
    for path in ["/machines", "/containers", "/machines/usage"] {
        let page = server.get(&mut member, path).await;
        assert_ne!(page.status, StatusCode::OK, "{path}");
        assert!(!page.body.contains("No host is paired yet"), "{path}");
    }
    let home = server.get(&mut member, "/").await;
    assert!(!home.body.contains("Ghostship"), "{}", home.body);
}

#[tokio::test]
async fn pages_open_normally_once_paired() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed(&server).await;
    let home = server.get(&mut admin, "/").await;
    assert!(home.body.contains("href=\"/machines\""));
    // Containers is a menu item again (2026-12-18), shown from the start, so
    // the menu settings do not offer to show it; Settings leads to it too.
    let menu = server.get(&mut admin, "/admin/menu").await;
    assert!(!menu.body.contains("show:containers"));
    // That page asks for a second step.
    server
        .db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 1", []))
        .await
        .unwrap();
    let settings = server.get(&mut admin, "/admin/containers").await;
    assert!(settings.body.contains("href=\"/containers\""));
    for path in [
        "/machines",
        "/containers",
        &format!("/machines/one?id={MACHINE}"),
    ] {
        let page = server.get(&mut admin, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(!page.body.contains("No host is paired yet"), "{path}");
    }
    let alerts = server.get(&mut admin, "/admin/notifications").await;
    assert!(!alerts.body.contains("quiet until a host with Ghostship"));
}

/// Stage 3, review focus 4: an older Ghostship (no feature words) is never
/// asked to update for what it always did; one too old for something it
/// allows says so in one line.
#[tokio::test]
async fn machine_page_shows_the_update_line() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed(&server).await;
    let page = server
        .get(&mut admin, &format!("/admin/machine?id={MACHINE}"))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    // Seeded: containers, units and logs, no feature words.
    assert!(
        page.body
            .contains("Update Ghostship on this host to use system services."),
        "{}",
        page.body
    );
    assert!(!page.body.contains("to use host watch"));
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE machines SET allowed = 'containers,start,logs,update,hostwatch', features = 'units'",
                [],
            )
        })
        .await
        .unwrap();
    let page = server
        .get(&mut admin, &format!("/admin/machine?id={MACHINE}"))
        .await;
    assert!(
        page.body
            .contains("Update Ghostship on this host to use host watch.")
    );
    assert_eq!(
        page.body.matches("Update Ghostship on this host").count(),
        1
    );
    server
        .db
        .call(|db| db.execute("UPDATE machines SET features = 'hostwatch'", []))
        .await
        .unwrap();
    let page = server
        .get(&mut admin, &format!("/admin/machine?id={MACHINE}"))
        .await;
    assert!(!page.body.contains("Update Ghostship on this host"));
}

#[tokio::test]
async fn containers_page_says_pair_first_without_containers_allowed() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed(&server).await;
    server
        .db
        .call(|db| db.execute("UPDATE machines SET allowed = 'stats'", []))
        .await
        .unwrap();
    let page = server.get(&mut admin, "/containers").await;
    assert!(
        page.body.contains("No paired host allows this yet"),
        "{}",
        page.body
    );
    assert!(page.body.contains("href=\"/admin/machines\""));
    let machines = server.get(&mut admin, "/machines").await;
    assert!(!machines.body.contains("No host is paired yet"));
    assert!(!machines.body.contains("href=\"/containers\""));
}

/// Review focus 5: with another machine paired, a removed machine's
/// bookmark is the usual "not found", not the pairing page.
#[tokio::test]
async fn a_removed_machine_bookmark_is_not_found_when_others_are_paired() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed(&server).await;
    let page = server
        .get(&mut admin, "/machines/one?id=machine-gone1")
        .await;
    assert_eq!(page.status, StatusCode::NOT_FOUND);
    assert!(!page.body.contains("No host is paired yet"));
}

#[tokio::test]
async fn containers_and_usage_look_across_all_machines() {
    let server = Server::new().await;
    seed(&server).await;
    let at = now();
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE machines SET containers = ?1 WHERE id = ?2",
                (
                    r#"[{"name":"jellyfin","image":"jellyfin/jellyfin","state":"running","status":"Up 3 days","health":"healthy","ports":[]},{"name":"sonarr","image":"linuxserver/sonarr","state":"running","status":"Up","health":"unhealthy","ports":[]},{"name":"old-backup","image":"x","state":"exited","status":"Exited","health":null,"ports":[]}]"#,
                    MACHINE,
                ),
            )?;
            let hour = at - at.rem_euclid(3600);
            let day = at - at.rem_euclid(86_400);
            for (table, column, time) in [
                ("container_hours", "hour", hour),
                ("container_days", "day", day),
            ] {
                db.execute(
                    &format!(
                        "INSERT INTO {table} (machine_id, name, {column}, cpu_sum, memory_sum, memory_max, receive_sum, send_sum, readings)
                         VALUES (?1, 'jellyfin', ?2, 400, 4000, 1000, 100, 50, 4)"
                    ),
                    (MACHINE, time),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let mut admin = server.signed_in("Sam", PASSWORD).await;

    // The row of three parts is on the front page.
    let cards = server.get(&mut admin, "/machines").await;
    assert!(cards.body.contains("tab=usage"), "{}", cards.body);
    // Every container of every machine, with filters and search that work
    // without a script.
    let all = server.get(&mut admin, "/containers?part=containers").await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.body);
    for word in [
        "jellyfin",
        "sonarr",
        "old-backup",
        "Problems",
        "role=\"search\"",
    ] {
        assert!(all.body.contains(word), "{word}: {}", all.body);
    }
    // One row each, with columns that sort (an old `view=table` link still works).
    let table = server
        .get(&mut admin, "/containers?part=containers&view=table")
        .await;
    assert!(
        table
            .body
            .contains("class=\"container-table ct-list ct-rows\""),
        "{}",
        table.body
    );
    assert!(table.body.contains("aria-sort=\"ascending\""));
    // Rows in the table's body: each name links to its container (row
    // details follow the link in the same cell).
    let first = |page: &str, a: &str, b: &str| {
        let rows = &page[page.find("<tbody>").unwrap()..];
        rows.find(a).unwrap() < rows.find(b).unwrap()
    };
    assert!(first(&table.body, ">jellyfin</a>", ">sonarr</a>"));
    let backwards = server
        .get(
            &mut admin,
            "/containers?part=containers&view=table&sort=name&dir=down",
        )
        .await;
    assert!(first(&backwards.body, ">sonarr</a>", ">jellyfin</a>"));
    let odd = server
        .get(
            &mut admin,
            "/containers?part=containers&view=table&sort=nonsense&dir=sideways",
        )
        .await;
    assert_eq!(odd.status, StatusCode::OK);
    let problems = server
        .get(&mut admin, "/containers?part=containers&show=problems")
        .await;
    assert!(problems.body.contains("sonarr"));
    assert!(!problems.body.contains("old-backup"), "{}", problems.body);
    let found = server
        .get(&mut admin, "/containers?part=containers&q=LINUXSERVER")
        .await;
    assert!(found.body.contains("sonarr") && !found.body.contains("jellyfin"));
    let none = server
        .get(&mut admin, "/containers?part=containers&q=nothing-like-it")
        .await;
    assert!(none.body.contains("No container matches"), "{}", none.body);
    // Usage: the busiest containers, for a day, a week and three months, by
    // processor, memory, network or disk speed.
    let usage = server.get(&mut admin, "/machines?tab=usage").await;
    assert_eq!(usage.status, StatusCode::OK, "{}", usage.body);
    for word in [
        "Busiest containers",
        "jellyfin",
        "100%",
        "Busiest times",
        "Filling up",
    ] {
        assert!(usage.body.contains(word), "{word}: {}", usage.body);
    }
    for query in [
        "range=week",
        "range=quarter&by=memory",
        "by=network",
        "by=disk",
        "range=nonsense&by=nonsense",
        "id=machine-0001",
        "id=nope",
    ] {
        let page = server
            .get(&mut admin, &format!("/machines?tab=usage&{query}"))
            .await;
        assert_eq!(page.status, StatusCode::OK, "{query}: {}", page.body);
    }
    // An unknown part is the Machines tab; members still get nothing.
    let odd = server.get(&mut admin, "/machines?tab=nonsense").await;
    assert!(odd.body.contains("sort=cpu"), "the hosts table");
    let mut visitor = Browser::default();
    let blocked = server
        .get(&mut visitor, "/containers?part=containers")
        .await;
    assert_ne!(blocked.status, StatusCode::OK);
    assert!(!blocked.body.contains("jellyfin"));
}

#[tokio::test]
async fn graphs_can_be_zoomed_to_a_stretch_picked_by_hand() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let to = now() - 60;
    let from = to - 3 * 3600;
    for page in [
        "/machines/one?id=machine-0001&tab=usage",
        "/machines/usage?id=machine-0001",
    ] {
        let plain = server.get(&mut admin, page).await;
        assert_eq!(plain.status, StatusCode::OK, "{page}");
        // The form is there without any script, and dragging is explained.
        for word in [
            "Pick a stretch",
            "type=\"datetime-local\"",
            "Drag across a graph",
        ] {
            assert!(plain.body.contains(word), "{page} {word}: {}", plain.body);
        }
        let zoomed = server
            .get(&mut admin, &format!("{page}&from={from}&to={to}"))
            .await;
        assert_eq!(zoomed.status, StatusCode::OK, "{page}");
        assert!(
            zoomed.body.contains("data-base="),
            "{page}: {}",
            zoomed.body
        );
        // A stretch in date-box form works too, and nonsense falls back to a range.
        let boxes = server
            .get(
                &mut admin,
                &format!("{page}&from=2000-01-01T00:00&to=2000-01-01T01:00"),
            )
            .await;
        assert_eq!(boxes.status, StatusCode::OK);
        let odd = server
            .get(&mut admin, &format!("{page}&from=nonsense&to=1"))
            .await;
        assert_eq!(odd.status, StatusCode::OK);
        assert!(odd.body.contains("Pick a stretch"));
    }
    let script = server.get(&mut admin, "/static/machine-usage.js").await;
    assert!(script.body.contains("MIN_DRAG"), "{}", script.body);
}

#[tokio::test]
async fn the_overview_shows_the_facts_and_large_charts() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let one = server
        .get(&mut admin, "/machines/one?id=machine-0001")
        .await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert!(one.body.contains("class=\"host-strip\""), "{}", one.body);
    assert!(
        one.body.matches("class=\"chart-card\"").count() >= 5,
        "{}",
        one.body
    );
    assert!(one.body.contains("/static/chart.js"), "{}", one.body);
    // The range choice keeps you on the Overview.
    assert!(
        one.body
            .contains("/machines/one?id=machine-0001&amp;tab=overview&amp;range=week"),
        "{}",
        one.body
    );
}

/// Containers C1 task 6: one container's own page.
async fn seed_container(server: &Server, allowed: &str, features: &str) {
    seed(server).await;
    let (allowed, features) = (allowed.to_string(), features.to_string());
    server
        .db
        .call(move |db| {
            db.execute(
                "UPDATE machines SET containers = ?1, allowed = ?2, features = ?3 WHERE id = ?4",
                (
                    r#"[{"name":"jellyfin","image":"jellyfin/jellyfin","state":"running","status":"Up 3 days","health":"healthy","ports":[]}]"#,
                    allowed,
                    features,
                    MACHINE,
                ),
            )
        })
        .await
        .unwrap();
}

async fn two_step(server: &Server) {
    server
        .db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 1", []))
        .await
        .unwrap();
}

#[tokio::test]
async fn container_page_needs_two_step_and_a_known_container() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(
        &server,
        "containers,inspect,logs",
        "inspect,container_stats",
    )
    .await;
    let page = server
        .get(
            &mut admin,
            "/machines/container?id=machine-0001&name=jellyfin",
        )
        .await;
    assert!(
        !page.body.contains("jellyfin on Basement box"),
        "a password alone is not enough"
    );
    two_step(&server).await;
    for missing in [
        "/machines/container?id=machine-0001&name=nobody",
        "/machines/container?id=machine-0001&name=..%2Fetc",
        "/machines/container?id=no-such-machine&name=jellyfin",
    ] {
        let page = server.get(&mut admin, missing).await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "{missing}");
    }
}

#[tokio::test]
async fn the_host_name_and_ghostship_version_show_only_after_two_step() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let url = "/machines/one?id=machine-0001";
    let alone = server.get(&mut admin, url).await;
    for private in ["secret-hostname", "9.9.9-secret"] {
        assert!(!alone.body.contains(private), "{private}: {}", alone.body);
    }
    two_step(&server).await;
    let full = server.get(&mut admin, url).await;
    assert_eq!(full.status, StatusCode::OK, "{}", full.body);
    assert!(
        full.body.contains("Host name: secret-hostname"),
        "{}",
        full.body
    );
    assert!(
        full.body.contains("Ghostship 9.9.9-secret"),
        "{}",
        full.body
    );
}

#[tokio::test]
async fn details_tab_says_update_ghostship_for_an_old_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers,inspect,logs", "").await;
    two_step(&server).await;
    let page = server
        .get(
            &mut admin,
            "/machines/container?id=machine-0001&name=jellyfin",
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body.contains("jellyfin on Basement box"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("Update Ghostship on this host to use container details.")
    );
    // The tabs are links, Details the current one.
    for tab in ["stats", "logs"] {
        assert!(
            page.body.contains(&format!(
                "href=\"/containers/one?id=machine-0001&amp;name=jellyfin&amp;tab={tab}\""
            )),
            "{tab}"
        );
    }
    // Without inspect allowed, it says how to allow it.
    server
        .db
        .call(|db| db.execute("UPDATE machines SET allowed = 'containers'", []))
        .await
        .unwrap();
    let page = server
        .get(
            &mut admin,
            "/machines/container?id=machine-0001&name=jellyfin",
        )
        .await;
    assert!(
        page.body
            .contains("Tick “See settings (secrets hidden)” under What this host allows."),
        "{}",
        page.body
    );
}

/// Opened-settings lines in the activity log for the container "jellyfin".
async fn opened_settings_lines(server: &Server) -> i64 {
    server
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity
                  WHERE event = 'setting_changed' AND after LIKE '% of jellyfin'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn only_inspect_and_environment_write_an_opened_settings_line() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(
        &server,
        "containers,inspect,logs",
        "inspect,raw_inspect,container_stats",
    )
    .await;
    two_step(&server).await;
    let base = "/containers/one?id=machine-0001&name=jellyfin";
    // The page itself, its log, Live use and Labels show no secrets: no line.
    for tab in ["", "&tab=logs", "&tab=stats", "&tab=labels"] {
        let page = server.get(&mut admin, &[base, tab].concat()).await;
        assert_eq!(page.status, StatusCode::OK, "{tab}: {}", page.body);
        assert_eq!(opened_settings_lines(&server).await, 0, "{tab}");
    }
    // Environment and Inspect do; the old full-width page still does too.
    for (tab, lines) in [
        ("&tab=env", 1),
        ("&tab=inspect", 2),
        ("&tab=details&full=1", 3),
    ] {
        let page = server.get(&mut admin, &[base, tab].concat()).await;
        assert_eq!(page.status, StatusCode::OK, "{tab}: {}", page.body);
        assert_eq!(opened_settings_lines(&server).await, lines, "{tab}");
    }
}

#[tokio::test]
async fn the_container_header_is_live_and_asks_fast_while_the_engine_is_moving_it() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(
        &server,
        "containers,inspect,logs",
        "inspect,raw_inspect,container_stats",
    )
    .await;
    two_step(&server).await;
    let base = "/containers/one?id=machine-0001&name=jellyfin";
    for tab in ["", "&tab=logs", "&tab=stats", "&tab=inspect", "&tab=env"] {
        let page = server.get(&mut admin, &[base, tab].concat()).await;
        assert_eq!(page.status, StatusCode::OK, "{tab}");
        // The header is a live part, with the page's one refresh row; running: not fast.
        assert!(page.body.contains(r#"data-live="container-head""#), "{tab}");
        assert!(page.body.contains("data-live-controls"), "{tab}");
        assert!(!page.body.contains("data-live-fast"), "{tab}");
    }
    // Every tab but Live use refreshes through its own light address.
    let inspect = server
        .get(&mut admin, &[base, "&tab=inspect"].concat())
        .await;
    assert!(
        inspect.body.contains("tab=inspect&amp;figures=1"),
        "{}",
        inspect.body
    );
    // That light address writes no opened-settings line, even for Inspect or Environment.
    let before = opened_settings_lines(&server).await;
    for tab in ["&tab=inspect&figures=1", "&tab=env&figures=1"] {
        let page = server.get(&mut admin, &[base, tab].concat()).await;
        assert_eq!(page.status, StatusCode::OK, "{tab}");
        assert!(page.body.contains(r#"data-live="container-head""#), "{tab}");
    }
    assert_eq!(opened_settings_lines(&server).await, before);
    // The engine still stopping it: the header asks every two seconds until that changes.
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE machines SET containers = ?1 WHERE id = ?2",
                (
                    r#"[{"name":"jellyfin","image":"jellyfin/jellyfin","state":"stopping","status":"Stopping","health":null,"ports":[]}]"#,
                    MACHINE,
                ),
            )
        })
        .await
        .unwrap();
    let moving = server.get(&mut admin, base).await;
    assert!(moving.body.contains("data-live-fast"), "{}", moving.body);
}

#[tokio::test]
async fn stats_tab_has_a_live_part_and_says_update_for_an_old_one() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers", "").await;
    two_step(&server).await;
    let page = server
        .get(
            &mut admin,
            "/machines/container?id=machine-0001&name=jellyfin&tab=stats",
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body.contains("data-live=\"container-stats\""),
        "{}",
        page.body
    );
    assert!(page.body.contains("data-live-controls"));
    assert!(
        page.body
            .contains("Update Ghostship on this host to use live container stats.")
    );
    // The range links keep this container and tab.
    assert!(
        page.body.contains("name=jellyfin&amp;tab=stats&amp;range="),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn a_hosts_containers_tab_forwards_to_the_containers_section() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers,logs", "").await;
    let tab = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=containers")
        .await;
    assert_eq!(tab.status, StatusCode::OK, "{}", tab.body);
    assert!(tab.body.contains("jellyfin"), "{}", tab.body);
    // The old engine tabs go to the same part, for this host.
    for part in ["images", "volumes", "networks", "events", "engine", "logs"] {
        let tab = server
            .get(
                &mut admin,
                &format!("/machines/one?id=machine-0001&tab={part}"),
            )
            .await;
        assert_eq!(tab.status, StatusCode::SEE_OTHER, "{part}: {}", tab.body);
        assert_eq!(
            tab.location(),
            format!("/containers?part={part}&host=machine-0001")
        );
    }
    let console = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=console")
        .await;
    assert_eq!(console.location(), "/containers?host=machine-0001");
}

#[tokio::test]
async fn grafana_template_needs_the_grafana_app_and_its_address() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers", "").await;
    two_step(&server).await;
    let page = server.get(&mut admin, "/admin/containers").await;
    assert!(
        page.body
            .contains("Grafana dashboard address for one container"),
        "{}",
        page.body
    );
    let form = "template=https%3A%2F%2Fgrafana.example.com%2Fd%2Fx%3Fc%3D%7Bcontainer%7D";
    let sent = server
        .post(&mut admin, "/admin/containers/grafana", form)
        .await;
    assert!(
        sent.location().contains("grafana=no_app"),
        "{}",
        sent.location()
    );
    server
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO apps (name, address, upstream, visibility, created_at) VALUES ('Grafana', 'grafana.example.com', 'grafana:3000', 'signed_in', 1)",
                [],
            )
        })
        .await
        .unwrap();
    let elsewhere = "template=https%3A%2F%2Fevil.example%2Fd%2Fx";
    let sent = server
        .post(&mut admin, "/admin/containers/grafana", elsewhere)
        .await;
    assert!(
        sent.location().contains("grafana=wrong"),
        "{}",
        sent.location()
    );
    let page = server.get(&mut admin, sent.location()).await;
    assert!(
        page.body.contains("must start with your Grafana app"),
        "{}",
        page.body
    );
    // Empty removes it.
    let sent = server
        .post(&mut admin, "/admin/containers/grafana", "template=")
        .await;
    assert!(
        sent.location().contains("grafana=removed"),
        "{}",
        sent.location()
    );
}

#[tokio::test]
async fn old_logs_address_redirects_to_the_tab() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers,logs", "").await;
    two_step(&server).await;
    let old = server
        .get(
            &mut admin,
            "/admin/machines/logs?id=machine-0001&container=jellyfin",
        )
        .await;
    assert_eq!(old.status, StatusCode::SEE_OTHER, "{}", old.body);
    assert_eq!(
        old.location(),
        "/containers/one?id=machine-0001&name=jellyfin&tab=logs"
    );
}

#[tokio::test]
async fn old_ghostship_search_shows_the_update_line() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers,logs", "").await;
    two_step(&server).await;
    let page = server
        .get(
            &mut admin,
            "/machines/container?id=machine-0001&name=jellyfin&tab=logs&search=disk&window=1h",
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body
            .contains("Update Ghostship on this host to use log search and download."),
        "{}",
        page.body
    );
    // The toolbar keeps the choices, and the download carries them.
    assert!(page.body.contains("value=\"disk\""), "{}", page.body);
    assert!(
        page.body.contains("/machines/container/logs.txt?id=machine-0001&amp;name=jellyfin&amp;search=disk&amp;window=1h&amp;lines=200"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn download_refused_from_another_site_or_without_logs() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers", "").await;
    two_step(&server).await;
    let host = server.home_or_online();
    let crossed = server
        .send(
            &mut admin,
            Method::GET,
            host,
            "/machines/container/logs.txt?id=machine-0001&name=jellyfin",
            &[("sec-fetch-site", "cross-site")],
            Vec::new(),
        )
        .await;
    assert_eq!(crossed.status, StatusCode::FORBIDDEN);
    let off = server
        .get(
            &mut admin,
            "/machines/container/logs.txt?id=machine-0001&name=jellyfin",
        )
        .await;
    assert_eq!(
        off.status,
        StatusCode::FORBIDDEN,
        "logs not allowed: {}",
        off.body
    );
}

#[tokio::test]
async fn storage_page_asks_for_an_update_on_an_old_ghostship() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers", "").await;
    two_step(&server).await;
    let page = server
        .get(&mut admin, "/machines/storage?id=machine-0001&part=volumes")
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body.contains(
            "Update Ghostship on this host to use the images, volumes and networks lists."
        ),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn remove_unused_volumes_needs_the_machine_name() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers,prune,prune_volumes", "storage,prune").await;
    two_step(&server).await;
    let sent = server
        .post(
            &mut admin,
            "/admin/machines/prune",
            "id=machine-0001&what=volumes&confirm=not-the-name",
        )
        .await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    let back = sent.location().to_string();
    assert!(
        back.starts_with("/containers/storage?id=machine-0001&part=volumes&in=section&answer="),
        "{back}"
    );
    let page = server.get(&mut admin, &back).await;
    assert!(
        page.body
            .contains("That isn&#39;t this host&#39;s name. Nothing was removed.")
            || page
                .body
                .contains("That isn't this host's name. Nothing was removed."),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn removing_ticked_volumes_lists_them_and_needs_the_machine_name() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers,prune,prune_volumes", "storage,prune").await;
    two_step(&server).await;
    // The table's ticks: nothing goes yet, the page says what would.
    let asked = server
        .post(
            &mut admin,
            "/admin/machines/prune",
            "id=machine-0001&what=volume&name=media-data&name=cache-data",
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    for shown in [
        "<code class=\"wrap-anywhere\">media-data</code>",
        "<code class=\"wrap-anywhere\">cache-data</code>",
        "name=\"confirm\"",
    ] {
        assert!(asked.body.contains(shown), "{shown}: {}", asked.body);
    }
    // A wrong name removes nothing.
    let sent = server
        .post(
            &mut admin,
            "/admin/machines/prune",
            "id=machine-0001&what=volume&name=media-data&confirm=not-the-name",
        )
        .await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    let page = server.get(&mut admin, sent.location()).await;
    assert!(page.body.contains("Nothing was removed."), "{}", page.body);
}

// ------------------------------------------------------------ C3 stacks

const STACK: &str =
    "/admin/stack?machine=machine-0001&kind=quadlet&role=stacks&folder=0&name=media";

/// A machine with its stacks stored: an own stack, and a protected one.
async fn seed_stacks(server: &Server, allowed: &str, features: &str) {
    seed_container(server, allowed, features).await;
    let summary = |name: &str, protected: bool, role: &str| {
        serde_json::json!({
            "place": { "kind": "quadlet", "role": role, "folder": 0, "name": name },
            "writable": role == "stacks",
            "protected": protected,
            "previous": false,
            "files": [{ "name": "web.container", "kind": "container", "hmac": "ab", "bytes": 10 }],
            "units": [{ "name": "web.service", "file": "web.container", "active": "active", "sub": "running" }],
            "containers": ["systemd-web"],
            "warnings": []
        })
    };
    let report = serde_json::json!([
        summary("media", false, "stacks"),
        summary("guarded", true, "stacks"),
        summary("handmade", false, "quadlets"),
    ])
    .to_string();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO machine_stacks (machine_id, at, engine, selinux, report, truncated)
                 VALUES (?1, 1, 'podman', 0, ?2, 0)",
                (MACHINE, report),
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_stack_page_needs_two_step() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let page = server.get(&mut admin, STACK).await;
    assert!(
        !page.body.contains("media on Basement box"),
        "a password alone is not enough"
    );
    let refused = server.get(&mut robin, STACK).await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("Basement box"));
    two_step(&server).await;
    let page = server.get(&mut admin, STACK).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("media on Basement box"), "{}", page.body);
    for wrong in [
        "/admin/stack?machine=machine-0001&kind=quadlet&role=stacks&folder=0&name=..%2Fetc",
        "/admin/stack?machine=machine-0001&kind=helm&role=stacks&folder=0&name=media",
        "/admin/stack?machine=nobody&kind=quadlet&role=stacks&folder=0&name=media",
    ] {
        assert_eq!(
            server.get(&mut admin, wrong).await.status,
            StatusCode::NOT_FOUND,
            "{wrong}"
        );
    }
}

#[tokio::test]
async fn file_text_shows_only_with_stack_read() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let page = server.get(&mut admin, STACK).await;
    assert!(
        page.body
            .contains("File contents are shown only where the host allows stack_read."),
        "{}",
        page.body
    );
    assert!(page.body.contains("web.container"), "{}", page.body);
    // With stack_write: the buttons, but no Edit without stack_read.
    assert!(page.body.contains("value=\"deploy\""), "{}", page.body);
    assert!(!page.body.contains("/admin/stack/edit?"), "{}", page.body);
}

#[tokio::test]
async fn protected_stack_has_no_buttons_and_view_only_says_how_to_move() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let guarded = server
        .get(
            &mut admin,
            "/admin/stack?machine=machine-0001&kind=quadlet&role=stacks&folder=0&name=guarded",
        )
        .await;
    assert!(guarded.body.contains("Protected:"), "{}", guarded.body);
    assert!(
        !guarded.body.contains("value=\"deploy\""),
        "{}",
        guarded.body
    );
    let handmade = server
        .get(
            &mut admin,
            "/admin/stack?machine=machine-0001&kind=quadlet&role=quadlets&folder=0&name=handmade",
        )
        .await;
    assert!(handmade.body.contains("view only"), "{}", handmade.body);
    assert!(
        !handmade.body.contains("value=\"deploy\""),
        "{}",
        handmade.body
    );
}

#[tokio::test]
async fn an_expired_draft_says_so() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let page = server
        .get(&mut admin, "/admin/stack/review?draft=not-a-draft")
        .await;
    assert!(
        page.body.contains("This draft has expired."),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn the_stacks_tab_lists_what_is_stored() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // Stacks live under Containers now: the old tab sends you there,
    // showing this host only.
    let tab = server
        .get(&mut admin, "/machines/one?id=machine-0001&tab=stacks")
        .await;
    assert_eq!(
        tab.location(),
        "/containers?part=stacks&host=machine-0001",
        "{}",
        tab.body
    );
    let all = server.get(&mut admin, "/containers?part=stacks").await;
    assert!(all.body.contains("name=handmade"), "{}", all.body);
    // The host's page links to them.
    let overview = server
        .get(&mut admin, "/machines/one?id=machine-0001")
        .await;
    assert!(
        overview
            .body
            .contains("/containers?part=stacks&amp;host=machine-0001"),
        "{}",
        overview.body
    );
}

async fn seed_compose(server: &Server, engine: &'static str) {
    seed_compose_in(server, engine, "compose").await;
}

const COMPOSE_FEATURES: &str = "stacks,stack_files,compose_deploy";

async fn seed_compose_in(server: &Server, engine: &'static str, role: &'static str) {
    seed_container(
        server,
        "containers,stack_read,stack_write,stack_powers,stop",
        COMPOSE_FEATURES,
    )
    .await;
    let report = serde_json::json!([{
        "place": { "kind": "compose", "role": role, "folder": 0, "name": "books" },
        "writable": role == "compose_stacks",
        "protected": false,
        "previous": false,
        "files": [{ "name": "compose.yaml", "kind": "compose", "hmac": "ab", "bytes": 10 }],
        "units": [],
        "containers": ["books-web-1"],
        "warnings": []
    }])
    .to_string();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO machine_stacks (machine_id, at, engine, selinux, report, truncated)
                 VALUES (?1, 1, ?2, 0, ?3, 0)",
                (MACHINE, engine, report),
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn convert_offered_only_on_podman() {
    const BOOKS: &str =
        "/admin/stack?machine=machine-0001&kind=compose&role=compose&folder=0&name=books";
    for (engine, offered) in [("podman", true), ("docker", false)] {
        let server = Server::new().await;
        seed_compose(&server, engine).await;
        let mut admin = server.signed_in("Sam", PASSWORD).await;
        two_step(&server).await;
        let page = server.get(&mut admin, BOOKS).await;
        assert_eq!(
            page.body.contains("Convert to quadlets"),
            offered,
            "{engine}: {}",
            page.body
        );
        assert!(page.body.contains("view only"), "{engine}: {}", page.body);
    }
}

#[tokio::test]
async fn compose_editor_only_on_docker_machines() {
    const BOOKS: &str =
        "/admin/stack?machine=machine-0001&kind=compose&role=compose_stacks&folder=0&name=books";
    for (engine, writable) in [("docker", true), ("podman", false)] {
        let server = Server::new().await;
        seed_compose_in(&server, engine, "compose_stacks").await;
        let mut admin = server.signed_in("Sam", PASSWORD).await;
        two_step(&server).await;
        let page = server.get(&mut admin, BOOKS).await;
        assert_eq!(
            page.body.contains("value=\"deploy\""),
            writable,
            "{engine}: {}",
            page.body
        );
        assert_eq!(
            page.body.contains("/admin/stack/edit?"),
            writable,
            "{engine}: {}",
            page.body
        );
    }
}

#[tokio::test]
async fn containers_settings_link_to_every_stack() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_container(&server, "containers", "").await;
    two_step(&server).await;
    let page = server.get(&mut admin, "/admin/containers").await;
    assert!(
        page.body.contains("href=\"/containers?part=stacks\""),
        "{}",
        page.body
    );
}

// ------------------------------------------------------------ C4 templates

#[tokio::test]
async fn templates_offer_only_machines_that_can() {
    let server = Server::new().await;
    seed_stacks(&server, "containers", "stacks,stack_files").await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let page = server.get(&mut admin, "/admin/templates").await;
    assert!(
        page.body
            .contains("No host lets Bottleship write stacks yet"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("/admin/templates?machine="));
}

#[tokio::test]
async fn templates_list_and_form_for_a_machine() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let picker = server.get(&mut admin, "/admin/templates").await;
    assert!(
        picker
            .body
            .contains("/admin/templates?machine=machine-0001"),
        "{}",
        picker.body
    );
    let list = server
        .get(&mut admin, "/admin/templates?machine=machine-0001&q=jelly")
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert!(list.body.contains("Add Jellyfin"), "{}", list.body);
    assert!(!list.body.contains("Add Sonarr"), "{}", list.body);
    let form = server
        .get(
            &mut admin,
            "/admin/templates/use?machine=machine-0001&template=jellyfin",
        )
        .await;
    assert_eq!(form.status, StatusCode::OK, "{}", form.body);
    // The template's note, and each field's hint tied to its input.
    assert!(form.body.contains("Open the port once"), "{}", form.body);
    assert!(
        form.body.contains("aria-describedby=\"field-media-hint\""),
        "{}",
        form.body
    );
    // stack_powers allowed: any folder, given as its full path (with
    // neither powers nor bind roots it says how to add a root).
    assert!(form.body.contains("as its full path"), "{}", form.body);
    let gone = server
        .get(
            &mut admin,
            "/admin/templates/use?machine=machine-0001&template=made-up",
        )
        .await;
    assert!(
        gone.body.contains("There is no such template."),
        "{}",
        gone.body
    );
}

#[tokio::test]
async fn using_a_template_goes_through_review() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let sent = server
        .post(
            &mut admin,
            "/admin/templates/use",
            "machine=machine-0001&template=vaultwarden&stack=vault&f-port=8222&f-signups=false",
        )
        .await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER, "{}", sent.body);
    let review = sent.location().to_string();
    assert!(review.starts_with("/admin/stack/review?draft="), "{review}");
    let page = server.get(&mut admin, &review).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    // The files are shown first; nothing is written until Write and deploy.
    assert!(page.body.contains("vaultwarden.container"), "{}", page.body);
    assert!(
        page.body.contains("vaultwarden-data.volume"),
        "{}",
        page.body
    );
    assert!(page.body.contains("Write and deploy"), "{}", page.body);
    let all = server.get(&mut admin, "/containers?part=stacks").await;
    assert!(!all.body.contains("name=vault&"), "{}", all.body);
    // A port out of range comes back to the form, named.
    let bad = server
        .post(
            &mut admin,
            "/admin/templates/use",
            "machine=machine-0001&template=vaultwarden&stack=vault&f-port=70000&f-signups=false",
        )
        .await;
    assert_eq!(bad.status, StatusCode::OK, "{}", bad.body);
    assert!(bad.body.contains("name=\"f-port\""), "{}", bad.body);
}

#[tokio::test]
async fn writing_stacks_needs_stack_powers_too() {
    // 0.0.4: writing stacks is root on the machine, so stack_write alone
    // shows no buttons and says what it takes.
    let server = Server::new().await;
    seed_stacks(&server, "containers,stack_write", "stacks,stack_files").await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let page = server.get(&mut admin, STACK).await;
    assert!(!page.body.contains("value=\"deploy\""), "{}", page.body);
    assert!(
        page.body
            .contains("needs both stack_write and stack_powers"),
        "{}",
        page.body
    );
    let templates = server.get(&mut admin, "/admin/templates").await;
    assert!(
        templates
            .body
            .contains("No host lets Bottleship write stacks yet"),
        "{}",
        templates.body
    );
    // With both words: the buttons, and the plain warning.
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let page = server.get(&mut admin, STACK).await;
    assert!(page.body.contains("value=\"deploy\""), "{}", page.body);
    assert!(
        page.body
            .contains("Only turn it on where you&#39;d give them root")
            || page
                .body
                .contains("Only turn it on where you'd give them root"),
        "{}",
        page.body
    );
}

/// HMAC-SHA256 of a webhook's body, as Forgejo signs it.
fn hook_signature(secret: &str, body: &[u8]) -> String {
    use hmac::{KeyInit, Mac};
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[tokio::test]
async fn webhook_needs_its_signature() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_read,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    // The stack's page offers it, then saving shows the secret once. The
    // first version can't be fetched here (nothing answers), which the
    // page says; the source is kept.
    let page = server.get(&mut admin, STACK).await;
    assert!(page.body.contains("Deploy from Git"), "{}", page.body);
    let saved = server
        .post(
            &mut admin,
            "/admin/stack/git",
            "machine=machine-0001&kind=quadlet&role=stacks&folder=0&name=media\
             &git_kind=forgejo&repository=http%3A%2F%2F127.0.0.1%3A9%2Fsam%2Fstacks\
             &branch=main&path=media&read_token=&how=hook",
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert!(saved.body.contains("/hooks/stack/1"), "{}", saved.body);
    let secret = saved
        .body
        .split("<code class=\"key\">")
        .nth(1)
        .and_then(|rest| rest.split('<').next())
        .unwrap()
        .to_string();
    assert!(secret.len() >= 32, "{secret}");
    let body = br#"{"ref":"refs/heads/main"}"#.to_vec();
    let host = server.home_or_online();
    let send = |path: &'static str, headers: Vec<(&'static str, String)>| {
        let body = body.clone();
        let server = &server;
        async move {
            let headers: Vec<(&str, &str)> = headers
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            server
                .send(
                    &mut Browser::default(),
                    Method::POST,
                    host,
                    path,
                    &headers,
                    body,
                )
                .await
        }
    };
    let good = hook_signature(&secret, &body);
    // No such source: refused like a wrong signature.
    let unknown = send(
        "/hooks/stack/999",
        vec![("x-forgejo-signature", good.clone())],
    )
    .await;
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    // No signature, then a wrong one.
    let unsigned = send("/hooks/stack/1", vec![("x-forgejo-event", "push".into())]).await;
    assert_eq!(unsigned.status, StatusCode::UNAUTHORIZED);
    let wrong = send(
        "/hooks/stack/1",
        vec![
            ("x-forgejo-event", "push".into()),
            (
                "x-forgejo-signature",
                hook_signature("not-the-secret", &body),
            ),
        ],
    )
    .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    // The right one: a ping is answered, a push to the branch is checked.
    let ping = send(
        "/hooks/stack/1",
        vec![
            ("x-forgejo-event", "ping".into()),
            ("x-forgejo-signature", good.clone()),
        ],
    )
    .await;
    assert_eq!(ping.status, StatusCode::OK, "{}", ping.body);
    let push = send(
        "/hooks/stack/1",
        vec![
            ("x-forgejo-event", "push".into()),
            ("x-forgejo-signature", good),
        ],
    )
    .await;
    assert_eq!(push.status, StatusCode::ACCEPTED, "{}", push.body);
}

#[tokio::test]
async fn scheduled_jobs_follow_the_machine_words() {
    let server = Server::new().await;
    // The machine allows removing images, not updating.
    seed_container(&server, "containers,prune", "containers,prune").await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let page = server.get(&mut admin, "/admin/containers/jobs").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("name=\"prune\""), "{}", page.body);
    assert!(!page.body.contains("name=\"update\""), "{}", page.body);
    // No update window yet: the page says so, with a link to set one.
    assert!(
        page.body
            .contains("Set an update window for this host first."),
        "{}",
        page.body
    );
    assert!(page.body.contains("#window"), "{}", page.body);
    // A crafted form can't switch on what the page didn't offer.
    let saved = server
        .post(
            &mut admin,
            "/admin/containers/jobs",
            "machine=machine-0001&prune=day&update=on",
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    let stored: Vec<(String, String, i64)> = server
        .db
        .read(|db| {
            db.prepare("SELECT kind, every, enabled FROM container_jobs ORDER BY kind")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect()
        })
        .await
        .unwrap();
    assert_eq!(stored, vec![("prune_images".into(), "day".into(), 1)]);
}

/// The Import page (2026-12-14): Dozzle's alerts are shown first, and
/// only the ticked ones are added; a paused one starts paused.
#[tokio::test]
async fn dozzles_alerts_come_over_when_ticked() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let file = b"subscriptions:\n  - name: Disk errors\n    enabled: false\n    containerExpression: 'name contains \"api\"'\n    logExpression: 'message contains \"disk\"'\n  - name: Odd one\n    enabled: true\n    containerExpression: 'hostName == \"attic\"'\n    logExpression: 'level == \"error\"'\ndispatchers:\n  - name: hook\n    url: https://example.com/secretkey\n";
    let read = server
        .upload(
            &mut admin,
            "/admin/import/alerts",
            &[Part::File("file", "notifications.yml", file)],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(read.body.contains("Disk errors"), "{}", read.body);
    assert!(
        read.body
            .contains("Odd one: Bottleship has no choice of containers")
    );
    assert!(!read.body.contains("secretkey"));
    let kept = async || -> Vec<(String, i64)> {
        server
            .db
            .read(|db| {
                db.prepare("SELECT rule, enabled FROM container_alert_rules")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect()
            })
            .await
            .unwrap()
    };
    assert!(kept().await.is_empty(), "nothing is saved yet");
    let value = read
        .body
        .split("name=\"alert\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .replace("&quot;", "\"");
    let done = server
        .post(
            &mut admin,
            "/admin/import/alerts/confirm",
            &format!("alert={}", encoded(&value)),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(done.body.contains("1 alert added."), "{}", done.body);
    let rules = kept().await;
    assert_eq!(rules.len(), 1);
    assert!(rules[0].0.contains("Disk errors") && rules[0].1 == 0);
}

/// What waits for Confirm is kept by the whole program, by account number:
/// the tests that import Beszel take turns.
static BESZEL_IMPORTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A Beszel database with made-up rows, as 0.21.2 lays its tables out.
fn beszel_file() -> Vec<u8> {
    beszel_file_with("")
}

fn beszel_file_with(more: &str) -> Vec<u8> {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("data.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        r#"CREATE TABLE systems (created TEXT, host TEXT, id TEXT PRIMARY KEY, name TEXT);
           CREATE TABLE alerts (id TEXT PRIMARY KEY, min NUMERIC, name TEXT, system TEXT, user TEXT, value NUMERIC);
           CREATE TABLE user_settings (created TEXT, id TEXT PRIMARY KEY, settings JSON, user TEXT);
           CREATE TABLE network_monitors (enabled BOOLEAN, id TEXT PRIMARY KEY, interval NUMERIC, port NUMERIC,
               protocol TEXT, system TEXT, target TEXT, server TEXT, skipTlsVerify BOOLEAN);
           INSERT INTO systems (id, name, host) VALUES ('s1', 'attic-pi', '192.168.1.20'), ('s2', 'hall-pi', '192.168.1.22');
           INSERT INTO alerts (id, system, name, value, min) VALUES ('a', 's1', 'CPU', 70, 5), ('b', 's2', 'Memory', 60, 7);
           INSERT INTO network_monitors VALUES
             (1, '1', 60, 0, 'icmp', 's1', '192.168.1.1', '', 0),
             (1, '2', 60, 0, 'icmp', 's2', '192.168.1.1', '', 0),
             (1, '3', 60, 22, 'tcp', 's1', '192.168.1.9', '', 0),
             (1, '4', 60, 0, 'http', 's1', 'http://sam:hunter2@192.168.1.9/', '', 0);
           INSERT INTO user_settings (id, settings) VALUES ('u', '{"emails":["sam@example.com"],"webhooks":["ntfy://:tk_hunter2@ntfy.example.com/alerts","telegram://1:hunter2@telegram"]}');"#,
    )
    .unwrap();
    db.execute_batch(more).unwrap();
    drop(db);
    std::fs::read(&path).unwrap()
}

/// The Beszel import brings its apps' icons (0.0.7).
#[tokio::test]
async fn a_beszel_import_brings_icons() {
    let _turn = BESZEL_IMPORTS.lock().await;
    let server = Server::with_fetch(std::sync::Arc::new(|path: &str| {
        if path.ends_with("/index.json") {
            return Some(br#"[{"Name":"november","Reference":"november","WebP":"Yes"}]"#.to_vec());
        }
        Some(b"RIFF\x1a\0\0\0WEBPVP8 pretend".to_vec())
    }))
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let file = beszel_file_with(
        "INSERT INTO network_monitors VALUES
             (1, '5', 60, 0, 'http', 's1', 'http://november/', '', 0);",
    );
    let read = server
        .upload(
            &mut admin,
            "/admin/import/beszel",
            &[Part::File("file", "data.db", &file)],
        )
        .await;
    let ticket = read
        .body
        .split("name=\"ticket\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    let done = server
        .post(
            &mut admin,
            "/admin/import/beszel/confirm",
            &format!("ticket={ticket}&host-0=leave&host-1=leave&check=0&check=1&check=2&check=3"),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let icon: Option<String> = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT icon FROM board_apps WHERE name = 'november'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(icon.as_deref(), Some("selfhst:november"));
}

/// The Import page (2026-12-23): Beszel's setup is shown first, without a
/// secret, and only what is ticked is saved, once.
#[tokio::test]
async fn beszels_setup_comes_over_when_ticked() {
    let _turn = BESZEL_IMPORTS.lock().await;
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let page = server.get(&mut admin, "/admin/import?from=beszel").await;
    assert!(
        page.body.contains("<option value=\"beszel\" selected>")
            && page.body.contains("action=\"/admin/import/beszel\""),
        "{}",
        page.body
    );
    let wrong = server
        .upload(
            &mut admin,
            "/admin/import/beszel",
            &[Part::File("file", "data.db", b"SQLite format 3\0")],
        )
        .await;
    assert!(wrong.body.contains("Stop Beszel"), "{}", wrong.body);
    let read = server
        .upload(
            &mut admin,
            "/admin/import/beszel",
            &[Part::File("file", "data.db", &beszel_file())],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    for words in [
        "attic-pi",
        "attic-pi, hall-pi need Ghostship first",
        "after 7 min",
        "192.168.1.9, port 22",
        "holds a password or a key",
        "https://ntfy.example.com/alerts",
        "Telegram",
    ] {
        assert!(read.body.contains(words), "{words}: {}", read.body);
    }
    assert!(!read.body.contains("hunter2"), "{}", read.body);
    // The same ping from two of its hosts is one check.
    assert_eq!(read.body.matches("name=\"check\"").count(), 3);
    let counts = async || -> Vec<i64> {
        server
            .db
            .read(|db| {
                [
                    "waiting_limits",
                    "port_checks",
                    "alert_destinations",
                    "machine_limits",
                ]
                .iter()
                .map(|table| {
                    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                        row.get(0)
                    })
                })
                .collect()
            })
            .await
            .unwrap()
    };
    assert_eq!(counts().await, [0, 0, 0, 0], "nothing is saved yet");
    let ticket = read
        .body
        .split("name=\"ticket\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    // The first check and the ntfy address are ticked, the rest isn't.
    let form = format!("ticket={ticket}&host-0=leave&host-1=later&check=0&place=1");
    let done = server
        .post(&mut admin, "/admin/import/beszel/confirm", &form)
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(
        done.body.contains("1 status check and 1 alert address.")
            && done.body.contains("One host is still missing"),
        "{}",
        done.body
    );
    assert_eq!(counts().await, [1, 1, 1, 0]);
    let logged: String = server
        .db
        .read(|db| {
            db.query_row(
                "SELECT after FROM activity WHERE after LIKE 'from Beszel:%'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(
        logged,
        "from Beszel: 1 status check and 1 alert address; limits kept for 1 host to be added"
    );
    // The list is used up.
    let again = server
        .post(&mut admin, "/admin/import/beszel/confirm", &form)
        .await;
    assert!(again.body.contains("was used already"), "{}", again.body);
}

/// Portainer's compose file opens in the stack editor of the chosen host:
/// on Podman as quadlets. Nothing is written.
#[tokio::test]
async fn portainers_stack_opens_in_the_editor() {
    let server = Server::new().await;
    seed_stacks(
        &server,
        "containers,stack_read,stack_write,stack_powers",
        "stacks,stack_files",
    )
    .await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    two_step(&server).await;
    let wrong = server
        .upload(
            &mut admin,
            "/admin/import/stacks",
            &[Part::File("file", "a.yml", b"- not\n- compose\n")],
        )
        .await;
    assert!(
        wrong.body.contains("a Portainer backup or a compose file."),
        "{}",
        wrong.body
    );
    let compose = "services:\n  web:\n    image: docker.io/library/nginx:1\n";
    let read = server
        .upload(
            &mut admin,
            "/admin/import/stacks",
            &[Part::File("file", "web.yml", compose.as_bytes())],
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert!(read.body.contains("Services: web"), "{}", read.body);
    assert!(read.body.contains("Basement box"), "{}", read.body);
    let opened = server
        .post(
            &mut admin,
            "/admin/import/stacks/open",
            &format!(
                "stack=website&machine=machine-0001&env=&compose={}",
                encoded(compose)
            ),
        )
        .await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    assert!(
        opened.body.contains("docker.io/library/nginx:1"),
        "{}",
        opened.body
    );
    assert!(opened.body.contains(".container"), "{}", opened.body);
    let taken = server
        .post(
            &mut admin,
            "/admin/import/stacks/open",
            &format!(
                "stack=media&machine=machine-0001&env=&compose={}",
                encoded(compose)
            ),
        )
        .await;
    assert!(
        taken.body.contains("already has a stack with this name"),
        "{}",
        taken.body
    );
}

#[tokio::test]
async fn old_hosts_list_tabs_forward_to_their_new_sections() {
    let server = Server::new().await;
    seed(&server).await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    for (old, new) in [
        (
            "/machines?tab=containers&q=web&view=table",
            "/containers?part=containers&q=web&view=table",
        ),
        ("/machines?tab=stacks", "/containers?part=stacks"),
        (
            "/machines?tab=stacks&q=web",
            "/containers?part=stacks&q=web",
        ),
        ("/machines?tab=logs", "/containers?part=logs"),
        ("/machines?tab=network", "/admin/network-map?tab=clients"),
        ("/machines?tab=hardware", "/admin/network-map?tab=diagram"),
        ("/machines?tab=scan", "/admin/network-map?tab=scan"),
    ] {
        let page = server.get(&mut admin, old).await;
        assert_eq!(page.status, StatusCode::SEE_OTHER, "{old}: {}", page.body);
        assert_eq!(page.location(), new, "{old}");
    }
    // The list's own tabs: Hosts, Services, Usage, Disks and pools.
    let list = server.get(&mut admin, "/machines").await;
    for tab in ["tab=services", "tab=usage", "tab=disks"] {
        assert!(list.body.contains(tab), "{tab}: {}", list.body);
    }
    assert!(!list.body.contains("tab=containers"), "{}", list.body);
}

#[tokio::test]
async fn services_and_disks_across_hosts_say_when_a_host_is_offline() {
    let server = Server::new().await;
    seed(&server).await;
    let at = now();
    server
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO machine_units (machine_id, name, description, load, active, sub, since, seen_at)
                 VALUES (?1, 'web-unit.service', 'A web server', 'loaded', 'failed', 'failed', ?2, ?2)",
                (MACHINE, at - 600),
            )
        })
        .await
        .unwrap();
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    // The seeded host is not connected: its rows are what it last said.
    let services = server.get(&mut admin, "/machines?tab=services").await;
    assert_eq!(services.status, StatusCode::OK, "{}", services.body);
    assert!(
        services.body.contains("web-unit.service"),
        "{}",
        services.body
    );
    assert!(
        services
            .body
            .contains(r#"Failed <span class="choice-count">1</span>"#),
        "{}",
        services.body
    );
    assert!(services.body.contains("host offline"), "{}", services.body);
    let none = server
        .get(&mut admin, "/machines?tab=services&q=nothing-like-it")
        .await;
    assert!(none.body.contains("No services match."), "{}", none.body);
    let disks = server.get(&mut admin, "/machines?tab=disks").await;
    assert_eq!(disks.status, StatusCode::OK, "{}", disks.body);
    assert!(disks.body.contains("/mnt/photos-folder"), "{}", disks.body);
    assert!(disks.body.contains("50 %"), "{}", disks.body);
    assert!(disks.body.contains("host offline"), "{}", disks.body);
}

/// Two containers on the seeded host, logs allowed.
async fn seed_two_containers(server: &Server) {
    seed(server).await;
    server
        .db
        .call(|db| {
            db.execute(
                "UPDATE machines SET containers = ?1, allowed = ?2, features = ?3 WHERE id = ?4",
                (
                    r#"[{"name":"jellyfin","image":"jellyfin/jellyfin","state":"running","status":"Up 3 days","health":"healthy","ports":[],"labels":[["group","media"]]},{"name":"sonarr","image":"sonarr","state":"running","status":"Up 3 days","health":"healthy","ports":[],"labels":[["group","media"]]}]"#,
                    "containers,inspect,logs",
                    "inspect",
                    MACHINE,
                ),
            )
        })
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_logs_displays_menu_is_kept_in_this_browser_and_a_form_submit_keeps_it_too() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_two_containers(&server).await;
    two_step(&server).await;
    let address = "/containers/logs?c=machine-0001~jellyfin";
    // The seeded host is not connected, so there are no lines to look at: the menu says what
    // is kept (the lines' classes have their own test).
    let ticked = |page: &str, id: &str| {
        let box_ = page
            .split(&format!("<input id=\"lr-opt-{id}\""))
            .nth(1)
            .and_then(|rest| rest.split('>').next())
            .unwrap_or_else(|| panic!("no {id} in {page}"));
        box_.contains(" checked")
    };
    // The defaults: times and wrap on, error lines coloured, normal size.
    let plain = server.get(&mut admin, address).await;
    for (id, on) in [
        ("times", true),
        ("wrap", true),
        ("labels", false),
        ("highlight", true),
        ("compact", false),
        ("size-n", true),
        ("keys", true),
    ] {
        assert_eq!(ticked(&plain.body, id), on, "{id}");
    }
    // The script keeps its choices with a small post: times off, compact, large, plain, keys off.
    let kept = server
        .post(&mut admin, "/account/view", "lrview=t0w1f1l1h0c1r0z2k0")
        .await;
    assert!(
        kept.header("set-cookie")
            .contains("bs_lrview=t0w1f1l1h0c1r0z2k0"),
        "{:?}",
        kept.headers
    );
    let again = server.get(&mut admin, address).await;
    for (id, on) in [
        ("times", false),
        ("wrap", true),
        ("labels", true),
        ("highlight", false),
        ("compact", true),
        ("size-l", true),
        ("size-n", false),
        ("keys", false),
    ] {
        assert_eq!(ticked(&again.body, id), on, "{id}");
    }
    // The form without the script says remember=1 and its fields in full: that is kept, too.
    let form = server
        .get(
            &mut admin,
            &format!(
                "{address}&set=1&display=1&remember=1&times=1&wrap=1&highlight=1&size=s&keys=1"
            ),
        )
        .await;
    assert!(
        form.header("set-cookie")
            .contains("bs_lrview=t1w1f0l0h1c0r0z0k1"),
        "{:?}",
        form.headers
    );
    // A link (no remember) never changes what is kept.
    let link = server
        .get(&mut admin, &format!("{address}&set=1&times=1"))
        .await;
    assert!(link.header("set-cookie").is_empty(), "{:?}", link.headers);
}

#[tokio::test]
async fn the_logs_screen_puts_logs_beside_each_other_and_keeps_old_addresses() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_two_containers(&server).await;
    two_step(&server).await;
    let one = "c=machine-0001~jellyfin";
    let overview = server.get(&mut admin, "/containers/logs").await;
    assert_eq!(overview.status, StatusCode::OK, "{}", overview.body);
    assert!(
        !overview.body.contains("data-pane"),
        "no log on the overview"
    );
    // One log: the toolbar is there with its real controls.
    let alone = server
        .get(&mut admin, &format!("/containers/logs?{one}"))
        .await;
    assert_eq!(alone.body.matches("data-pane").count(), 1, "{}", alone.body);
    assert!(alone.body.contains("lr-n1"), "{}", alone.body);
    for control in [
        "name=\"search\"",
        "name=\"regex\"",
        "name=\"window\"",
        "name=\"level\"",
        "data-lr-opt=\"times\"",
        "data-lr-opt=\"wrap\"",
        "data-lr-opt=\"stream\"",
        "data-lr-opt=\"hide\"",
        "data-lr-opt=\"keys\"",
        "lm-display",
        "placeholder=\"Search (Ctrl F)\"",
        "data-lr-live",
    ] {
        assert!(alone.body.contains(control), "{control}: {}", alone.body);
    }
    // The + beside the other container adds its log, and closing takes it away.
    assert!(
        alone.body.contains("with=machine-0001~sonarr")
            || alone.body.contains("with=machine-0001%7Esonarr"),
        "a + for the other container: {}",
        alone.body
    );
    let two = server
        .get(
            &mut admin,
            &format!("/containers/logs?{one}&with=machine-0001~sonarr"),
        )
        .await;
    assert_eq!(two.body.matches("data-pane").count(), 2, "{}", two.body);
    assert!(two.body.contains("lr-n2"), "{}", two.body);
    // An old address with `pin` still shows both, the pinned one first.
    let old = server
        .get(
            &mut admin,
            "/containers/logs?c=machine-0001~sonarr&pin=machine-0001~jellyfin",
        )
        .await;
    assert_eq!(old.body.matches("data-pane").count(), 2, "{}", old.body);
    let first = old.body.find("data-pane").unwrap();
    let jellyfin = old.body[first..].find("jellyfin").unwrap();
    let sonarr = old.body[first..].find("sonarr").unwrap();
    assert!(jellyfin < sonarr, "the pinned log is drawn first");
    // A label puts containers in no project into a group that is read together like a stack.
    assert!(overview.body.contains("lr-stack-name"), "{}", overview.body);
    let group = server
        .get(&mut admin, "/containers/logs?stack=machine-0001~media")
        .await;
    assert_eq!(group.body.matches("data-pane").count(), 1, "{}", group.body);
    assert!(group.body.contains("media group (2)"), "{}", group.body);
    // Without two steps nothing of this is shown.
    let mut guest = server.signed_in("Sam", PASSWORD).await;
    server
        .db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 0", []))
        .await
        .unwrap();
    let denied = server
        .get(&mut guest, &format!("/containers/logs?{one}"))
        .await;
    assert!(!denied.body.contains("data-pane"), "{}", denied.body);
}

#[tokio::test]
async fn the_containers_menu_folds_to_its_icons_and_stays_folded_in_this_browser() {
    let server = Server::new().await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    seed_two_containers(&server).await;
    two_step(&server).await;
    let open = server.get(&mut admin, "/containers").await;
    assert!(!open.body.contains("ct-menu-folded"), "{}", open.body);
    assert!(open.body.contains("ct-fold-form"), "{}", open.body);
    let folded = server
        .post(&mut admin, "/account/view", "ctfold=1&back=%2Fcontainers")
        .await;
    assert!(
        folded.header("set-cookie").contains("bs_ctmenu=1"),
        "{:?}",
        folded.headers
    );
    let again = server.get(&mut admin, "/containers").await;
    assert!(again.body.contains("ct-menu-folded"), "{}", again.body);
    let opened = server
        .post(&mut admin, "/account/view", "ctfold=0&back=%2Fcontainers")
        .await;
    assert!(
        opened.header("set-cookie").contains("Max-Age=0"),
        "{:?}",
        opened.headers
    );
    let last = server.get(&mut admin, "/containers").await;
    assert!(!last.body.contains("ct-menu-folded"), "{}", last.body);
    let refused = server
        .post(&mut admin, "/account/view", "ctfold=maybe")
        .await;
    assert_ne!(refused.status, StatusCode::OK);
}

async fn stored_readings(server: &Server) -> i64 {
    server
        .db
        .call(|db| db.query_row("SELECT count(*) FROM machine_stats", [], |row| row.get(0)))
        .await
        .unwrap()
}

#[tokio::test]
async fn the_one_minute_choice_is_left_out_for_an_older_ghostship() {
    let server = Server::new().await;
    seed_container(&server, "containers,stats", "inspect").await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let page = server
        .get(&mut admin, "/machines/one?id=machine-0001&range=live")
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    // Not offered, and a bookmark to it reads as an hour. The page itself: the bar around it
    // keeps the address, to come back to.
    let main = page.body.split("<main").nth(1).unwrap();
    assert!(!main.contains("range=live"), "{main}");
    assert!(!page.body.contains("data-rapid"), "{}", page.body);
    assert!(page.body.contains("1 hour"), "{}", page.body);
}

#[tokio::test]
async fn a_host_that_offers_it_shows_the_choice_and_a_refresh_for_the_charts_only() {
    let server = Server::new().await;
    seed_container(&server, "containers,stats", "host_live").await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let before = stored_readings(&server).await;
    // The choice is on the page, first in the list.
    let hour = server
        .get(&mut admin, "/machines/one?id=machine-0001")
        .await;
    assert!(hour.body.contains("range=live"), "{}", hour.body);
    assert!(hour.body.contains("1 minute"), "{}", hour.body);
    // The page in that range refreshes every second from the charts-only address.
    let page = server
        .get(&mut admin, "/machines/one?id=machine-0001&range=live")
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("data-rapid"), "{}", page.body);
    assert!(page.body.contains("part=live"), "{}", page.body);
    // It says plainly what the view leaves out.
    assert!(page.body.contains("never stored"), "{}", page.body);
    // The refresh is the part alone: no shell, no header, only what is swapped.
    let part = server
        .get(
            &mut admin,
            "/machines/one?id=machine-0001&range=live&part=live",
        )
        .await;
    assert_eq!(part.status, StatusCode::OK, "{}", part.body);
    assert!(part.body.contains("data-live=\"tab\""), "{}", part.body);
    assert!(!part.body.contains("host-head"), "{}", part.body);
    assert!(!part.body.contains("<html"), "{}", part.body);
    // Nothing is stored by looking.
    assert_eq!(stored_readings(&server).await, before);
}

#[tokio::test]
async fn nobody_without_the_host_page_gets_the_live_part() {
    let server = Server::new().await;
    seed_container(&server, "containers,stats", "host_live").await;
    let mut admin = server.signed_in("Sam", PASSWORD).await;
    let mut robin = server.member(&mut admin, "Robin").await;
    let path = "/machines/one?id=machine-0001&range=live&part=live";
    // A member, and someone signed out, get nothing of the host.
    let refused = server.get(&mut robin, path).await;
    assert_ne!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("data-live"), "{}", refused.body);
    let mut visitor = Browser::default();
    let away = server.get(&mut visitor, path).await;
    assert_eq!(away.status, StatusCode::UNAUTHORIZED);
    // And a host that doesn't exist is not found, part or not.
    let unknown = server
        .get(
            &mut admin,
            "/machines/one?id=nothing-here&range=live&part=live",
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}
