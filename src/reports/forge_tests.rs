#![allow(clippy::unwrap_used)]
use std::sync::{Arc, Mutex};

use super::*;

/// A pretend Forgejo on a loopback port: answers from a small script and
/// records what it was asked.
struct Pretend {
    port: u16,
    seen: Arc<Mutex<Vec<(String, String, String)>>>,
    issues: Arc<Mutex<Vec<serde_json::Value>>>,
    private: Arc<Mutex<bool>>,
    /// Drop the answer to the next create (a lost answer).
    lose_next_create: Arc<Mutex<bool>>,
}

async fn pretend() -> Pretend {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
    let issues: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
    let private = Arc::new(Mutex::new(true));
    let lose = Arc::new(Mutex::new(false));
    let (s, i, p, l) = (seen.clone(), issues.clone(), private.clone(), lose.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let (s, i, p, l) = (s.clone(), i.clone(), p.clone(), l.clone());
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buffer = vec![0u8; 65536];
                let mut total = 0;
                loop {
                    let n = stream.read(&mut buffer[total..]).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    total += n;
                    let text = String::from_utf8_lossy(&buffer[..total]).to_string();
                    if let Some(split) = text.find("\r\n\r\n") {
                        let length = text[..split]
                            .to_lowercase()
                            .split("content-length:")
                            .nth(1)
                            .and_then(|r| r.split("\r\n").next())
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if total >= split + 4 + length {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buffer[..total]).to_string();
                let first = text.lines().next().unwrap_or_default().to_string();
                let mut parts = first.split(' ');
                let (method, path) = (
                    parts.next().unwrap_or_default().to_string(),
                    parts.next().unwrap_or_default().to_string(),
                );
                let body = text
                    .split("\r\n\r\n")
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                s.lock()
                    .unwrap()
                    .push((method.clone(), path.clone(), body.clone()));
                let (status, answer) = if method == "GET" && path == "/api/v1/repos/club/help" {
                    (
                        200,
                        serde_json::json!({ "private": *p.lock().unwrap() }).to_string(),
                    )
                } else if method == "GET" && path.starts_with("/api/v1/repos/club/help/issues?") {
                    (
                        200,
                        serde_json::Value::Array(i.lock().unwrap().clone()).to_string(),
                    )
                } else if method == "POST" && path == "/api/v1/repos/club/help/issues" {
                    let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
                    let mut all = i.lock().unwrap();
                    let number = all.len() as i64 + 1;
                    let made = serde_json::json!({ "number": number, "html_url": format!("http://forge.lan/club/help/issues/{number}"),
                        "title": sent["title"], "body": sent["body"], "state": "open" });
                    all.push(made.clone());
                    if std::mem::take(&mut *l.lock().unwrap()) {
                        drop(stream);
                        return;
                    }
                    (201, made.to_string())
                } else if method == "GET" && path.starts_with("/api/v1/repos/club/help/issues/") {
                    let number: usize = path.rsplit('/').next().unwrap().parse().unwrap();
                    match i.lock().unwrap().get(number - 1) {
                        Some(issue) => (200, issue.to_string()),
                        None => (404, "{}".to_string()),
                    }
                } else if method == "PATCH" && path.starts_with("/api/v1/repos/club/help/issues/") {
                    let number: usize = path.rsplit('/').next().unwrap().parse().unwrap();
                    let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
                    if let Some(issue) = i.lock().unwrap().get_mut(number - 1) {
                        issue["state"] = sent["state"].clone();
                    }
                    (200, "{}".to_string())
                } else {
                    (404, "{}".to_string())
                };
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    Pretend {
        port,
        seen,
        issues,
        private,
        lose_next_create: lose,
    }
}

async fn world() -> (crate::db::Db, GitSealer, Pretend, tempfile::TempDir, i64) {
    let folder = tempfile::tempdir().unwrap();
    let config = crate::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = crate::db::open(&config).await.unwrap();
    let forge = pretend().await;
    let sealer = GitSealer::for_tests();
    let address = format!("http://127.0.0.1:{}/club/help", forge.port);
    let repository = parse_repository(&address).unwrap();
    let report = db
        .call(|c| {
            c.execute("INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES (1, 'Robin', 'robin', 'x', 'member', 0)", [])?;
            c.execute(
                "INSERT INTO reports (account_id, kind, title, body, page, version, app, status, created_at, updated_at)
                 VALUES (1, 'problem', 'Plex won''t play', 'ping @everyone about #1 ```evil``` end', '/apps', '0', 'Plex', 'new', 100, 100)",
                [],
            )?;
            Ok(c.last_insert_rowid())
        })
        .await
        .unwrap();
    let private = check(&repository, "tok-secret").await.unwrap();
    let s = sealer.clone();
    db.call(move |c| connect(c, &s, &repository, "tok-secret", private, 1, 50))
        .await
        .unwrap();
    (db, sealer, forge, folder, report)
}

#[tokio::test]
async fn send_makes_one_issue_and_links_it() {
    let (db, sealer, forge, _f, report) = world().await;
    let (number, address) = send(
        &db,
        &sealer,
        report,
        "https://b.example/reports/one?id=1",
        200,
    )
    .await
    .unwrap();
    assert_eq!(number, 1);
    assert!(address.ends_with("/issues/1"));
    // Sending again finds the link: no second issue.
    send(&db, &sealer, report, "x", 300).await.unwrap();
    assert_eq!(forge.issues.lock().unwrap().len(), 1);
    let asked = forge.seen.lock().unwrap().clone();
    assert!(
        asked
            .iter()
            .any(|(m, p, _)| m == "POST" && p.ends_with("/issues")),
        "{asked:?}"
    );
    assert_eq!(
        db.read(move |c| linked(c, report))
            .await
            .unwrap()
            .unwrap()
            .0,
        1
    );
}

#[tokio::test]
async fn a_lost_answer_does_not_make_two() {
    let (db, sealer, forge, _f, report) = world().await;
    *forge.lose_next_create.lock().unwrap() = true;
    assert!(
        send(&db, &sealer, report, "", 200).await.is_err(),
        "the answer never came"
    );
    assert_eq!(
        forge.issues.lock().unwrap().len(),
        1,
        "but the issue was made"
    );
    let (number, _) = send(&db, &sealer, report, "", 260).await.unwrap();
    assert_eq!(number, 1);
    assert_eq!(
        forge.issues.lock().unwrap().len(),
        1,
        "the retry found it by its marker"
    );
}

#[tokio::test]
async fn the_senders_name_is_left_out_by_default_and_words_sit_in_a_code_block() {
    let (db, sealer, forge, _f, report) = world().await;
    send(&db, &sealer, report, "", 200).await.unwrap();
    let body = forge.issues.lock().unwrap()[0]["body"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!body.contains("Robin"), "{body}");
    // The text's own ``` run is shorter than the fence, so it can't break out.
    assert!(
        body.contains("````\nping @everyone about #1 ```evil``` end\n````"),
        "{body}"
    );
    assert!(body.contains("<!-- bottleship-report:"));
    // With the tick, the name is there.
    let issue = issue_for("t", "x", "Robin", "", "problem", true, "", "m");
    assert!(issue.body.contains("Sent by Robin."));
}

#[test]
fn a_fence_in_a_report_cannot_break_out() {
    assert_eq!(fence_for("plain"), "```");
    assert_eq!(fence_for("a ``` b"), "````");
    assert_eq!(fence_for("`````` x"), "```````");
}

#[test]
fn the_app_in_an_issue_is_fenced_and_cannot_inject_anything() {
    let issue = issue_for(
        "t",
        "x",
        "Robin",
        "evil` @everyone\n# Heading ``` #1",
        "problem",
        false,
        "",
        "m",
    );
    let line = issue
        .body
        .lines()
        .find(|line| line.starts_with("App: "))
        .unwrap();
    // One line, inside an inline code span longer than any backtick run in it.
    assert_eq!(line, "App: ```` evil` @everyone # Heading ``` #1 ````");
    assert!(!issue.body.contains("\n# Heading"), "{}", issue.body);
}

#[tokio::test]
async fn automatic_is_refused_for_a_public_repository() {
    let (db, _sealer, forge, _f, _report) = world().await;
    assert!(
        db.call(|c| set_choices(c, Auto::Problems, false))
            .await
            .unwrap(),
        "private: allowed"
    );
    *forge.private.lock().unwrap() = false;
    let repository = db
        .read(|c| Ok(connection(c)?.unwrap().repository))
        .await
        .unwrap();
    let now_private = check(&repository, "tok-secret").await.unwrap();
    assert!(!now_private);
    db.call(move |c| c.execute("UPDATE report_forge SET is_private = ?1", [now_private]))
        .await
        .unwrap();
    assert!(
        !db.call(|c| set_choices(c, Auto::All, false)).await.unwrap(),
        "public: refused"
    );
    assert!(db.read(automatic_candidates).await.unwrap().is_empty());
}

#[tokio::test]
async fn closing_either_side_closes_the_other() {
    let (db, sealer, forge, _f, report) = world().await;
    send(&db, &sealer, report, "", 200).await.unwrap();
    // The issue is closed in Forgejo: the report becomes Done.
    forge.issues.lock().unwrap()[0]["state"] = "closed".into();
    assert_eq!(sync(&db, &sealer, 400).await, 1);
    let status: String = db
        .read(move |c| {
            c.query_row("SELECT status FROM reports WHERE id = ?1", [report], |r| {
                r.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(status, "done");
    // Reopened in Forgejo: the report is Open again.
    forge.issues.lock().unwrap()[0]["state"] = "open".into();
    sync(&db, &sealer, 500).await;
    let status: String = db
        .read(move |c| {
            c.query_row("SELECT status FROM reports WHERE id = ?1", [report], |r| {
                r.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(status, "open");
    // The report is finished in Bottleship: the issue is closed.
    db.call(move |c| {
        c.execute(
            "UPDATE reports SET status = 'done', finished_at = 600 WHERE id = ?1",
            [report],
        )
    })
    .await
    .unwrap();
    sync(&db, &sealer, 600).await;
    assert_eq!(forge.issues.lock().unwrap()[0]["state"], "closed");
}

#[tokio::test]
async fn the_token_is_sealed_and_a_bad_address_is_refused() {
    let (db, _sealer, _forge, _f, _report) = world().await;
    let stored: Vec<u8> = db
        .read(|c| c.query_row("SELECT sealed_token FROM report_forge", [], |r| r.get(0)))
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains("tok-secret"));
    assert_eq!(parse_repository("ftp://x/y/z"), Err(Problem::BadAddress));
    assert_eq!(
        parse_repository("http://git.example.com/club/help"),
        Err(Problem::NeedsHttps)
    );
    assert!(parse_repository("https://git.example.com/club/help").is_ok());
    assert!(parse_repository("http://forge.lan/club/help").is_ok());
    // A public IPv6 address is not "at home": the token would cross the
    // internet in the clear. (It used to be read as a name with no dot.)
    assert_eq!(
        parse_repository("http://[2001:db8::1]/club/help"),
        Err(Problem::NeedsHttps)
    );
    assert_eq!(
        parse_repository("http://[2001:db8::1]:3000/club/help"),
        Err(Problem::NeedsHttps)
    );
    assert!(parse_repository("http://[fd00::5]:3000/club/help").is_ok());
    assert!(parse_repository("http://192.0.2.7:3000/club/help").is_err());
    assert!(parse_repository("http://10.0.0.7:3000/club/help").is_ok());
    // A number dressed up to look like a name is no address, and https
    // wouldn't make it one.
    for dressed_up in [
        "http://2130706433/club/help",
        "https://2130706433/club/help",
        "http://127.1/club/help",
    ] {
        assert_eq!(
            parse_repository(dressed_up),
            Err(Problem::BadAddress),
            "{dressed_up}"
        );
    }
}
