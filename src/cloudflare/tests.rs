#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::sync::{Arc, Mutex};

use super::*;

fn want(name: &str, kind: &'static str, content: &str) -> Want {
    Want {
        name: name.into(),
        kind,
        content: content.into(),
        proxied: false,
    }
}

fn have(id: &str, name: &str, kind: &str, content: &str, managed: bool) -> Have {
    Have {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        content: content.into(),
        proxied: false,
        comment: if managed {
            MANAGED_COMMENT.into()
        } else {
            String::new()
        },
    }
}

fn found(records: Vec<Have>) -> BTreeMap<String, Vec<Have>> {
    let mut map: BTreeMap<String, Vec<Have>> = BTreeMap::new();
    for record in records {
        map.entry(record.name.clone()).or_default().push(record);
    }
    map
}

#[test]
fn only_bottleships_own_records_are_changed() {
    let ours: BTreeSet<String> = ["a1", "a2", "c1", "e1"].map(String::from).into();
    let existing = found(vec![
        // Ours, right already.
        have("a1", "example.com", "A", "203.0.113.9", true),
        // Ours, an old address.
        have("a2", "blog.example.com", "A", "198.51.100.1", true),
        // Someone else's: left alone, though wanted.
        have("x1", "mail.example.com", "A", "1.2.3.4", false),
        // Ours, no longer wanted.
        have("c1", "old.example.com", "CNAME", "t.cfargotunnel.com", true),
        // An id Bottleship knows, but the owner took the comment off: theirs.
        have("e1", "edited.example.com", "A", "1.1.1.1", false),
    ]);
    let wanted = [
        want("example.com", "A", "203.0.113.9"),
        want("blog.example.com", "A", "203.0.113.9"),
        want("mail.example.com", "A", "203.0.113.9"),
        want("new.example.com", "A", "203.0.113.9"),
        want("edited.example.com", "A", "203.0.113.9"),
    ];
    let (changes, left_alone) = plan("example.com", &wanted, &existing, &ours);
    assert_eq!(
        left_alone,
        vec![
            "edited.example.com".to_string(),
            "mail.example.com".to_string()
        ]
    );
    assert_eq!(
        changes,
        vec![
            (
                "blog.example.com".to_string(),
                vec![Change::Update {
                    id: "a2".into(),
                    want: want("blog.example.com", "A", "203.0.113.9")
                }]
            ),
            (
                "new.example.com".to_string(),
                vec![Change::Create(want("new.example.com", "A", "203.0.113.9"))]
            ),
            (
                "old.example.com".to_string(),
                vec![Change::Delete { id: "c1".into() }]
            ),
        ]
    );
}

#[test]
fn a_cname_never_goes_where_someone_else_has_any_record() {
    let ours: BTreeSet<String> = ["a1"].map(String::from).into();
    let existing = found(vec![
        have("a1", "blog.example.com", "A", "81.2.69.160", true),
        have(
            "t1",
            "blog.example.com",
            "TXT",
            "site-verification=x",
            false,
        ),
    ]);
    let (changes, left_alone) = plan(
        "example.com",
        &[want("blog.example.com", "CNAME", "t.cfargotunnel.com")],
        &existing,
        &ours,
    );
    assert_eq!(left_alone, vec!["blog.example.com".to_string()]);
    // Bottleship's own A there goes (it would point at an old address).
    assert_eq!(
        changes,
        vec![(
            "blog.example.com".to_string(),
            vec![Change::Delete { id: "a1".into() }]
        )]
    );
    // A TXT doesn't stop an A record.
    let (changes, left_alone) = plan(
        "example.com",
        &[want("blog.example.com", "A", "81.2.69.160")],
        &existing,
        &ours,
    );
    assert!(left_alone.is_empty());
    assert!(changes.is_empty());
    // A row that couldn't be read is in the way of everything.
    let odd = found(vec![have("", "blog.example.com", "?", "", false)]);
    let (_, left_alone) = plan(
        "example.com",
        &[want("blog.example.com", "A", "81.2.69.160")],
        &odd,
        &BTreeSet::new(),
    );
    assert_eq!(left_alone, vec!["blog.example.com".to_string()]);
}

#[test]
fn a_record_made_but_not_noted_is_taken_back_only_when_exact() {
    let existing = found(vec![
        have("m1", "example.com", "A", "81.2.69.160", true),
        have("m2", "tv.example.com", "A", "1.2.3.4", true),
    ]);
    let wanted = [
        want("example.com", "A", "81.2.69.160"),
        want("tv.example.com", "A", "81.2.69.160"),
    ];
    let (changes, left_alone) = plan("example.com", &wanted, &existing, &BTreeSet::new());
    assert_eq!(
        changes,
        vec![(
            "example.com".to_string(),
            vec![Change::Adopt {
                id: "m1".into(),
                want: want("example.com", "A", "81.2.69.160")
            }]
        )]
    );
    assert_eq!(
        left_alone,
        vec!["tv.example.com".to_string()],
        "not exact: someone else's"
    );
}

#[test]
fn switching_kinds_removes_the_old_record_just_before() {
    let ours: BTreeSet<String> = ["c1"].map(String::from).into();
    let existing = found(vec![have(
        "c1",
        "example.com",
        "CNAME",
        "t.cfargotunnel.com",
        true,
    )]);
    let (changes, _) = plan(
        "example.com",
        &[want("example.com", "A", "81.2.69.160")],
        &existing,
        &ours,
    );
    assert_eq!(
        changes,
        vec![(
            "example.com".to_string(),
            vec![
                Change::Delete { id: "c1".into() },
                Change::Create(want("example.com", "A", "81.2.69.160"))
            ]
        )]
    );
}

#[test]
fn only_a_public_address_both_sources_agree_on() {
    let v4 = |text: &str| Some(text.parse::<IpAddr>().unwrap());
    assert_eq!(
        agreed(v4("203.0.113.9"), v4("203.0.113.9")),
        None,
        "documentation range"
    );
    assert_eq!(
        agreed(v4("81.2.69.160"), v4("81.2.69.160")),
        v4("81.2.69.160")
    );
    assert_eq!(
        agreed(v4("81.2.69.160"), v4("81.2.69.161")),
        None,
        "disagree"
    );
    assert_eq!(agreed(v4("81.2.69.160"), None), None);
    for private in [
        "192.168.104.1",
        "192.168.1.1",
        "100.64.0.1",
        "127.0.0.1",
        "169.254.1.1",
        "0.1.2.3",
        "240.0.0.1",
    ] {
        assert_eq!(agreed(v4(private), v4(private)), None, "{private}");
    }
    assert_eq!(
        agreed(v4("2a01:4f8::1"), v4("2a01:4f8::1")),
        v4("2a01:4f8::1")
    );
    for private in ["fd00::1", "fe80::1", "::1", "2001:db8::1"] {
        assert_eq!(agreed(v4(private), v4(private)), None, "{private}");
    }
    assert_eq!(
        from_trace("fl=1\nh=1.1.1.1\nip=81.2.69.160\nts=1"),
        v4("81.2.69.160")
    );
    assert_eq!(from_trace("ip=not an address"), None);
}

#[test]
fn ids_names_and_caddy_addresses_are_checked() {
    assert!(id_ok("023e105f4ecef8ad9ca31a8372d0c353"));
    assert!(id_ok("c1744f8b-faa1-48a4-9e5c-02ac921467fa"));
    for bad in ["", "../zones", "a/b", "abc?x=1", &"a".repeat(65)] {
        assert!(!id_ok(bad), "{bad}");
    }
    assert!(name_ok("blog.example.com"));
    for bad in [
        "Blog.example.com",
        "a..b",
        "-a.com",
        "a b.com",
        "*.example.com",
    ] {
        assert!(!name_ok(bad), "{bad}");
    }
    for good in [
        "https://caddy:443",
        "https://caddy",
        "http://caddy",
        "http://caddy:80",
        "https://localhost",
    ] {
        assert!(caddy_address_ok(good), "{good}");
    }
    for bad in [
        "caddy:443",
        "https://caddy/x",
        "https://caddy:2019",
        "http://caddy:8585",
        "http://169.254.169.254",
        "http://0.0.0.0",
        "ftp://caddy",
        "https://ca ddy",
    ] {
        assert!(!caddy_address_ok(bad), "{bad}");
    }
}

// ----- a pretend Cloudflare -------------------------------------------------

#[derive(Default)]
struct Cloudflare {
    records: BTreeMap<String, Value>,
    next: u32,
    tunnels: BTreeMap<String, String>,
    ingress: Vec<Value>,
    calls: Vec<(String, String, String)>,
    /// Paths that fail with a Cloudflare error.
    failing: Vec<String>,
    /// Names whose records can't be made.
    refused_names: Vec<String>,
    /// Tunnels Cloudflare still counts connections for (refuses to delete).
    connected: Vec<String>,
    /// What Cloudflare says of a tunnel ("healthy", "inactive").
    tunnel_status: String,
}

const GOOD: &str = "Bearer good-token";
const ZONE: &str = "023e105f4ecef8ad9ca31a8372d0c353";
const ACCOUNT: &str = "01a7362d577a6c3019a474fd6f485823";
/// Another site's domain in a zone of its own, same account (step 48e).
const ZONE2: &str = "1b2c3d4e5f60718293a4b5c6d7e8f901";
/// And one in another Cloudflare account the token also reaches.
const ZONE3: &str = "9f8e7d6c5b4a39281706f5e4d3c2b1a0";
const ACCOUNT3: &str = "77777777777777777777777777777777";
/// A child zone under the main one, same account (#184).
const ZONE4: &str = "4444444444444444444444444444aaaa";

fn zone_known(zone: &str) -> bool {
    [ZONE, ZONE2, ZONE3, ZONE4].contains(&zone)
}

fn ok(result: Value) -> (u16, String) {
    (
        200,
        json!({"success": true, "errors": [], "result": result}).to_string(),
    )
}

fn answer(
    state: &mut Cloudflare,
    method: &str,
    target: &str,
    auth: &str,
    body: &str,
) -> (u16, String) {
    state
        .calls
        .push((method.into(), target.into(), body.into()));
    if auth != GOOD {
        return (403, json!({"success": false, "errors": [{"code": 10000, "message": "Authentication error"}]}).to_string());
    }
    if state
        .failing
        .iter()
        .any(|path| target.contains(path.as_str()))
    {
        return (400, json!({"success": false, "errors": [{"code": 1004, "message": "DNS Validation Error"}]}).to_string());
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = path.trim_start_matches("/client/v4");
    let param = |name: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
            .map(|value| value.replace("%2E", ".").replace("%2D", "-"))
    };
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", ["user", "tokens", "verify"]) => ok(json!({"status": "active"})),
        ("GET", ["zones"]) => match param("name").as_deref() {
            Some("example.com") => {
                ok(json!([{"id": ZONE, "name": "example.com", "account": {"id": ACCOUNT}}]))
            }
            Some("orchard.example") => {
                ok(json!([{"id": ZONE2, "name": "orchard.example", "account": {"id": ACCOUNT}}]))
            }
            Some("sub.example.com") => {
                ok(json!([{"id": ZONE4, "name": "sub.example.com", "account": {"id": ACCOUNT}}]))
            }
            Some("acorn.example") => {
                ok(json!([{"id": ZONE3, "name": "acorn.example", "account": {"id": ACCOUNT3}}]))
            }
            _ => ok(json!([])),
        },
        ("GET", ["zones", zone, "dns_records"]) if zone_known(zone) => {
            let name = param("name").unwrap_or_default();
            ok(Value::Array(
                state
                    .records
                    .values()
                    .filter(|record| {
                        record["name"] == name.as_str()
                            && record["zone"].as_str().unwrap_or(ZONE) == *zone
                    })
                    .cloned()
                    .collect(),
            ))
        }
        ("POST", ["zones", zone, "dns_records"]) if zone_known(zone) => {
            let mut record: Value = serde_json::from_str(body).unwrap();
            if state
                .refused_names
                .iter()
                .any(|name| record["name"] == name.as_str())
            {
                return (400, json!({"success": false, "errors": [{"code": 81053, "message": "An A, AAAA, or CNAME record with that host already exists."}]}).to_string());
            }
            state.next += 1;
            let id = format!("{:032x}", state.next);
            record["id"] = json!(id);
            record["zone"] = json!(zone);
            state.records.insert(id, record.clone());
            ok(record)
        }
        ("PATCH", ["zones", zone, "dns_records", id]) if zone_known(zone) => {
            let changed: Value = serde_json::from_str(body).unwrap();
            let record = state.records.get_mut(*id).unwrap();
            for key in ["type", "content", "proxied", "comment"] {
                record[key] = changed[key].clone();
            }
            ok(record.clone())
        }
        ("DELETE", ["zones", zone, "dns_records", id]) if zone_known(zone) => {
            state.records.remove(*id);
            ok(json!({"id": id}))
        }
        ("GET", ["accounts", ACCOUNT, "cfd_tunnel"]) => {
            let name = param("name").unwrap_or_default();
            ok(Value::Array(
                state
                    .tunnels
                    .iter()
                    .filter(|(_, found)| **found == name)
                    .map(|(id, name)| json!({"id": id, "name": name}))
                    .collect(),
            ))
        }
        ("POST", ["accounts", ACCOUNT, "cfd_tunnel"]) => {
            let asked: Value = serde_json::from_str(body).unwrap();
            assert_eq!(asked["config_src"], "cloudflare");
            let id = "c1744f8b-faa1-48a4-9e5c-02ac921467fa".to_string();
            state
                .tunnels
                .insert(id.clone(), asked["name"].as_str().unwrap().into());
            ok(json!({"id": id, "name": asked["name"]}))
        }
        ("GET", ["accounts", ACCOUNT, "cfd_tunnel", _]) => {
            ok(json!({"status": state.tunnel_status}))
        }
        ("GET", ["accounts", ACCOUNT, "cfd_tunnel", _, "token"]) => ok(json!("eyJhIjoiYiJ9")),
        ("DELETE", ["accounts", ACCOUNT, "cfd_tunnel", id, "connections"]) => {
            state.connected.retain(|found| found != id);
            ok(json!(null))
        }
        ("DELETE", ["accounts", ACCOUNT, "cfd_tunnel", id]) => {
            if state.connected.iter().any(|found| found == id) {
                return (400, json!({"success": false, "errors": [{"code": 1022, "message": "This tunnel has active connections. Please stop all cloudflared replicas, or wait a few minutes for connections to close, then try again."}]}).to_string());
            }
            match state.tunnels.remove(*id) {
                Some(_) => ok(json!({"id": id})),
                None => (404, json!({"success": false, "errors": [{"code": 1003, "message": "Tunnel not found"}]}).to_string()),
            }
        }
        ("PUT", ["accounts", ACCOUNT, "cfd_tunnel", _, "configurations"]) => {
            let asked: Value = serde_json::from_str(body).unwrap();
            state.ingress = asked["config"]["ingress"].as_array().unwrap().clone();
            ok(json!({}))
        }
        _ => (
            404,
            json!({"success": false, "errors": [{"code": 7003, "message": "No route"}]})
                .to_string(),
        ),
    }
}

/// Starts the pretend Cloudflare; its base address.
async fn pretend(state: Arc<Mutex<Cloudflare>>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let state = state.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buffer = [0u8; 8192];
                loop {
                    let n = tcp.read(&mut buffer).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if body.len() >= length {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&raw).to_string();
                let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let mut lines = head.lines();
                let mut first = lines.next().unwrap_or("").split(' ');
                let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
                let auth = lines
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                    .map(|(_, value)| value.trim().to_string())
                    .unwrap_or_default();
                let (status, reply) =
                    answer(&mut state.lock().unwrap(), method, target, &auth, body);
                let _ = tcp
                    .write_all(
                        format!(
                            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                            reply.len()
                        )
                        .as_bytes(),
                    )
                    .await;
                let _ = tcp.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}/client/v4")
}

/// A Bottleship at example.com with a website and an app, the token, the
/// mode, and its names agreed to.
async fn bottleship(folder: &tempfile::TempDir, sealer: &CloudflareSealer, mode: Mode) -> Db {
    let db = crate::db::open(&crate::config::Config::with_data_dir(folder.path()))
        .await
        .unwrap();
    let token = sealer.seal("token", "good-token").unwrap();
    let mode = mode.key();
    db.call(move |db| {
        db.execute("INSERT INTO settings (key, value) VALUES ('caddy_domain', 'example.com')", [])?;
        db.execute("INSERT INTO sites (address, created_at) VALUES ('blog.example.com', 1)", [])?;
        db.execute("INSERT INTO sites (address, created_at) VALUES ('other.org', 1)", [])?;
        db.execute(
            "INSERT INTO apps (name, address, upstream, created_at) VALUES ('TV', 'tv.example.com', 'localhost:8096', 1)",
            [],
        )?;
        db.execute("UPDATE cloudflare SET token = ?1, mode = ?2", (&token, mode))?;
        let names = crate::caddy::served_names(db)?;
        approve_names(db, &names, 1)?;
        Ok::<_, rusqlite::Error>(())
    })
    .await
    .unwrap();
    db
}

async fn sql(db: &Db, statement: &'static str) {
    db.call(move |db| db.execute(statement, [])).await.unwrap();
}

fn records(state: &Arc<Mutex<Cloudflare>>) -> Vec<(String, String, String, bool)> {
    let mut found: Vec<_> = state
        .lock()
        .unwrap()
        .records
        .values()
        .map(|record| {
            (
                record["name"].as_str().unwrap().to_string(),
                record["type"].as_str().unwrap().to_string(),
                record["content"].as_str().unwrap_or("").to_string(),
                record["proxied"].as_bool().unwrap_or(false),
            )
        })
        .collect();
    found.sort();
    found
}

const HOME: Option<Ipv4Addr> = Some(Ipv4Addr::new(81, 2, 69, 160));

#[tokio::test]
async fn direct_points_every_agreed_name_at_home_and_follows_the_address() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    // Someone else's record for the website: left alone.
    state.lock().unwrap().records.insert(
        "f".repeat(32),
        json!({"id": "f".repeat(32), "name": "blog.example.com", "type": "A", "content": "5.6.7.8", "proxied": true}),
    );
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Direct).await;
    let report = sync(&db, &sealer, &base, (HOME, None), 100).await.unwrap();
    assert_eq!(report.created, 2);
    assert_eq!(report.left_alone, vec!["blog.example.com".to_string()]);
    assert_eq!(
        records(&state),
        vec![
            (
                "blog.example.com".into(),
                "A".into(),
                "5.6.7.8".into(),
                true
            ),
            (
                "example.com".into(),
                "A".into(),
                "81.2.69.160".into(),
                false
            ),
            (
                "tv.example.com".into(),
                "A".into(),
                "81.2.69.160".into(),
                false
            ),
        ],
        "other.org isn't in the zone; nothing proxied"
    );
    // Nothing changed: only reads.
    let before = state.lock().unwrap().calls.len();
    let report = sync(&db, &sealer, &base, (HOME, None), 200).await.unwrap();
    assert_eq!((report.created, report.updated, report.deleted), (0, 0, 0));
    assert!(
        state.lock().unwrap().calls[before..]
            .iter()
            .all(|(method, _, _)| method == "GET")
    );
    // A new address: changed, and said once as an alert.
    let moved = Some(Ipv4Addr::new(81, 2, 69, 161));
    let report = sync(
        &db,
        &sealer,
        &base,
        (moved, Some("2a01:4f8::1".parse().unwrap())),
        300,
    )
    .await
    .unwrap();
    assert_eq!(
        (report.created, report.updated),
        (0, 2),
        "no AAAA: IPv6 is off"
    );
    let alerts: i64 = db
        .read(|db| {
            db.query_row(
                "SELECT count(*) FROM event_outbox WHERE kind = 'cloudflare_address'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(alerts, 1);
    // IPv6 on: AAAA records; IPv6 unsure next time: kept, not removed.
    sql(&db, "UPDATE cloudflare SET ipv6 = 1").await;
    let v6 = Some("2a01:4f8::1".parse().unwrap());
    let report = sync(&db, &sealer, &base, (moved, v6), 400).await.unwrap();
    assert_eq!(report.created, 2);
    let report = sync(&db, &sealer, &base, (moved, None), 500).await.unwrap();
    assert_eq!((report.created, report.deleted), (0, 0));
    // No IPv4 address for certain: nothing changes.
    let before = records(&state);
    assert_eq!(
        sync(&db, &sealer, &base, (None, None), 600).await,
        Err(CfError::NoAddress)
    );
    assert_eq!(records(&state), before);
    // A new website waits until a two-step admin agrees.
    sql(
        &db,
        "INSERT INTO sites (address, created_at) VALUES ('shop.example.com', 2)",
    )
    .await;
    let report = sync(&db, &sealer, &base, (moved, None), 700).await.unwrap();
    assert_eq!(report.waiting, vec!["shop.example.com".to_string()]);
    assert!(
        !records(&state)
            .iter()
            .any(|(name, ..)| name == "shop.example.com")
    );
    // Only the names shown are approved.
    db.call(|db| approve_names(db, &["nope.example.com".to_string()], 800))
        .await
        .unwrap();
    let report = sync(&db, &sealer, &base, (moved, None), 800).await.unwrap();
    assert_eq!(report.waiting, vec!["shop.example.com".to_string()]);
    db.call(|db| approve_names(db, &["shop.example.com".to_string()], 800))
        .await
        .unwrap();
    let report = sync(&db, &sealer, &base, (moved, None), 800).await.unwrap();
    assert!(report.waiting.is_empty());
    assert!(
        records(&state)
            .iter()
            .any(|(name, ..)| name == "shop.example.com")
    );
    // Off: only Bottleship's records go.
    sql(&db, "UPDATE cloudflare SET mode = 'off'").await;
    sync(&db, &sealer, &base, (None, None), 900).await.unwrap();
    assert_eq!(
        records(&state),
        vec![(
            "blog.example.com".into(),
            "A".into(),
            "5.6.7.8".into(),
            true
        )]
    );
    assert!(db.read(ours).await.unwrap().is_empty());
}

#[tokio::test]
async fn one_refused_name_never_stops_the_others_or_the_tunnels_names() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Direct).await;
    sync(&db, &sealer, &base, (HOME, None), 100).await.unwrap();
    // The owner's TXT at the blog; and Cloudflare refuses the TV app's CNAME.
    state.lock().unwrap().records.insert(
        "e".repeat(32),
        json!({"id": "e".repeat(32), "name": "blog.example.com", "type": "TXT", "content": "verify", "proxied": false}),
    );
    state
        .lock()
        .unwrap()
        .refused_names
        .push("tv.example.com".into());
    sql(&db, "UPDATE cloudflare SET mode = 'tunnel'").await;
    let report = sync(&db, &sealer, &base, (None, None), 200).await.unwrap();
    assert_eq!(report.left_alone, vec!["blog.example.com".to_string()]);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, "tv.example.com");
    assert!(report.outcome().is_err(), "said as a problem");
    let target = "c1744f8b-faa1-48a4-9e5c-02ac921467fa.cfargotunnel.com".to_string();
    assert_eq!(
        records(&state),
        vec![
            (
                "blog.example.com".into(),
                "TXT".into(),
                "verify".into(),
                false
            ),
            ("example.com".into(), "CNAME".into(), target, true),
        ],
        "the blog's old A went (the TXT stays); the TV's A went before its CNAME was refused"
    );
    // The tunnel serves the one name it has a CNAME for.
    let ingress = state.lock().unwrap().ingress.clone();
    assert_eq!(ingress.len(), 2);
    assert_eq!(ingress[0]["hostname"], "example.com");
    assert_eq!(
        ingress[0]["originRequest"]["originServerName"],
        "example.com"
    );
    assert_eq!(ingress[0]["service"], "https://caddy:443");
    assert_eq!(ingress[1]["service"], "http_status:404");
}

#[tokio::test]
async fn tunnel_makes_one_tunnel_and_switching_cleans_up() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Tunnel).await;
    sync(&db, &sealer, &base, (None, None), 100).await.unwrap();
    let tunnel = "c1744f8b-faa1-48a4-9e5c-02ac921467fa";
    assert_eq!(
        state
            .lock()
            .unwrap()
            .tunnels
            .get(tunnel)
            .map(String::as_str),
        Some("bottleship-example.com")
    );
    assert_eq!(records(&state).len(), 3);
    assert!(
        records(&state)
            .iter()
            .all(|(_, kind, _, proxied)| kind == "CNAME" && *proxied)
    );
    let stored = db.read(load).await.unwrap();
    assert_eq!(
        sealer
            .open("tunnel", stored.tunnel_token.as_deref().unwrap())
            .as_deref(),
        Some("eyJhIjoiYiJ9")
    );
    assert!(
        sealer
            .open("token", stored.tunnel_token.as_deref().unwrap())
            .is_none()
    );
    sync(&db, &sealer, &base, (None, None), 200).await.unwrap();
    assert_eq!(
        state.lock().unwrap().tunnels.len(),
        1,
        "the same tunnel, no second one"
    );
    sql(&db, "UPDATE cloudflare SET mode = 'direct'").await;
    let report = sync(&db, &sealer, &base, (HOME, None), 300).await.unwrap();
    assert_eq!((report.deleted, report.created), (3, 3));
    assert!(
        records(&state)
            .iter()
            .all(|(_, kind, _, proxied)| kind == "A" && !proxied)
    );
    assert_eq!(
        state.lock().unwrap().ingress,
        vec![json!({"service": "http_status:404"})]
    );
}

#[tokio::test]
async fn a_problem_is_said_once_as_an_alert() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Direct).await;
    state.lock().unwrap().failing.push("/dns_records".into());
    let failed = sync(&db, &sealer, &base, (HOME, None), 100).await;
    assert_eq!(failed, Err(CfError::Said("DNS Validation Error".into())));
    for now in [100, 400, 700] {
        let failed = failed.clone();
        db.call(move |db| note(db, failed.as_ref().map(|_| ()), now))
            .await
            .unwrap();
    }
    let alerts: i64 = db
        .read(|db| {
            db.query_row(
                "SELECT count(*) FROM event_outbox WHERE kind = 'cloudflare_problem'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(alerts, 1, "one alert, not one every 5 minutes");
    db.call(|db| note(db, Ok(()), 800)).await.unwrap();
    assert_eq!(db.read(load).await.unwrap().problem, None);
    let token = sealer.seal("token", "wrong-token").unwrap();
    db.call(move |db| db.execute("UPDATE cloudflare SET token = ?1", [&token]))
        .await
        .unwrap();
    state.lock().unwrap().failing.clear();
    assert_eq!(
        sync(&db, &sealer, &base, (HOME, None), 900).await,
        Err(CfError::Token)
    );
}

#[test]
fn at_the_apex_a_cname_sits_beside_the_zones_mail() {
    let existing = found(vec![
        have("m1", "example.com", "MX", "mail.example.com", false),
        have("t1", "example.com", "TXT", "v=spf1 -all", false),
    ]);
    let (changes, left_alone) = plan(
        "example.com",
        &[want("example.com", "CNAME", "t.cfargotunnel.com")],
        &existing,
        &BTreeSet::new(),
    );
    assert!(left_alone.is_empty());
    assert_eq!(changes.len(), 1);
}

#[tokio::test]
async fn removing_a_tunnel_clears_leftover_connections_and_counts_one_already_gone() {
    let tunnel = "c1744f8b-faa1-48a4-9e5c-02ac921467fa";
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    {
        let mut state = state.lock().unwrap();
        state
            .tunnels
            .insert(tunnel.into(), "bottleship-example.com".into());
        state.connected.push(tunnel.into());
    }
    let base = pretend(state.clone()).await;
    let api = Api::at(&base, "good-token").unwrap();
    // Cloudflare still counts a stopped cloudflared's connections: cleared, then deleted.
    assert_eq!(api.delete_tunnel(ACCOUNT, tunnel).await, Ok(()));
    {
        let state = state.lock().unwrap();
        assert!(state.tunnels.is_empty());
        let deletes: Vec<&str> = state
            .calls
            .iter()
            .filter(|(method, _, _)| method == "DELETE")
            .map(|(_, target, _)| target.as_str())
            .collect();
        assert_eq!(deletes.len(), 3, "{deletes:?}");
        assert!(deletes[1].ends_with("/connections"));
    }
    // Already gone at Cloudflare: removed, not a problem.
    assert_eq!(api.delete_tunnel(ACCOUNT, tunnel).await, Ok(()));
    // Any other refusal is still said.
    state.lock().unwrap().failing.push("cfd_tunnel".into());
    assert!(matches!(
        api.delete_tunnel(ACCOUNT, tunnel).await,
        Err(CfError::Said(_))
    ));
}

// ----- step 48e: other sites' domains in zones of their own -------------------

async fn with_other_sites(db: &Db) {
    db.call(|db| {
        db.execute(
            "INSERT INTO hub_sites (name, domain, position, created) VALUES ('Orchard', 'orchard.example', 2, 1)",
            [],
        )?;
        db.execute(
            "INSERT INTO hub_sites (name, domain, position, created) VALUES ('Acorn', 'acorn.example', 3, 1)",
            [],
        )?;
        let names = crate::caddy::served_names(db)?;
        approve_names(db, &names, 1)?;
        Ok::<_, rusqlite::Error>(())
    })
    .await
    .unwrap();
}

fn zone_of_record(state: &Arc<Mutex<Cloudflare>>, name: &str) -> Vec<String> {
    state
        .lock()
        .unwrap()
        .records
        .values()
        .filter(|record| record["name"] == name)
        .map(|record| record["zone"].as_str().unwrap_or("").to_string())
        .collect()
}

#[tokio::test]
async fn another_sites_domain_gets_its_record_in_its_own_zone() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Direct).await;
    with_other_sites(&db).await;
    let report = sync(&db, &sealer, &base, (HOME, None), 100).await.unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    // The main zone's three, and one in each other zone (Direct mode works
    // across accounts: an A record is just an address).
    assert_eq!(report.created, 5);
    assert_eq!(
        zone_of_record(&state, "orchard.example"),
        vec![ZONE2.to_string()]
    );
    assert_eq!(
        zone_of_record(&state, "acorn.example"),
        vec![ZONE3.to_string()]
    );
    assert_eq!(
        zone_of_record(&state, "example.com"),
        vec![ZONE.to_string()]
    );
    // other.org is in no zone the token reaches: left to the owner.
    assert!(zone_of_record(&state, "other.org").is_empty());
    // The zones are kept: the next sync doesn't look for them again.
    assert_eq!(db.read(other_zones).await.unwrap().len(), 2);
    let before = state.lock().unwrap().calls.len();
    sync(&db, &sealer, &base, (HOME, None), 200).await.unwrap();
    let looked: Vec<_> = state.lock().unwrap().calls[before..]
        .iter()
        .filter(|(_, target, _)| target.contains("zones?name=orchard"))
        .cloned()
        .collect();
    assert!(looked.is_empty(), "{looked:?}");
    // Removing the site removes its record, in its own zone.
    sql(
        &db,
        "DELETE FROM hub_sites WHERE domain = 'orchard.example'",
    )
    .await;
    let report = sync(&db, &sealer, &base, (HOME, None), 300).await.unwrap();
    assert_eq!(report.deleted, 1, "{:?}", report.failed);
    assert!(zone_of_record(&state, "orchard.example").is_empty());
    // A new token forgets the zones it found.
    db.call(|db| set_token(db, None)).await.unwrap();
    assert!(db.read(other_zones).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_tunnel_reaches_other_zones_of_its_account_only() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Tunnel).await;
    with_other_sites(&db).await;
    let report = sync(&db, &sealer, &base, (None, None), 100).await.unwrap();
    assert_eq!(
        zone_of_record(&state, "orchard.example"),
        vec![ZONE2.to_string()]
    );
    assert!(zone_of_record(&state, "acorn.example").is_empty());
    assert!(
        report.failed.iter().any(
            |(name, why)| name == "acorn.example" && why.contains("another Cloudflare account")
        ),
        "{:?}",
        report.failed
    );
    let ingress = state.lock().unwrap().ingress.clone();
    assert!(
        ingress
            .iter()
            .any(|rule| rule["hostname"] == "orchard.example"),
        "{ingress:?}"
    );
    assert!(
        !ingress
            .iter()
            .any(|rule| rule["hostname"] == "acorn.example")
    );
}

// ----- the 2026-11-22 review: #179 and #184 -----------------------------------

#[tokio::test]
async fn a_new_token_finds_the_other_zones_again_and_off_removes_what_it_reaches() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Direct).await;
    with_other_sites(&db).await;
    sync(&db, &sealer, &base, (HOME, None), 100).await.unwrap();
    assert_eq!(
        zone_of_record(&state, "orchard.example"),
        vec![ZONE2.to_string()]
    );
    // The token saved again (#179): the zones are forgotten, then found
    // again for Bottleship's own records, which are looked after as before.
    let token = sealer.seal("token", "good-token").unwrap();
    db.call(move |db| set_token(db, Some(&token)))
        .await
        .unwrap();
    let report = sync(&db, &sealer, &base, (HOME, None), 200).await.unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    // A record in a zone this token can't reach any more is said and kept;
    // switching Off still removes every record it can reach.
    sql(
        &db,
        "UPDATE cloudflare_records SET zone_id = 'abcdef0123456789abcdef0123456789'
          WHERE name = 'acorn.example'",
    )
    .await;
    sql(&db, "UPDATE cloudflare SET mode = 'off'").await;
    let report = sync(&db, &sealer, &base, (HOME, None), 300).await.unwrap();
    assert_eq!(report.deleted, 4, "{:?}", report.failed);
    assert!(
        report
            .failed
            .iter()
            .any(|(name, why)| name == "acorn.example" && why == STRANDED),
        "{:?}",
        report.failed
    );
    let kept: Vec<String> = db
        .read(ours)
        .await
        .unwrap()
        .into_iter()
        .map(|record| record.name)
        .collect();
    assert_eq!(kept, vec!["acorn.example".to_string()]);
}

#[tokio::test]
async fn a_name_in_a_child_zone_gets_its_record_there() {
    // #184: x.sub.example.com is under example.com, but sub.example.com is
    // a zone of its own; a record in the parent would be hidden.
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Direct).await;
    db.call(|db| {
        db.execute(
            "INSERT INTO apps (name, address, upstream, created_at) VALUES ('Box', 'x.sub.example.com', 'localhost:9000', 1)",
            [],
        )?;
        let names = crate::caddy::served_names(db)?;
        approve_names(db, &names, 1)?;
        Ok::<_, rusqlite::Error>(())
    })
    .await
    .unwrap();
    let report = sync(&db, &sealer, &base, (HOME, None), 100).await.unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(
        zone_of_record(&state, "x.sub.example.com"),
        vec![ZONE4.to_string()]
    );
    assert_eq!(
        zone_of_record(&state, "tv.example.com"),
        vec![ZONE.to_string()]
    );
    // Once its record is made, a name isn't looked up again.
    let before = state.lock().unwrap().calls.len();
    sync(&db, &sealer, &base, (HOME, None), 200).await.unwrap();
    let looked = state.lock().unwrap().calls[before..]
        .iter()
        .filter(|(_, target, _)| target.contains("zones?name=") && target.contains("sub"))
        .count();
    assert_eq!(looked, 0);
}

#[tokio::test]
async fn a_tunnel_with_its_name_that_it_did_not_make_is_left_alone() {
    // #184: someone else's tunnel (by hand, or another Bottleship's) keeps
    // its routes.
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    state.lock().unwrap().tunnels.insert(
        "0e0e0e0e-0000-4000-8000-000000000000".into(),
        "bottleship-example.com".into(),
    );
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Tunnel).await;
    let refused = sync(&db, &sealer, &base, (None, None), 100).await;
    assert!(
        matches!(&refused, Err(CfError::Said(why)) if why.contains("didn't make")),
        "{refused:?}"
    );
    let state = state.lock().unwrap();
    assert_eq!(state.tunnels.len(), 1);
    assert!(state.ingress.is_empty());
    assert!(
        !state
            .calls
            .iter()
            .any(|(method, target, _)| method == "PUT" && target.contains("configurations"))
    );
    assert!(state.records.is_empty());
}

#[tokio::test]
async fn a_token_is_tried_for_each_thing_a_tunnel_needs() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let api = Api::at(&base, "good-token").unwrap();
    assert_eq!(api.try_token("example.com").await.unwrap().id, ZONE);
    // Nothing was changed to find that out.
    assert!(
        state
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|(method, _, _)| method == "GET")
    );
    let bad = Api::at(&base, "bad-token").unwrap();
    assert_eq!(
        bad.try_token("example.com").await,
        Err((Lacks::Token, CfError::Token))
    );
    assert_eq!(
        api.try_token("nobody.test").await,
        Err((Lacks::Zone, CfError::NoZone))
    );
    for (path, lacks) in [("dns_records", Lacks::Dns), ("cfd_tunnel", Lacks::Tunnel)] {
        state.lock().unwrap().failing = vec![path.into()];
        let (what, _) = api.try_token("example.com").await.unwrap_err();
        assert_eq!(what, lacks);
    }
}

#[tokio::test]
async fn a_tunnel_counts_as_connected_only_when_cloudflare_says_so() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let api = Api::at(&base, "good-token").unwrap();
    let tunnel = "c1744f8b-faa1-48a4-9e5c-02ac921467fa";
    for (said, connected) in [
        ("healthy", Ok(true)),
        ("degraded", Ok(true)),
        ("inactive", Ok(false)),
        ("down", Ok(false)),
        ("something new", Err(CfError::Odd)),
    ] {
        state.lock().unwrap().tunnel_status = said.into();
        assert_eq!(api.tunnel_connected(ACCOUNT, tunnel).await, connected);
    }
    assert_eq!(
        api.tunnel_connected(ACCOUNT, "../x").await,
        Err(CfError::Odd)
    );
}

#[tokio::test]
async fn the_tunnel_takes_caddys_own_certificate_only_while_caddy_makes_it() {
    let state = Arc::new(Mutex::new(Cloudflare::default()));
    let base = pretend(state.clone()).await;
    let folder = tempfile::tempdir().unwrap();
    let sealer = CloudflareSealer::for_tests();
    let db = bottleship(&folder, &sealer, Mode::Tunnel).await;
    sync(&db, &sealer, &base, (None, None), 100).await.unwrap();
    let first = |state: &Arc<Mutex<Cloudflare>>| state.lock().unwrap().ingress[0].clone();
    assert!(first(&state)["originRequest"].get("noTLSVerify").is_none());
    sql(
        &db,
        "INSERT INTO settings (key, value) VALUES ('caddy_certificate', 'own')",
    )
    .await;
    sync(&db, &sealer, &base, (None, None), 200).await.unwrap();
    assert_eq!(first(&state)["originRequest"]["noTLSVerify"], true);
    assert_eq!(
        first(&state)["originRequest"]["originServerName"],
        first(&state)["hostname"]
    );
}
